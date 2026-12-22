//! What the engine must refuse, and small checks of what it does itself.
//! Whole projects and sass-spec are compared by the scripts in `gates/`.

use new_engine::{compile, FileTree};

fn run(files: &[(&str, &str)]) -> Result<String, String> {
    let mut tree = FileTree::default();
    for (path, text) in files {
        tree.insert(format!("/{path}"), text.as_bytes().to_vec());
    }
    compile(&tree, &format!("/{}", files[0].0), &[])
}

fn css(source: &str) -> String {
    run(&[("a.scss", source)]).unwrap()
}

/// Everything the README lists as unsupported must say so.
#[test]
fn refuses_what_it_does_not_support() {
    let cases = [
        // Loading files.
        "@import 'x.css';",
        "@import url(x);",
        "a { @import 'x'; }",
        "@use 'pkg:x';",
        "@forward 'sass:math';",
        "@use 'sass:meta'; @include meta.load-css('x');",
        // Statements.
        "@at-root (without: media) { a { b: c } }",
        "a { @mixin m { b: c } }",
        "a { @function f() { @return 1 } }",
        "a { *width: 1px }",
        "a { --x:; }",
        "a { --x: 1\n2; }",
        "@supports (a: b) or (selector(c)) { a { b: c } }",
        "@#{media} print { a { b: c } }",
        "@IF true { a { b: c } }",
        "@-moz-document url(x) { a { b: c } }",
        // Selectors.
        "a|b { c: d }",
        // Values.
        "a { b: if(media(print): 1; else: 2) }",
        "a { b: if(sass(true): 1) }",
        "a { b: U+26 }",
        "a { b: round(up, 1.5, 1) }",
        "a { b: calc(1px + hypot(3, 4)) }",
        "a { b: CALC(1px + 2px) }",
        "a { b: var(--x,) }",
        "a { b: element(#c) }",
        // Built-in functions.
        "a { b: random() }",
        "a { b: unique-id() }",
        "a { b: lab(50% 0 0) }",
        "a { b: oklch(50% 0 0) }",
        "a { b: color(srgb 1 0 0) }",
        "a { b: hwb(0 0% 0%) }",
        "a { b: rgb(from red r g b) }",
        "a { b: mix(red, blue, $method: oklch) }",
        "a { b: selector-append('a', 'b') }",
        "a { b: is-superselector('a', 'b') }",
        "a { b: call('x') }",
        "a { b: get-function('x', $module: 'y') }",
        "@use 'sass:math'; a { b: math.pow(2, 3) }",
        "@use 'sass:math'; a { b: math.div(a, b) }",
        "@use 'sass:list'; a { b: list.slash(1, 2) }",
        "@use 'sass:map'; a { b: map.deep-merge((a: 1), (b: 2)) }",
        "@use 'sass:color'; a { b: color.to-space(red, hsl) }",
        "@use 'sass:color'; a { b: color.channel(red, 'hue', $space: oklch) }",
    ];
    let wrong: Vec<_> = cases
        .iter()
        .map(|source| (source, run(&[("a.scss", source)])))
        .filter(|(_, result)| !result.as_ref().is_err_and(|e| e.starts_with("unsupported")))
        .collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn refuses_other_syntaxes() {
    for name in ["a.sass", "a.css"] {
        let error = run(&[(name, "a\n  b: c\n")]).unwrap_err();
        assert!(error.starts_with("unsupported"), "{error}");
        let error = run(&[("b.scss", "@import 'a';"), (name, "a\n  b: c\n")]).unwrap_err();
        assert!(error.starts_with("unsupported"), "{error}");
    }
    let error = run(&[("b.scss", "@import 'a';"), ("a.import.scss", "a { b: c }")]).unwrap_err();
    assert!(error.starts_with("unsupported"), "{error}");
    let error = run(&[("b.scss", "@import 'a';"), ("a.scss", "@use 'c';"), ("c.scss", "a { b: c }")]).unwrap_err();
    assert!(error.starts_with("unsupported"), "{error}");
}

/// The fast path for numeric loops gives what the interpreter gives. The
/// string in the second loop keeps it out of the fast path.
#[test]
fn numeric_loops_agree_with_the_interpreter() {
    let fast = "$i: 0; $n: 1; @while $i < 40 { $n: ($n * 7 + $i) % 1013; $i: $i + 1; } a { b: $n }";
    let slow = "$i: 0; $n: 1; @while $i < 40 { $s: 'x'; $n: ($n * 7 + $i) % 1013; $i: $i + 1; } a { b: $n }";
    let expected = (0..40).fold(1, |n, i| (n * 7 + i) % 1013);
    assert_eq!(css(fast), format!("a {{\n  b: {expected};\n}}\n"));
    assert_eq!(css(slow), css(fast));
}

/// A variable from outside keeps what a loop gives it, also when the loop
/// never reads it first, and keeps its value if the loop never runs.
#[test]
fn numeric_loops_write_every_variable_back() {
    let source = "@function f($to) { $last: 7px; $i: 1; @while $i <= $to { $last: $i; $new: $i; $i: $i + 1 } @return $last }";
    assert_eq!(css(&format!("{source} a {{ b: f(3); c: f(0) }}")), "a {\n  b: 3;\n  c: 7px;\n}\n");
}

/// A remembered result must not survive a change of what the function read.
#[test]
fn function_results_follow_globals() {
    let source = "$x: 1; @function f($a) { @return $a + $x } a { b: f(1); $x: 5 !global; c: f(1); $x: 1 !global; d: f(1) }";
    assert_eq!(css(source), "a {\n  b: 2;\n  c: 6;\n  d: 2;\n}\n");
}

/// Equal colors share an id, but keep the way each was written.
#[test]
fn equal_colors_keep_their_spelling() {
    assert_eq!(css("a { b: red; c: #f00; d: #ff0000; e: red == #f00 }"), "a {\n  b: red;\n  c: #f00;\n  d: #ff0000;\n  e: true;\n}\n");
}

#[test]
fn modules_configure_forward_and_extend() {
    let out = run(&[
        ("a.scss", "@use 'b' with ($p-x: 3px); c { @extend .t; w: b.$p-x }"),
        ("b.scss", "@forward 'd' as p-*;"),
        ("d.scss", "$x: 1px !default; .t { w: $x }"),
    ]);
    assert_eq!(out.unwrap(), ".t, c {\n  w: 3px;\n}\n\nc {\n  w: 3px;\n}\n");
}

/// `@extend` reaches the modules a file uses, not the ones that use it.
#[test]
fn extend_only_reaches_used_modules() {
    let error = run(&[("a.scss", "@use 'b'; .t { x: y }"), ("b.scss", "c { @extend .t }")]).unwrap_err();
    assert!(error.starts_with("The target selector was not found."), "{error}");
}
