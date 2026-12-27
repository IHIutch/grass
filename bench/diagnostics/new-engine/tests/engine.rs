//! What the engine must refuse, and small checks of what it does itself.
//! Whole projects and sass-spec are compared by the scripts in `gates/`.

use new_engine::host::{Color, ColorSpace, Context, Importer, Loaded, Number, Separator, Syntax, Value};
use new_engine::{Edits, FileTree, Kind, Message, Messages, Options, Point, Style, compile};
use std::cell::{Cell, RefCell};
use std::sync::Arc;

fn shown(message: &Message) -> String {
    message.text(&Style::default())
}

fn run(files: &[(&str, &str)]) -> Result<String, String> {
    let mut tree = FileTree::default();
    for (path, text) in files {
        tree.insert(format!("/{path}"), text.as_bytes().to_vec());
    }
    compile(&tree, &format!("/{}", files[0].0), &Options::default()).map(|output| output.css).map_err(|e| {
        if e.error.kind == Kind::Unsupported { format!("unsupported: {}", e.error.message) } else { shown(&e.error) }
    })
}

fn css(source: &str) -> String {
    run(&[("a.scss", source)]).unwrap()
}

/// Compares the CSS of each source with what Dart Sass 1.109.0 prints.
fn gives(cases: &[(&str, &str)]) {
    for (source, expected) in cases {
        assert_eq!(run(&[("a.scss", source)]).as_deref(), Ok(*expected), "{source}");
    }
}

/// Expects an error that is not about what the engine lacks.
fn rejects(sources: &[&str]) {
    for source in sources {
        let error = run(&[("a.scss", source)]).expect_err(source);
        assert!(!error.starts_with("unsupported"), "{source}: {error}");
    }
}

/// What a stylesheet says, without the source and trace of each message: the
/// first line of each message.
fn says(source: &str, messages: Messages) -> Vec<String> {
    says_in_full(source, messages).iter().map(|m| m.lines().next().unwrap().to_owned()).collect()
}

fn says_in_full(source: &str, messages: Messages) -> Vec<String> {
    let mut tree = FileTree::default();
    tree.insert("/a.scss".to_owned(), source.as_bytes().to_vec());
    let style = Style { ascii: true, directory: "/".to_owned(), ..Style::default() };
    let options = Options { messages, style, ..Options::default() };
    let messages = compile(&tree, "/a.scss", &options).map_or_else(|e| e.messages, |output| output.messages);
    messages.iter().map(|m| m.text(&options.style)).collect()
}

/// Every stylesheet in `cases/`, whose answers gates/answer.mjs got from Dart
/// Sass 1.109.0. It gives the same for files with the line ends of Windows.
#[test]
fn answers_as_dart_sass() {
    let mut wrong = String::new();
    // Miri is slow, so gates/miri.sh runs parts of them side by side.
    let cases = std::env::var("CASES").unwrap_or(concat!(env!("CARGO_MANIFEST_DIR"), "/cases").to_owned());
    for archive in std::fs::read_dir(cases).unwrap() {
        let text = std::fs::read_to_string(archive.unwrap().path()).unwrap();
        let files: Vec<(&str, &str)> =
            text.split("<===> ").skip(1).map(|file| file.split_once('\n').unwrap()).collect();
        // The files of a case are in a folder of its own, and stand together.
        let cases = files.chunk_by(|a, b| a.0.split('/').next() == b.0.split('/').next());
        for (case, windows) in cases.flat_map(|case| [(case, false), (case, true)]) {
            let folder = case[0].0.split('/').next().unwrap();
            let inside = case.iter().map(|(path, text)| (&path[folder.len() + 1..], *text));
            let name = inside.clone().find(|f| f.0.starts_with("input.")).unwrap().0;
            let mut tree = FileTree::default();
            for (path, text) in inside.clone() {
                let text = if windows && !text.contains('\r') { text.replace('\n', "\r\n") } else { text.to_owned() };
                tree.insert(format!("/{path}"), text.into_bytes());
            }
            let expected = |name| inside.clone().find(|f| f.0 == name).map_or("", |f| f.1);
            let given = expected("options");
            let names = |option| {
                given.lines().find_map(|line| line.strip_prefix(option)).unwrap_or("").split(' ').collect::<Vec<_>>()
            };
            let options = Options {
                load_paths: &["/".to_owned(), "/path".to_owned()],
                messages: if given.contains("terse") { Messages::Some } else { Messages::All },
                quiet_deps: given.contains("quietDeps"),
                silence: &names("silenceDeprecations "),
                fatal: &names("fatalDeprecations "),
                style: Style { ascii: true, color: given.contains("alertColor"), directory: "/".to_owned() },
                compressed: folder.ends_with("compressed"),
                ..Options::default()
            };
            let (css, error, messages) = match compile(&tree, &format!("/{name}"), &options) {
                Ok(output) => (output.css, String::new(), output.messages),
                Err(e) => (String::new(), e.error.text(&options.style) + "\n", e.messages),
            };
            let said: String = messages.iter().map(|m| m.text(&options.style) + "\n").collect();
            for (what, got) in [("output.css", css), ("error", error), ("warning", said)] {
                let (expected, got) = (expected(what).replace('\r', ""), got.replace('\r', ""));
                if expected != got {
                    let line = expected.lines().zip(got.lines()).take_while(|(a, b)| a == b).count();
                    let at = |text: &str| text.lines().skip(line).take(4).collect::<Vec<_>>().join("\n    ");
                    wrong += &format!(
                        "{folder}/{name}, {what}, {windows}:\n  wanted\n    {}\n  got\n    {}\n",
                        at(&expected),
                        at(&got)
                    );
                }
            }
        }
    }
    assert!(wrong.is_empty(), "\n{wrong}");
}

/// A file that no mapping leads to is not in the map, though a value comes from it.
#[test]
fn maps_name_only_files_that_they_lead_to() {
    let mut tree = FileTree::default();
    tree.insert("/v.scss".to_owned(), b"$v: 1px;".to_vec());
    tree.insert("/w.scss".to_owned(), b"// two\n$w: 2px;".to_vec());
    let cases = [
        ("@use 'v'; .m { n: v.$v }", &["/a.scss"][..], "AAAU;EAAK"),
        (
            "@use 'v'; @use 'w'; .m { n: v.$v; o: w.$w; p: v.$v }",
            &["/a.scss", "/w.scss"],
            "AAAoB;EAAK;EAAS,GCC9B;EDDuC",
        ),
        (
            "@use 'v'; @use 'w'; .m { n: v.$v;\n o: w.$w; p: v.$v }",
            &["/a.scss", "/v.scss"],
            "AAAoB;EAAK;EACxB;EAAS,GCDN",
        ),
    ];
    for (source, files, mappings) in cases {
        tree.insert("/a.scss".to_owned(), source.as_bytes().to_vec());
        let options = Options { source_map: true, ..Options::default() };
        let map = compile(&tree, "/a.scss", &options).ok().unwrap().map.unwrap();
        assert_eq!(
            (map.sources, &map.mappings[..]),
            (files.iter().map(|f| f.to_string()).collect(), mappings),
            "{source}"
        );
    }
}

/// A result that is remembered and a shortcut may not swallow a message.
#[test]
fn says_all_that_dart_sass_says() {
    let said = says("@function f($x) { @warn $x; @return 1 }\na { b: f(1) f(1); @debug f(2) }", Messages::Some);
    assert_eq!(said, ["WARNING: 1", "WARNING: 1", "WARNING: 2", "a.scss:2 DEBUG: 1"]);
    // Not one per round, because each is about the same place.
    let source = "$m: (a: 1); @for $i from 1 to 9 { $x: map-get($m, a) + type-of($i); $y: ($i / 2) }";
    let kinds = [
        "DEPRECATION WARNING [global-builtin]",
        "DEPRECATION WARNING [global-builtin]",
        "DEPRECATION WARNING [slash-div]",
    ];
    let said = says(source, Messages::Some);
    assert!(said.len() == 3 && said.iter().zip(kinds).all(|(m, k)| m.starts_with(k)), "{said:?}");
    assert!(says(source, Messages::None).is_empty());
    // It points to where the list was written.
    let said = says_in_full("$l: 1/2 3;\n$k: $l;\n@each $i in $k { a { b: $i } }", Messages::Some);
    assert!(said.len() == 1 && said[0].contains("a.scss 1:5"), "{said:?}");
}

#[test]
fn repeats_a_deprecation_five_times() {
    let source = "a { b: lighten(red, 1%); }\n".repeat(7);
    let all = says(&source, Messages::All);
    assert_eq!(all.len(), 14);
    let some = says(&source, Messages::Some);
    assert_eq!(some.len(), 11);
    assert_eq!(some[10], "WARNING: 4 repetitive deprecation warnings omitted.");
    // Dart Sass does not count them if the compile fails.
    let failing = says(&(source + "a { b: $none }"), Messages::Some);
    assert_eq!(failing.len(), 10);
}

/// What gets a mapping, and to where: to where a value was written, unless it
/// is that of a call. The gates compare whole projects.
#[test]
fn maps_values_to_where_they_were_written() {
    let map = |source: &str, source_map| {
        let mut tree = FileTree::default();
        tree.insert("/a.scss".to_owned(), source.as_bytes().to_vec());
        compile(&tree, "/a.scss", &Options { source_map, ..Options::default() }).ok().unwrap().map
    };
    let sources = [
        ("$x:\n  1px;\n@function f($y) { @return $y }\n.a {\n  b: $x;\n  c: f($x);\n}\n", "AAGA;EACE,GAHA;EAIA"),
        (
            "@use 'sass:meta';\n@mixin m($y, $z...) { a: $y; b: $z;\n  c: ($y); }\n.a {\n  $l: 1;\n  \
             @include m(\n    2, 3);\n  @include meta.apply(meta.get-mixin(m),\n    4, 5);\n  \
             @if true { $l: 2; }\n  d: $l;\n}\n",
            "AAGA;EAFsB,GAKlB;EALyB,GAI3B;EAHA;EADoB,GAMpB;EAN2B,GAM3B;EALA;EAQA,GADe",
        ),
        ("@mixin m { @content; }\na {\n  $l: 1;\n  @include m { $l:\n    2; }\n  b: $l;\n}\n", "AACA;EAIE,GADE"),
        (
            "$m: (y: 1px,\n  z: 2px);\n@mixin m($y, $z) { a: $y; b: $z; }\n.a { @include m($m...); }\n",
            "AAGA;EADmB,GAFf;EAEsB,GAFtB",
        ),
        // What a mixin printed is repeated.
        (
            "$c: red;\n@mixin t { a: $c; b: 1; }\n.a { @include t; }\n$c: red;\n.b { @include t; @include t; }\n@media print { .c { x: y; @include t; } }\n",
            "AAEA;EADW,GADP;EACc;;;AAGlB;EAHW,GAEP;EAFc;EAAP,GAEP;EAFc;;;AAIlB;EAAe;IAAK;IAJT,GAEP;IAFc",
        ),
        (
            "@mixin t { a: b; --c: {\n  d: e;\n}; }\n.a { @include t; }\n@media print { .b { @include t; } }\n.c { x: y; @include t; z: 1; }\n",
            "AAGA;EAHW;EAAM;AAAA;AAAA;;;AAIjB;EAAe;IAJJ;IAAM;AAAA;AAAA;;;AAKjB;EAAK;EALM;EAAM;AAAA;AAAA;EAKM",
        ),
    ];
    for (source, mappings) in sources {
        let map = map(source, true).unwrap();
        assert_eq!((map.sources, &map.mappings[..]), (vec!["/a.scss".to_owned()], mappings), "{source}");
    }
    assert!(map(sources[0].0, false).is_none());
}

/// What the README lists as unsupported must say so.
#[test]
fn refuses_what_it_does_not_support() {
    // What these names mean in Dart Sass depends on where it found them before.
    let import = "@mixin x { o: 1 } @if true { .z { @include x } } .a { @import \"m\"; @include x }";
    for source in [
        "a { @each $z in a b { @each $z in c { b: $z } $z: 8 !global; c: $z } }",
        "@mixin m { @content } a { $z: 1; @include m { $z: 2 !global; b: $z } }",
        "@use 'm' as *; $x: 3; @each $x in 4 { d { b: $x } } @if true { $x: 2 } b { c: $x }",
        "a { @function f() { $x: 2 !global; @return 1 } $x: 1; b: f() $x }",
        import,
    ] {
        let error = run(&[("a.scss", source), ("m.scss", "@use 'sass:math'; @mixin x { m: 2 } $x: 1;")]).unwrap_err();
        assert!(error.starts_with("unsupported"), "{source}: {error}");
    }
    let deep =
        || run(&[("a.scss", "@function f($n) { @return if($n > 0, f($n - 1), 0) } a { b: f(500) }")]).unwrap_err();
    // Without optimization, this needs more than the 2 MB of a test.
    let error = std::thread::Builder::new().stack_size(64 << 20).spawn(deep).unwrap().join().unwrap();
    assert!(error.starts_with("unsupported"), "{error}");
}

#[test]
fn needs_an_entry_that_exists() {
    let error = compile(&FileTree::default(), "/a.scss", &Options::default()).map(|_| ()).unwrap_err();
    assert_eq!((&error.error.message[..], error.error.kind), ("no such file: /a.scss", Kind::Error));
}

/// The expectations are from Dart Sass 1.109.0.
#[test]
fn finds_files_by_url() {
    let loads = |url: &str, file: &str| run(&[("a.scss", &format!("@use \"{url}\" as x;")), (file, "a { b: c }")]);
    let urls = [
        ("b%20c", "b c.scss"),
        ("%62", "_b.scss"),
        ("é", "é.scss"),
        ("%c3%a9", "é.scss"),
        ("b#c?d", "b.scss"),
        ("b?c#d", "b.scss"),
        ("b%23c", "b#c.scss"),
        ("b%", "b%.scss"),
        ("d%2Fb", "d/b.scss"),
        ("d\\\\b", "d/b.scss"),
        ("./d/../b", "b.scss"),
    ];
    for (url, file) in urls {
        assert!(loads(url, file).is_ok(), "{url}");
    }
    for (url, error) in [
        ("b:c", "Can't find stylesheet to import."),
        (":b", "Invalid URL: Invalid empty scheme"),
        ("1:b", "Invalid URL: Scheme not starting with alphabetic character"),
        ("b_:c", "Invalid URL: Illegal scheme character"),
    ] {
        assert_eq!(loads(url, "b.scss").unwrap_err().lines().next().unwrap(), format!("Error: {error}"));
    }
}

#[test]
fn finds_what_imports_in_blocks_define() {
    let forwards = [
        ("a.scss", ".a { @import \"b\"; x: $a f() $b }"),
        ("b.scss", "@use \"sass:math\"; @import \"c\"; $b: $a; @forward \"d\";"),
        ("c.scss", "@forward \"e\";"),
        ("d.scss", "@function f() { @return 1 }"),
        ("e.scss", "$a: 2;"),
    ];
    let error = run(&forwards).unwrap_err();
    assert!(error.starts_with("Error: @forward rules must be written before any other rules."), "{error}");
    let forwards = [
        ("b.scss", "@use \"sass:math\"; @forward \"d\"; @import \"c\"; $b: $a;"),
        forwards[2],
        forwards[3],
        forwards[4],
    ];
    let entry = |text| [&[("a.scss", text)], &forwards[..]].concat();
    assert_eq!(run(&entry(".a { @import \"b\"; x: f() $b }")).as_deref(), Ok(".a {\n  x: 1 2;\n}\n"));
    assert!(run(&entry(".a { @import \"b\"; x: $a }")).unwrap_err().starts_with("Error: Undefined variable."));
}

/// The queries and selectors are found by what their text was when they ran.
#[test]
fn places_errors_across_media_queries() {
    let source = "@mixin m($q) { @media #{$q} { .y { @extend .x !optional } } } .#{x} { b: c } @include m(print)";
    let error = run(&[("a.scss", source)]).unwrap_err();
    for marked in ["^ extension", "    ━━ extension @media", "  ━━━━━ extended selector"] {
        assert!(error.contains(marked), "{marked}\n{error}");
    }
}

/// Dart Sass takes the place of what an `@extend` adds from the extender, and
/// that of `&` from the parent.
#[test]
fn warns_about_combinators_after_extend() {
    let places = |source: &str| -> Vec<String> {
        let said = says_in_full(source, Messages::All);
        said.iter().map(|m| m.lines().find(|l| l.contains('^')).unwrap().replace(" invalid selector", "")).collect()
    };
    assert_eq!(places(".c { @extend .a } .a > { b: c }"), ["  |                   ^^", "  | ^^"]);
    assert_eq!(places(".c { &.a + & > { b: c } }"), ["  |      ^^^^^"]);
    assert_eq!(
        places("@mixin m($s) { #{$s} { @content } } @include m(a) { & > { b: c } }"),
        ["  |                ^^^^^"]
    );
}

#[test]
fn reads_plain_css() {
    assert_eq!(
        run(&[("a.css", "a { b: null; c { d: f($e: 1) } }")]).unwrap_err().lines().next(),
        Some("Error: Sass variables aren't allowed in plain CSS.")
    );
    let plain = |scss: &str, css: &str| run(&[("b.scss", scss), ("a.css", css)]).unwrap();
    // Nesting stays, except in a rule of Sass, and copies are like those.
    let css = "a { b: c; d { e: true } } & { f: g; @media h { i: j } }";
    assert_eq!(
        plain("x { @import 'a'; y: z }", css),
        "\
x {\n  & {\n    f: g;\n    @media h {\n      i: j;\n    }\n  }\n}\nx a {\n  b: c;\n  d {\n    e: true;\n  }\n}\nx {\n  y: z;\n}\n"
    );
    assert_eq!(
        plain("@use 'a'; .c { @extend .a }", ".a { b: c; .a & { d: e } }"),
        "\
.a, .c {\n  b: c;\n  .a &, .c & {\n    d: e;\n  }\n}\n"
    );
    assert_eq!(plain("@use 'a'", "a { b: min(1px, 2px) MAX(3px, x) 1///c }"), "a {\n  b: 1px max(3px, x) 1///c;\n}\n");
    assert_eq!(plain("@use 'a'", "@import 'x' screen; @use 'y';"), "@import \"x\" screen;\n@use 'y';\n");
}

#[test]
fn mixes_the_two_syntaxes() {
    let css = "a b {\n  c: 1;\n}\n";
    assert_eq!(run(&[("a.sass", "$x: 1\na\n  b\n    c: $x\n")]).unwrap(), css);
    assert_eq!(run(&[("b.scss", "@import 'a';"), ("a.sass", "=m\n  a b\n    c: 1\n+m\n")]).unwrap(), css);
    assert_eq!(run(&[("b.sass", "@import a\n+m"), ("a.scss", "@mixin m { a b { c: 1 } }")]).unwrap(), css);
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
    let source =
        "@function f($to) { $last: 7px; $i: 1; @while $i <= $to { $last: $i; $new: $i; $i: $i + 1 } @return $last }";
    assert_eq!(css(&format!("{source} a {{ b: f(3); c: f(0) }}")), "a {\n  b: 3;\n  c: 7px;\n}\n");
}

/// Each result was checked against Dart Sass 1.109.0.
#[test]
fn follows_dart_sass_in_rare_cases() {
    // It merges three equal `@extend`s and then misses one.
    let twice = "@use 'b'; x { @extend .a; @extend .a }";
    let error =
        run(&[("a.scss", twice), ("b.scss", "@use 'c'; x { @extend .a }"), ("c.scss", ".a { b: c }")]).unwrap_err();
    assert!(error.starts_with("Error: The target selector was not found."), "{error}");
    // It sees that `x:is(.a, .e) + x.a` covers `.c + x.a + x.a`.
    let user = "@use 'b'; x:is(.a, .e) { @extend .c }";
    let result = run(&[("a.scss", user), ("b.scss", ".c + x.a { b: c; @extend .c }")]).unwrap();
    assert_eq!(result, ".c + x.a, x:is(.a, .e) + x.a, x:is(.a, .e) + x.a + x.a {\n  b: c;\n}\n");
    let cases = [
        // The result of a function that is not the same each time is not kept.
        ("@function f() { @return unique-id() } a { b: f() == f() }", "a {\n  b: false;\n}\n"),
        // It keeps the calculations of a function too, but only there.
        (
            "@function f() { @return calc(1px + 2px) } a { b: f() } @supports (b: f()) { a { b: f() } }",
            "a {\n  b: 3px;\n}\n\n@supports (b: calc(1px + 2px)) {\n  a {\n    b: 3px;\n  }\n}\n",
        ),
        // One member under two names, and a variable that nobody can set.
        ("@use 'sass:math' as *; $pi: 3 !default; a { b: div(4, 2) $pi }", "a {\n  b: 2 3.1415926536;\n}\n"),
        // Something that prints nothing still splits the rule.
        ("a { b: c; d { } f: g }", "a {\n  b: c;\n}\na {\n  f: g;\n}\n"),
        (
            "@media print { @media (x) { a { b: c } } @foo; }",
            "@media print and (x) {\n  a {\n    b: c;\n  }\n}\n@media print {\n  @foo;\n}\n",
        ),
        (".nav > %btn, %btn { b: c } .d { @extend %btn; }", ".d {\n  b: c;\n}\n"),
        ("a { b: adjust-color(hsl(10, 20%, 30%), $red: 27) }", "a {\n  b: hsl(5.3125, 32%, 35.2941176471%);\n}\n"),
        (
            "a { b: inspect(1/3) inspect(rgba(1, 2, 3, 1/3)) }",
            "a {\n  b: 0.3333333333333333 rgba(1, 2, 3, 0.3333333333333333);\n}\n",
        ),
        ("a { b: red(adjust-color(#cde, $lightness: 40%)) }", "a {\n  b: 357;\n}\n"),
        ("a { b: if(sass(true): 1/2) if(true, 1/2, 3) }", "a {\n  b: 1/2 0.5;\n}\n"),
        ("a { b: 1 aNd 2; c: c(1/2=3 d); d: #abcde }", "a {\n  b: 2;\n  c: c(0.5=3 d);\n  d: #abcde;\n}\n"),
        ("$l: 1, 2; a { b: if(false, $l...) }", "a {\n  b: 2;\n}\n"),
        // A value or a selector, depending on what follows.
        (
            "a { *b:c; .d:e {f: g} .d: e {f: g} }",
            "a {\n  *b: c;\n}\na .d:e {\n  f: g;\n}\na {\n  .d: e;\n  .d-f: g;\n}\n",
        ),
        (
            "@media not (a) { b { c: d } } @media (not (a)) { b { c: d } }",
            "@media not (a) {\n  b {\n    c: d;\n  }\n}\n@media not (a) {\n  b {\n    c: d;\n  }\n}\n",
        ),
        // Only a suffix on the first `&` is wrong at the top level.
        ("& &b { c: d }", "& &b {\n  c: d;\n}\n"),
        (":foo(a\n   b  ) x*y { c: d }", ":foo(a\n   b) x* y {\n  c: d;\n}\n"),
        ("a { b: 1702531.44580078125 }", "a {\n  b: 1702531.4458007812;\n}\n"),
    ];
    gives(&cases);
}

/// Found with random stylesheets.
#[test]
fn keeps_known_bugs_fixed() {
    gives(&[
        // No line of a comment is indented if the first is not on its own line.
        ("a{/* 4\n * 5 */}", "a { /* 4\n* 5 */ }\n"),
        ("@media x {a{b: c; /* 4\n\n  * 5 */}}", "@media x {\n  a {\n    b: c; /* 4\n\n* 5 */\n  }\n}\n"),
        ("a{b: c}/* 4\n  * 5\n 6 */", "a {\n  b: c;\n} /* 4\n * 5\n6 */\n"),
        // The condition of an import prints as a string.
        ("@import 'x' supports(selector(a\n  b));", "@import 'x' supports(selector(a b));\n"),
        ("@import 'x' supports(--a: b\n c);", "@import 'x' supports(--a: b c);\n"),
        // The names of functions have no underscore.
        (
            "@function f_g() { @return 1 } a { b: inspect(get-function('f_g')) }",
            "a {\n  b: get-function(\"f-g\");\n}\n",
        ),
        ("@use 'sass:math' as *; $pi: 3 !default; a { b: c }", "a {\n  b: c;\n}\n"),
        ("@use 'sass:math'; math.$pi: 3 !default; a { b: c }", "a {\n  b: c;\n}\n"),
        // A selector before a combinator is never redundant.
        (
            ".c.a{@extend %p; >.n{v:1}} %p%p .b{@extend .a}",
            ".c.a > .n, .c.a .c.b > .n, .c.a .c.b .c.b > .n {\n  v: 1;\n}\n",
        ),
        // `/` divides anywhere inside parentheses, unless a list comes first.
        (
            "a { b: (foo(1/2)); c: ([1/2]); d: (foo(1 2, 3/4)) }",
            "a {\n  b: foo(0.5);\n  c: [0.5];\n  d: foo(1 2, 3/4);\n}\n",
        ),
        ("a { b: (1/2/3 4); c: (1/2 4); d: 1, +7/2 }", "a {\n  b: 0.1666666667 4;\n  c: 1/2 4;\n  d: 1, 3.5;\n}\n"),
        // A call divides, but may then be a side of another `/`.
        ("@function one() { @return 1 } a { b: 1/one()/2 }", "a {\n  b: 1/2;\n}\n"),
        ("a { b: adjust-color(blue, $red: 10%) }", "a {\n  b: rgb(10%, 0%, 100%);\n}\n"),
        ("@if false { a { b: calc(1px+2px) } }", ""),
        // The remainder is never -0.
        ("@use 'sass:math'; a { b: math.div(1, -4 % 0.5) }", "a {\n  b: calc(infinity);\n}\n"),
    ]);
    rejects(&[
        "@use 'sass:math' as *; $pi: 3;",
        "@use 'sass:math' as *; @function f() { $pi: 3 !global; @return 1 } a { b: f() }",
        "@use 'sass:math'; math.$pi: 3;",
        "$pi: 3; @use 'sass:math' as *;",
        "a { b: calc(1px+2px) }",
        "a { b: min(1+2) }",
        "a { b: change-color(blue, $green: 10px) }",
    ]);
}

/// Errors in code that never runs count too.
#[test]
fn rejects_invalid_code_anywhere() {
    rejects(&[
        "@if false { b: c; }",
        "@if false { @extend .x; }",
        "@media print { @media screen { b: c } }",
        "@mixin m { a {{ b: c } } }",
        "a { b: 1 --2.5 }",
        ".a { b: c; @extend .zz; @extend .zz; }",
    ]);
}

/// A remembered result must not survive a change of what the function read.
#[test]
fn function_results_follow_globals() {
    let source =
        "$x: 1; @function f($a) { @return $a + $x } a { b: f(1); $x: 5 !global; c: f(1); $x: 1 !global; d: f(1) }";
    assert_eq!(css(source), "a {\n  b: 2;\n  c: 6;\n  d: 2;\n}\n");
    // Whether `!default` sets anything depends on the variable too.
    let source =
        "$x: 1; @function f() { $x: 5 !default !global; @return 1 } a { b: f() } $x: null; c { d: f(); e: $x }";
    assert_eq!(css(source), "a {\n  b: 1;\n}\n\nc {\n  d: 1;\n  e: 5;\n}\n");
}

/// Which variable a name means, in blocks and loops.
#[test]
fn finds_the_variable_in_sight() {
    // A variable that may not exist does not get what an earlier block left.
    let source = "$y: 5; @function g($a) { @each $q in 1 { $z: 6 } $y: 7 !default; @return $y $a } a { b: g(3) }";
    assert_eq!(css(source), "a {\n  b: 5 3;\n}\n");
    // `!default !global` looks at a local variable first.
    let source = "$x: 1; @function f() { $x: null; $x: 2 !default !global; @return 1 } a { b: f(); c: $x }";
    assert_eq!(css(source), "a {\n  b: 1;\n  c: 2;\n}\n");
    // The second round of the outer loop finds what the first one set.
    let source = "$w: 6; a { @each $i in 1 2 { @each $q in a { @each $r in a { b: $w } } $w: 3 } }";
    assert_eq!(css(source), "a {\n  b: 6;\n  b: 3;\n}\n");
}

/// Row A of plan 010: variables that may or may not exist.
#[test]
fn finds_variables_that_may_not_exist() {
    gives(&[
        (
            "$size: 1; .a { @each $i in 1 2 { now: inspect($size) variable-exists(late);
             @if $i == 1 { $size: 2 !global; } @if $i == 1 { $late: here; } $late: $i; $size: 3; } after: $size; }",
            ".a {\n  now: 1 false;\n  now: 3 true;\n  after: 2;\n}\n",
        ),
        (
            "a { @each $i in 1 2 { @each $q in b { c: variable-exists(z); $z: 1 } $z: null } }",
            "a {\n  c: false;\n  c: true;\n}\n",
        ),
        (
            "$w: 6; a { @each $i in 1 2 { @each $q in a { b: $w; $w: 1 !default } $w: 3 } }",
            "a {\n  b: 6;\n  b: 3;\n}\n",
        ),
        // The function may ask for any name.
        (
            "a { $x: 1; b: variable-exists(\"#{x}\") call(get-function(variable-exists), y) call(get-function(global-variable-exists), x); }",
            "a {\n  b: true false false;\n}\n",
        ),
    ]);
    // It makes a variable of the block, unless one of that name was set before.
    let used = |source| run(&[("b.scss", source), ("a.scss", "$x: 1;")]).unwrap();
    assert_eq!(used("@use 'a' as *; @if true { $x: 2 } b { c: $x }"), "b {\n  c: 1;\n}\n");
}

/// Equal colors share an id, but keep the way each was written.
#[test]
fn loads_css_in_a_block() {
    let both = run(&[
        (
            "a.scss",
            "@use 'sass:meta'; $color: red; .theme { @import 'b-part'; size: $size; }
             .other { @include meta.load-css('b-module', $with: (color: blue)); }",
        ),
        ("_b-part.scss", "$size: 2px; $color: green; p { color: $color; }"),
        ("_b-module.scss", "$color: black !default; q { color: $color; } @media print { q { color: $color; } }"),
    ]);
    let expected = ".theme p {\n  color: green;\n}\n.theme {\n  size: 2px;\n}\n\n.other q {\n  color: blue;\n}\n\
                    @media print {\n  .other q {\n    color: blue;\n  }\n}\n";
    assert_eq!(both.unwrap(), expected);
    // Its own `@extend`s stay inside, and others reach what was loaded.
    let extended = run(&[
        ("a.scss", "@use 'sass:meta'; @use 'b'; .p { @include meta.load-css('b'); } .x { @extend .b; }"),
        ("b.scss", "@use 'c'; .b { @extend .c; }"),
        ("c.scss", "/* 1 */ .c { d: e }"),
    ]);
    let expected = "/* 1 */\n.c, .b, .x {\n  d: e;\n}\n\n.p {\n  /* 1 */\n}\n.p .c, .p .b, .p .x {\n  d: e;\n}\n";
    assert_eq!(extended.unwrap(), expected);
    // What is wrong in a file matters only if it is loaded.
    let broken = |source| run(&[("a.scss", source), ("b.scss", "a { b: c")]);
    assert!(broken("@media print { @import 'b'; }").unwrap_err().contains("expected end of rule."));
    assert_eq!(broken("@media print { @media screen { @import 'b'; } }").unwrap(), "");
    let part = |source| run(&[("a.scss", source), ("b.scss", "$g: 1 !global; @if false { $h: 1 !global; }")]).unwrap();
    assert_eq!(
        part("a { @import 'b'; c: $g inspect($h) variable-exists(h) global-variable-exists(h); }"),
        "a {\n  c: 1 null true false;\n}\n"
    );
}

#[test]
fn equal_colors_keep_their_spelling() {
    assert_eq!(
        css("a { b: red; c: #f00; d: #ff0000; e: red == #f00 }"),
        "a {\n  b: red;\n  c: #f00;\n  d: #ff0000;\n  e: true;\n}\n"
    );
}

/// A missing channel is not the same as one that is 0.
#[test]
fn compares_and_prints_colors_of_every_space() {
    gives(&[
        (
            "a { b: rgb(0 0 0) == rgb(none 0 0); c: lab(0% 0 0) == lab(0% 0 0); d: lab(0% 0 0) == lab(0% none 0) }",
            "a {\n  b: false;\n  c: true;\n  d: false;\n}\n",
        ),
        (
            "$m: (oklch(50% 0 0): 1, oklch(50% 0 none): 2); a { b: map-get($m, oklch(0.5 0 0deg)) map-get($m, oklch(0.5 0 none)) }",
            "a {\n  b: 1 2;\n}\n",
        ),
        // Only the legacy spaces are alike.
        ("a { b: hsl(0, 100%, 50%) == red; c: color(srgb 1 0 0) == red }", "a {\n  b: true;\n  c: false;\n}\n"),
        (
            "@use 'sass:color'; a { b: color.to-space(gray, lch) color.to-space(gray, hsl); c: color.hwb(0, 60%, 40%) }",
            "a {\n  b: lch(53.5850134522% 0 none) hsl(0, 0%, 50.1960784314%);\n  c: #999999;\n}\n",
        ),
        (
            "@use 'sass:color'; a { b: color.adjust(lch(50% 20 30deg), $chroma: 5, $hue: -40deg); c: color.scale(oklab(0.5 0.1 0), $a: 50%) }",
            "a {\n  b: lch(50% 25 350deg);\n  c: oklab(50% 0.25 0);\n}\n",
        ),
    ]);
    rejects(&[
        "@use 'sass:color'; a { b: color.adjust(lab(50% none 0), $a: 1) }",
        "@use 'sass:color'; a { b: color.adjust(red, $chroma: 1) }",
        "@use 'sass:color'; a { b: color.lighten(red, 10%) }",
        "a { b: lighten(lab(50% 0 0), 10%) }",
    ]);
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
    assert!(error.starts_with("Error: The target selector was not found."), "{error}");
}

#[test]
fn slash_makes_a_slash_separated_list() {
    gives(&[
        ("@use 'sass:list'; a { b: list.slash(1/2, 3 4, (5, 6)) }", "a {\n  b: 0.5 / 3 4 / 5, 6;\n}\n"),
        (
            "@use 'sass:list'; a { b: list.slash((1 2)...); c: list.slash(1, null, 3) }",
            "a {\n  b: 1 / 2;\n  c: 1 / 3;\n}\n",
        ),
        (
            "@use 'sass:list' as *; a { b: slash(1, 2); c: separator(slash(1, 2)) }",
            "a {\n  b: 1 / 2;\n  c: slash;\n}\n",
        ),
        ("@use 'sass:list'; a { b: rgb(list.slash(1 2 3, 0.5)) }", "a {\n  b: rgba(1, 2, 3, 0.5);\n}\n"),
        // Only the module has it.
        ("a { b: slash(1, 2) }", "a {\n  b: slash(1, 2);\n}\n"),
    ]);
    rejects(&[
        "@use 'sass:list'; a { b: list.slash(1) }",
        "@use 'sass:list'; a { b: list.slash(1) }",
        "@use 'sass:list'; a { b: list.slash(1, 2, $c: 3) }",
    ]);
}

#[test]
fn prints_plain_css_imports() {
    gives(&[
        // Every kind of URL. Interpolation counts only in an unquoted one.
        (
            "@import 'x.css', '//x.y', \"http://x\", 'https://x';",
            "@import 'x.css';\n@import '//x.y';\n@import \"http://x\";\n@import 'https://x';\n",
        ),
        (
            "@import url(x), url('y z'), url(a#{1 + 1}b), 'x#{1}.css';",
            "@import url(x);\n@import url(\"y z\");\n@import url(a2b);\n@import 'x#{1}.css';\n",
        ),
        // What may follow it.
        (
            "$w: 3px; @import 'x' screen and (min-width: $w), print;",
            "@import 'x' screen and (min-width: 3px), print;\n",
        ),
        ("@import 'x' #{print} and (1px < width <= 2px), a;", "@import 'x' print and (1px < width <= 2px), a;\n"),
        ("@import 'x' supports(a: 1 + 1) layer(b) screen;", "@import 'x' supports(a: 2) layer(b) screen;\n"),
        (
            "@import 'x' supports(not (c: d)), 'y' supports(selector(a > b));",
            "@import 'x' supports(not (c: d));\n@import 'y' supports(selector(a > b));\n",
        ),
        // In a block it stays where it is.
        (
            "a { b: c; @import 'x.css'; @media print { @import url(y) } }",
            "a {\n  b: c;\n  @import 'x.css';\n}\n@media print {\n  a {\n    @import url(y);\n  }\n}\n",
        ),
        ("@mixin m { @import 'x.css' } a { @include m } @include m;", "@import 'x.css';\na {\n  @import 'x.css';\n}\n"),
        // At the top level it goes before all but the comments above it.
        (
            "/* 1 */ @import 'x.css'; /* 2 */\na { b: c }\n/* 3 */\n@import 'y.css';\n/* 4 */",
            "/* 1 */\n@import 'x.css'; /* 2 */\n@import 'y.css';\na {\n  b: c;\n}\n\n/* 3 */\n/* 4 */\n",
        ),
    ]);
    rejects(&[
        "@import 'x.css' (a: );",
        "@import 'x.css' supports(a);",
        "@import 'x.css",
        "@import url(x) 'y';",
        "@import x;",
    ]);
}

/// Each module's imports go to the top, with the comments before them.
#[test]
fn moves_imports_of_modules_to_the_top() {
    let out = run(&[
        ("a.scss", "/* 1 */\n@use 'b';\n/* 2 */\n@import 'x.css';\na { b: c }"),
        ("b.scss", "/* 3 */\n@use 'c';\nb { c: d }\n@import 'y.css';\n/* 4 */"),
        ("c.scss", "/* 5 */\n@import 'z.css';\n/* 6 */"),
    ]);
    let expected = "/* 1 */\n/* 3 */\n/* 5 */\n@import 'z.css';\n@import 'y.css';\n/* 2 */\n@import 'x.css';\n/* 6 */\nb {\n  c: d;\n}\n\n/* 4 */\na {\n  b: c;\n}\n";
    assert_eq!(out.unwrap(), expected);
}

/// A comment stays on the line of what Dart Sass prints before it.
#[test]
fn keeps_comments_on_their_line() {
    gives(&[
        (
            "a { b: c } /* 1 */\nd { /* 2 */ e: f; /* 3 */\n  /* 4 */ }",
            "a {\n  b: c;\n} /* 1 */\nd { /* 2 */\n  e: f; /* 3 */\n  /* 4 */\n}\n",
        ),
        ("a { b { c: d } /* 1 */ e: f }", "a b {\n  c: d;\n}\na { /* 1 */\n  e: f;\n}\n"),
        // What was written before it may have moved, or print nothing.
        ("a {\n  b { c: d }\n} /* 1 */", "a b {\n  c: d;\n}\n\n/* 1 */\n"),
        ("a {\n  @media print { b: c }\n} /* 1 */", "@media print {\n  a {\n    b: c;\n  }\n}\n\n/* 1 */\n"),
        ("a { b: c }\n%d { e: f } /* 1 */", "a {\n  b: c;\n}\n\n/* 1 */\n"),
        ("a { b: c;\n  @at-root { /* 1 */ } }", "a {\n  b: c;\n} /* 1 */\n"),
    ]);
}

/// `$module` is a namespace of the file with the call. A name counts there as
/// that module's users see it.
#[test]
fn finds_members_of_a_module() {
    let out = run(&[
        (
            "a.scss",
            "@use 'b';
            @use 'c' as d;
            a {
              b: function-exists(f_g, b) function-exists(-p, b) mixin-exists(m, b) global-variable-exists(v, b);
              c: function-exists(p-f-g, d) function-exists(f-g, d) mixin-exists(p-m, d) global-variable-exists(p-v, d);
              d: call(get-function(p-f-g, $module: d), 2) get-function(f-g, $module: b) == get-function(p-f-g, $module: d);
              e: function-exists(b.name(), b);
            }",
        ),
        (
            "b.scss",
            "@use 'sass:map' as b;
            $v: 1;
            @function f-g($a) { @return $a * 2 }
            @function -p() { @return 1 }
            @function name() { @return to-lower-case('GET') }
            @mixin m {}",
        ),
        ("c.scss", "@forward 'b' as p-* hide p-m;"),
    ]);
    let expected = "a {\n  b: true false true true;\n  c: true false false true;\n  d: 4 true;\n  e: false;\n}\n";
    assert_eq!(out.unwrap(), expected);
}

#[test]
fn finds_members_of_built_in_modules() {
    gives(&[
        (
            "@use 'sass:list'; a { b: function-exists(slash, list) function-exists(slash, $module: 'list') function-exists(merge, list) }",
            "a {\n  b: true true false;\n}\n",
        ),
        (
            "@use 'sass:math'; a { b: global-variable-exists(pi, math) global-variable-exists(tau, math) }",
            "a {\n  b: true false;\n}\n",
        ),
        (
            "@use 'sass:meta'; a { b: mixin-exists(load-css, meta) mixin-exists(inspect, meta) }",
            "a {\n  b: true false;\n}\n",
        ),
        (
            "@use 'sass:math' as *; a { b: function-exists(div) global-variable-exists(pi) mixin-exists(div) }",
            "a {\n  b: true true false;\n}\n",
        ),
        // Those that the engine lacks exist too.
        (
            "@use 'sass:map'; a { b: function-exists(deep-merge, map) inspect(get-function(deep-merge, $module: map)) }",
            "a {\n  b: true get-function(\"deep-merge\");\n}\n",
        ),
        // It goes by its name in the module, and is not the global function.
        (
            "@use 'sass:map'; a { b: call(get-function(get, $module: map), (c: d), c) inspect(get-function(get, $module: map)) }",
            "a {\n  b: d get-function(\"get\");\n}\n",
        ),
        ("@use 'sass:list'; a { b: get-function(nth, $module: list) == get-function(nth) }", "a {\n  b: false;\n}\n"),
        // The global functions count with any module, but only as they are written.
        (
            "@use 'sass:list'; a { b: function-exists(map-get, list) function-exists(map_get, list) function-exists(map_get) }",
            "a {\n  b: false false true;\n}\n",
        ),
    ]);
    rejects(&[
        "a { b: function-exists(get, map) }",
        "@use 'sass:map' as m; a { b: global-variable-exists(get, map) }",
        "@use 'sass:map'; a { b: mixin-exists(get, 1) }",
        "@use 'sass:map'; a { b: inspect(get-function(slash, $module: map)) }",
        "@use 'sass:map'; a { b: inspect(get-function(get, $css: true, $module: map)) }",
    ]);
}

/// A file with uses of its own doesn't share them with the one that imports
/// it, which the engine can't tell apart.
/// Such a file has namespaces of its own, and what it forwards is in sight
/// where it is imported.
#[test]
fn lists_members_in_the_order_of_dart_sass() {
    let list = "@use 'sass:meta'; @use 'o'; $m: meta.get-module('o'); a { b: meta.inspect(meta.module-variables($m)) }";
    let (p, r) = (("_p.scss", "@forward 'r'; $b: p; $c: p"), ("_r.scss", "$a: r; $c: r; $d: r"));
    // What it forwards comes first, then its own as they were first set.
    let result =
        run(&[("a.scss", list), ("_o.scss", "@forward 'p'; @function f() { @return $z } $b: own; $z: own"), p, r])
            .unwrap();
    assert_eq!(result, "a {\n  b: (\"a\": r, \"c\": p, \"d\": r, \"b\": own, \"z\": own);\n}\n");
    // An import takes the place of what was forwarded before.
    let result = run(&[
        ("a.scss", list),
        ("_o.scss", "$own: 1; $b: gone; @import 'i'; $own2: 2; @import 'j'"),
        ("_i.scss", "@forward 's'; $here: 1"),
        ("_s.scss", "$b: s; $c: s"),
        ("_j.scss", "@forward 't'"),
        ("_t.scss", "$c: t; $d: t"),
    ]);
    assert_eq!(result.unwrap(), "a {\n  b: (\"b\": s, \"c\": t, \"d\": t, \"own\": 1, \"here\": 1, \"own2\": 2);\n}\n");
}

#[test]
fn imports_files_that_use_modules() {
    let lib = "$color: blue !default; @function double($n) { @return $n * 2; } .lib { color: $color; }";
    let old =
        "@use 'sass:map'; @use 'c-lib'; @forward 'c-lib'; .old { color: c-lib.$color; width: map.get((w: 1px), w); }";
    let import = |source| run(&[("a.scss", source), ("_c-lib.scss", lib), ("_c-old.scss", old)]);
    let css = ".lib {\n  color: blue;\n}\n\n.old {\n  color: blue;\n  width: 1px;\n}\n\n.a {\n  color: blue;\n  width: 4px;\n}\n";
    let user = "$color: red; @import 'c-old'; .a { color: $color; width: double(2px); }";
    assert_eq!(import(user).unwrap(), css);
    // The variables in sight replace the defaults of what loads by `@forward`.
    let first = run(&[("a.scss", user), ("_c-lib.scss", lib), ("_c-old.scss", "@forward 'c-lib';")]).unwrap();
    assert_eq!(first, ".lib {\n  color: red;\n}\n\n.a {\n  color: red;\n  width: 4px;\n}\n");
    // In a block that holds until the block ends.
    let css = ".s .lib {\n  color: blue;\n}\n.s .old {\n  color: blue;\n  width: 1px;\n}\n.s {\n  a: 4;\n  c: green;\n}\n\n.t {\n  a: double(2);\n}\n";
    let user = ".s { $color: red; @import 'c-old'; a: double(2); $color: green; c: $color; } .t { a: double(2); }";
    assert_eq!(import(user).unwrap(), css);
    // Neither file sees the namespaces of the other.
    let user = "@use 'sass:map'; @import 'b'; a { b: function-exists(get, map); c: function-exists(nth, list) }";
    let error = run(&[("a.scss", user), ("b.scss", "@use 'sass:list'; c { d: list.nth(1, 1) }")]).unwrap_err();
    assert!(error.contains("There is no module with namespace \"list\"."), "{error}");
}

/// Dart Sass drops a selector if another one covers it, but not if that is less
/// specific than the rule that first used one of its parts in an `@extend`.
#[test]
fn extends_by_where_a_selector_was_written() {
    gives(&[
        (
            ".c { x: y } .a.b { @extend .c } .a.b.d { @extend .c } .a { @extend .b }",
            ".c, .a.b.d, .a.d, .a.b, .a {\n  x: y;\n}\n",
        ),
        // A rule that extends itself and something else.
        (
            ".p.b > .c { w: x } .b ~ .d { @extend .p; @extend .b }",
            ".p.b > .c, .b ~ .d > .c, .b ~ .d ~ .d > .c, .b ~ .b ~ .d ~ .d ~ .d > .c {\n  w: x;\n}\n",
        ),
        // What `&` stands for was written in the rule around it.
        (".b { .b:is(&, x) { p: 1 } @extend x }", ".b:is(.b, x, .b) {\n  p: 1;\n}\n"),
        (".a, .a { b: c } .d { @extend .a }", ".a, .d {\n  b: c;\n}\n"),
        (".a:before { b: c } .d { @extend ::before }", ".a:before, .a.d {\n  b: c;\n}\n"),
        // Lines and placeholders in arguments.
        (
            "@media print { :is(.a,\n.b) { c: d } .e { @extend .a } }",
            "@media print {\n  :is(.a, .e,\n  .b) {\n    c: d;\n  }\n}\n",
        ),
        (".a:is(.b, %p):not(%p) { c: d } :not(%p) e { f: g }", ".a:is(.b) {\n  c: d;\n}\n\n* e {\n  f: g;\n}\n"),
        // A placeholder can show by the time the next block starts.
        (
            ".a { @media print { b: c } %p { d: e } .q { @extend %p } f: g }",
            "@media print {\n  .a {\n    b: c;\n  }\n}\n.a .q {\n  d: e;\n}\n.a {\n  f: g;\n}\n",
        ),
    ]);
    let clash = run(&[("a.scss", ".x { a: b } .b { @extend .x } @media print { .c { @extend .b } }")]).unwrap_err();
    assert!(clash.contains("across media queries") && clash.contains("target selector"), "{clash}");
}

/// They are like the variables of the block, whose later changes they see.
#[test]
fn defines_mixins_and_functions_in_blocks() {
    let source = "@use 'sass:meta';
        .a {
          $n: 1;
          @mixin show($x) { value: $n + $x; @content; }
          $n: 5;
          @include show(4);
          @include meta.apply(meta.get-mixin('show'), 1) { extra: yes; }
        }
        .b { exists: mixin-exists(show); }";
    let css = ".a {\n  value: 9;\n  value: 6;\n  extra: yes;\n}\n\n.b {\n  exists: false;\n}\n";
    assert_eq!(run(&[("a.scss", source)]).unwrap(), css);
    gives(&[
        // They call each other and set variables of the block.
        (
            "a { @function f() { $n: $n + 1; @return g() } @function g() { @return $n } $n: 1; b: f() f(); c: $n }",
            "a {\n  b: 2 3;\n  c: 3;\n}\n",
        ),
        // An inner one hides an outer one until its block ends.
        (
            "@mixin m { b: c } a { d { @mixin m { e: f } @include m } @include m }",
            "a d {\n  e: f;\n}\na {\n  b: c;\n}\n",
        ),
        // A reference outlives the block, and so do its variables.
        (
            "$f: null; a { $n: 1; @function f() { $n: $n + 1; @return $n } $f: get-function(f) !global } b { $x: 9; c: call($f) call($f) }",
            "b {\n  c: 2 3;\n}\n",
        ),
        (
            "@use 'sass:meta'; @mixin m { @content } a { b: meta.inspect(meta.get-mixin(m)) meta.accepts-content(meta.get-mixin(m)) }",
            "a {\n  b: get-mixin(\"m\") true;\n}\n",
        ),
    ]);
    let rejected = [
        ("a { @if true { @mixin m { b: c } } }", "Mixins may not be declared in control directives."),
        ("@mixin m { a { @function f() { @return 1 } } }", "Mixins may not contain function declarations."),
        ("@use 'sass:meta'; @include meta.apply(1);", "$mixin: 1 is not a mixin reference."),
        ("@use 'sass:meta'; @include meta.apply(meta.get-mixin('x'));", "Mixin not found: \"x\""),
    ];
    for (source, message) in rejected {
        let error = run(&[("a.scss", source)]).unwrap_err();
        assert!(error.contains(message), "{error}");
    }
}

#[test]
fn leaves_the_blocks_that_at_root_names() {
    gives(&[
        // Without a query only the rules go.
        ("@media x { a { @at-root { b { c: d } } } }", "@media x {\n  b {\n    c: d;\n  }\n}\n"),
        (
            "@supports (x) { @foo { a { @at-root &-b { c: d } } } }",
            "@supports (x) {\n  @foo {\n    a-b {\n      c: d;\n    }\n  }\n}\n",
        ),
        // With one, the other blocks go around what is in it.
        (
            "@media x { a { b: c; @at-root (without: media) { d: e } f: g } }",
            "@media x {\n  a {\n    b: c;\n    f: g;\n  }\n}\na {\n  d: e;\n}\n",
        ),
        (
            "@media x { @supports (y) { a { @at-root (without: media rule) { b { c: d } } } } }",
            "@supports (y) {\n  b {\n    c: d;\n  }\n}\n",
        ),
        (
            "@media x { @foo y { a { @at-root (with: foo) { b { c: d } } } } }",
            "@media x {\n  @foo y {}\n}\n@foo y {\n  b {\n    c: d;\n  }\n}\n",
        ),
        ("@media x { a { @at-root (without: all) { &:hover { b: c } } } }", "a:hover {\n  b: c;\n}\n"),
        ("$q: media; @media x { a { @at-root (WITHOUT: #{$q}) { b: c } } }", "a {\n  b: c;\n}\n"),
        // What is outside all that goes is not opened again.
        ("@foo { @media x { a { @at-root (without: media) { b: c } } } }", "@foo {\n  a {\n    b: c;\n  }\n}\n"),
        (
            "@media x { a { @at-root (without: media) { @media y { b: c } } } }",
            "@media y {\n  a {\n    b: c;\n  }\n}\n",
        ),
        // Nothing goes.
        ("a { b { c: d } @at-root (without: media) { e: f } g: h }", "a b {\n  c: d;\n}\na {\n  e: f;\n  g: h;\n}\n"),
        // A block that is left and goes on opens again, once.
        (
            "@supports (x) { @at-root (without: supports) { a { b: c } } d { e: f } g { h: i } }",
            "a {\n  b: c;\n}\n\n@supports (x) {\n  d {\n    e: f;\n  }\n  g {\n    h: i;\n  }\n}\n",
        ),
        (
            "@keyframes k { from { a: b; @at-root (without: all) { c { d: e } } f: g } }",
            "@keyframes k {\n  from {\n    a: b;\n    f: g;\n  }\n}\nc {\n  d: e;\n}\n",
        ),
        // Copies of a rule are extended with it.
        ("@media x { .a { @at-root (without: media) { b: c } } .d { @extend .a } }", ".a, .d {\n  b: c;\n}\n"),
    ]);
    rejects(&[
        // Declarations need a rule, or an at-rule that opens again.
        "a { @at-root { b: c } }",
        "@foo { a { @at-root { b: c } } }",
        "a { @at-root (without: rule) { @extend .b } } .b { c: d }",
        "a { @keyframes k { @at-root .b { c: d } } }",
        "a { @at-root (without media) { b: c } }",
        "a { @at-root (without: media, rule) { b: c } }",
        "a { @at-root (outside: media) { b: c } }",
        "a { @at-root (without: 1) { b: c } }",
        "a { @at-root (without: media) d { b: c } }",
    ]);
}

/// A host with one function, which counts its calls, and one importer.
#[test]
fn asks_the_host_once() {
    struct Colors;
    impl Importer for Colors {
        fn canonicalize(&self, url: &str, _: &Context) -> Result<Option<String>, String> {
            Ok(url.starts_with("host:").then(|| url.to_owned()))
        }
        fn load(&self, url: &str) -> Result<Option<Loaded>, String> {
            let text = "$main: teal; a { b: \"é\\\\ %\" }".to_owned();
            Ok((url == "host:colors").then_some(Loaded { text, syntax: Syntax::Scss, source_map_url: None }))
        }
    }
    let count = Cell::new(0.0);
    let next = |_: &[Value]| {
        count.set(count.get() + 1.0);
        Ok(Value::Number(Number { value: count.get(), numerators: vec![], denominators: vec![], slash: None }))
    };
    let run = |source: &str| {
        count.set(0.0);
        let mut tree = FileTree::default();
        tree.insert("/a.scss".to_owned(), source.as_bytes().to_vec());
        let options = Options { functions: &[("next()", &next)], importers: &[&Colors], ..Options::default() };
        let css = compile(&tree, "/a.scss", &options).map(|output| output.css).map_err(|e| shown(&e.error));
        (css, count.get())
    };
    let source = "@use \"host:colors\";\n@function twice($x) { @return next() + $x; }\n\
                  .a { color: colors.$main; b: twice(1) twice(1) next(); }";
    assert_eq!(
        run(source),
        (
            Ok("@charset \"UTF-8\";\na {\n  b: \"é\\\\ %\";\n}\n\n.a {\n  color: teal;\n  b: 2 3 3;\n}\n".to_owned()),
            3.0
        )
    );
    let mut tree = FileTree::default();
    tree.insert("/a.scss".to_owned(), b"@use \"host:colors\";".to_vec());
    let options = Options { importers: &[&Colors], source_map: true, ..Options::default() };
    let map = compile(&tree, "/a.scss", &options).ok().unwrap().map.unwrap();
    assert_eq!(map.sources, ["data:;charset=utf-8,$main:%20teal;%20a%20%7B%20b:%20%22%C3%A9%5C%5C%20%25%22%20%7D"]);
    // This starts over to find the places of the error.
    let across = "@use \"host:colors\"; .a { b: next() next() } @media print { .b { @extend .a; } }";
    let (error, calls) = run(across);
    assert!(error.unwrap_err().contains("You may not @extend selectors across media queries."));
    assert_eq!(calls, 2.0);
    let (error, _) = run("@use \"host:other\";");
    assert!(error.unwrap_err().starts_with("Error: Can't find stylesheet to import."));
}

#[test]
fn passes_any_color_to_the_host_and_back() {
    let seen = RefCell::new(Vec::new());
    let same = |a: &[Value]| {
        seen.borrow_mut().push(a[0].clone());
        Ok(a[0].clone())
    };
    let spaces = [
        ("rgb(1 2 3)", ColorSpace::Rgb, "rgb(1, 2, 3)"),
        ("hsl(1 2% 3%)", ColorSpace::Hsl, "hsl(1, 2%, 3%)"),
        ("hwb(1 2% 3%)", ColorSpace::Hwb, "hsl(1, 95.9595959596%, 49.5%)"),
        ("color(srgb 1 2 3)", ColorSpace::Srgb, "color(srgb 1 2 3)"),
        ("color(srgb-linear 1 2 3)", ColorSpace::SrgbLinear, "color(srgb-linear 1 2 3)"),
        ("color(display-p3 1 2 3)", ColorSpace::DisplayP3, "color(display-p3 1 2 3)"),
        ("color(display-p3-linear 1 2 3)", ColorSpace::DisplayP3Linear, "color(display-p3-linear 1 2 3)"),
        ("color(a98-rgb 1 2 3)", ColorSpace::A98Rgb, "color(a98-rgb 1 2 3)"),
        ("color(prophoto-rgb 1 2 3)", ColorSpace::ProphotoRgb, "color(prophoto-rgb 1 2 3)"),
        ("color(rec2020 1 2 3)", ColorSpace::Rec2020, "color(rec2020 1 2 3)"),
        ("color(xyz 1 2 3)", ColorSpace::XyzD65, "color(xyz 1 2 3)"),
        ("color(xyz-d50 1 2 3)", ColorSpace::XyzD50, "color(xyz-d50 1 2 3)"),
        ("lab(1% 2 3)", ColorSpace::Lab, "lab(1% 2 3)"),
        ("lch(1% 2 3deg)", ColorSpace::Lch, "lch(1% 2 3deg)"),
        ("oklab(1 0.2 0.3)", ColorSpace::Oklab, "oklab(100% 0.2 0.3)"),
        ("oklch(1 0.2 3deg)", ColorSpace::Oklch, "oklch(100% 0.2 3deg)"),
    ];
    let missing = ("oklch(none 0.2 3deg / none)", ColorSpace::Oklch, "oklch(none 0.2 3deg / none)");
    for (i, (source, space, expected)) in spaces.into_iter().chain([missing]).enumerate() {
        let mut tree = FileTree::default();
        tree.insert("/a.scss".to_owned(), format!("a {{ b: same({source}) }}").into_bytes());
        let options = Options { functions: &[("same($color)", &same)], ..Options::default() };
        let css = compile(&tree, "/a.scss", &options).map(|output| output.css).map_err(|e| shown(&e.error));
        assert_eq!(css, Ok(format!("a {{\n  b: {expected};\n}}\n")));
        let Value::Color(color) = &seen.borrow()[i] else { panic!("{source} is not a color") };
        assert_eq!(color.space, space);
        let lacks = source.contains("none");
        assert_eq!((color.channels[0].is_none(), color.alpha.is_none()), (lacks, lacks), "{source}");
        assert!(color.channels[1].is_some() && color.channels[2].is_some(), "{source}");
    }
}

/// Every kind of value stays what it was.
#[test]
fn passes_any_value_to_the_host_and_back() {
    let first = RefCell::new(None);
    let run = |source: &str| {
        let same = |a: &[Value]| Ok(a[0].clone());
        let kept = |a: &[Value]| Ok(first.borrow_mut().get_or_insert_with(|| a[0].clone()).clone());
        let first_item = |a: &[Value]| match &a[0] {
            Value::List { items, .. } => Ok(items[0].clone()),
            _ => Err("no list".to_owned()),
        };
        let made = |_: &[Value]| Ok(Value::Color(Color::new(ColorSpace::Hsl, [Some(1.0), None, Some(2.0)], Some(0.5))));
        let known = |a: &[Value]| {
            assert!(matches!(&a[0], Value::Arguments(rest) if rest.keywords().len() < 2));
            Ok(a[0].clone())
        };
        let read = |a: &[Value]| {
            let Value::Arguments(rest) = &a[0] else { panic!("no arguments") };
            Ok(Value::Map(
                rest.keywords()
                    .iter()
                    .map(|(name, value)| (Value::String { text: name.clone(), quoted: false }, value.clone()))
                    .collect(),
            ))
        };
        let looks = |a: &[Value]| match &a[0] {
            Value::List { items, .. } => match &items[0] {
                Value::Arguments(rest) => Ok(rest.keywords()[0].1.clone()),
                _ => Err("no arguments".to_owned()),
            },
            _ => Err("no list".to_owned()),
        };
        let wrong = |a: &[Value]| match &a[0] {
            Value::Null => Err("no value".to_owned()),
            Value::Bool(true) => Ok(Value::Calculation { name: "min".to_owned(), arguments: vec![] }),
            Value::Bool(false) => Ok(Value::Calculation { name: "round".to_owned(), arguments: vec![] }),
            _ => Ok(Value::List { items: vec![Value::Null; 2], separator: Separator::Undecided, brackets: false }),
        };
        let mut tree = FileTree::default();
        let start = "@use 'sass:list'; @use 'sass:math'; @use 'sass:meta';\n";
        tree.insert("/a.scss".to_owned(), format!("{start}{source}").into_bytes());
        let functions: &[(&str, &dyn new_engine::host::Function)] = &[
            ("same($value)", &same),
            ("same-rest($values...)", &known),
            ("read($values...)", &read),
            ("kept($value)", &kept),
            ("made()", &made),
            ("first($x)", &first_item),
            ("read-not($values...)", &same),
            ("wrong($value)", &wrong),
            ("looks($value)", &looks),
        ];
        let options = Options { functions, ..Options::default() };
        compile(&tree, "/a.scss", &options)
            .map(|output| output.css)
            .map_err(|e| shown(&e.error).lines().next().unwrap().to_owned())
    };
    let values = [
        "null",
        "true",
        "false",
        "1.5",
        "math.div(1px * 1em, 1s * 1x)",
        "math.div(1, 2)",
        "(1/2)",
        "\"a b\"",
        "a",
        "()",
        "[]",
        "(a,)",
        "(a, b)",
        "(a b)",
        "[a b]",
        "math.div(a, b)",
        "red",
        "#ABCDEF",
        "(a: 1, b: (c d))",
        "calc(1px + 2%)",
        "calc((1px + 2%) * var(--a) / (3px - 1em))",
        "min(1px, 2vw)",
        "max(1px, 2vw)",
        "clamp(1px, 2vw, 3%)",
        "meta.get-function(\"red\")",
        "meta.get-module(\"math\")",
        "list.slash(1px, 2px)",
    ];
    for value in values {
        let source = format!("a {{ b: meta.inspect(same({value})) (same({value}) == {value}) }}");
        let expected = format!("a {{ b: meta.inspect({value}) true }}");
        assert_eq!(run(&source), run(&expected), "{value}");
        assert!(run(&source).is_ok(), "{value}");
    }
    let gives = |source: &str, value: &str| {
        assert_eq!(run(&format!("{source} a {{ b: $x }}")), Ok(format!("a {{\n  b: {value};\n}}\n")))
    };
    gives("$x: null; @mixin m { $x: 1 !global } @include meta.apply(same(meta.get-mixin(m)));", "1");
    gives("@function f($a, $b) { @return $b $a } $x: f(same-rest(1, $b: 2)...);", "2 1");
    gives("@function f($a, $b) { @return $b $a } $x: f(same-rest(1, 2)...);", "2 1");
    gives("$x: made();", "hsl(1deg none 2% / 0.5)");
    gives("$x: meta.inspect(kept(meta.get-function(\"red\")));", "get-function(\"red\")");
    gives("@function f() { @return 1 } $x: meta.inspect(same(meta.get-function(f)));", "get-function(\"f\")");
    gives("@mixin m {} $x: meta.inspect(same(meta.get-mixin(m)));", "get-mixin(\"m\")");
    gives("$x: meta.inspect(read($b: 2, $c: d));", "(b: 2, c: d)");
    // Arguments that another function got.
    gives("@function f($a...) { @return looks([$a]) } $x: f($b: 1);", "1");
    gives("$x: meta.inspect(read(1));", "()");
    gives("$x: same(12px/1.5 Arial);", "12px/1.5 Arial");
    gives("$x: same([1/2/3]);", "[1/2/3]");
    gives("$x: same(12px/1.5);", "8px");
    gives("$x: first(12px/1.5 Arial);", "8px");
    let fails =
        |call: &str, message: &str| assert_eq!(run(&format!("a {{ b: {call} }}")), Err(format!("Error: {message}")));
    fails("same($values: 1)", "Missing argument $value.");
    fails("read-not($b: 1)", "No parameter named $b.");
    fails("wrong(null)", "no value");
    let outer = "@function f($a...) { @return same([$a]) } a { b: f($b: 1) }";
    assert_eq!(run(outer), Err("Error: No parameter named $b.".to_owned()));
    // The second run gets the answers of the first one.
    let twice = "a { b: meta.call(same(meta.get-function(\"red\")), red) } @media print { b { @extend a; } }";
    assert_eq!(run(twice), Err("Error: You may not @extend selectors across media queries.".to_owned()));
    fails("kept(1)", "A function or mixin that the host kept does not belong to current compilation.");
    fails("wrong(true)", "min() must have at least one argument.");
    fails("wrong(false)", "\"round\" is not a recognized calculation type.");
    fails("wrong(1)", "A list with more than one element must have an explicit separator.");
}

#[test]
fn checks_signatures_of_the_host() {
    let nothing = |_: &[Value]| Ok(Value::Null);
    for (signature, wrong) in [
        ("f($a: 1px, $b...)", None),
        ("f", Some("expected \"(\".")),
        ("f() ", Some("expected no more input.")),
        ("f(){}", Some("expected no more input.")),
        ("$f()", Some("Expected identifier.")),
        ("f(a)", Some("expected \")\".")),
    ] {
        let mut tree = FileTree::default();
        tree.insert("/a.scss".to_owned(), Vec::new());
        let options = Options { functions: &[(signature, &nothing)], ..Options::default() };
        let error = compile(&tree, "/a.scss", &options).err().map(|e| e.error.message);
        assert_eq!(error, wrong.map(|wrong| format!("Invalid signature \"{signature}\": {wrong}")));
    }
}

/// What Dart Sass asks an importer for a URL in a file that the importer
/// loaded: first the URL seen from that file, then the one that is there.
#[test]
fn asks_importers_for_urls_like_dart_sass() {
    struct Host<'t> {
        base: &'t str,
        source: String,
        asked: RefCell<Vec<(String, Option<String>)>>,
    }
    impl Importer for Host<'_> {
        fn canonicalize(&self, url: &str, context: &Context) -> Result<Option<String>, String> {
            self.asked.borrow_mut().push((url.to_owned(), context.containing_url().map(str::to_owned)));
            Ok((url == self.base || url.starts_with("secret:")).then(|| url.to_owned()))
        }
        fn load(&self, _: &str) -> Result<Option<Loaded>, String> {
            Ok(Some(Loaded { text: self.source.clone(), syntax: Syntax::Scss, source_map_url: None }))
        }
        fn is_non_canonical(&self, scheme: &str) -> bool {
            scheme == "secret"
        }
    }
    let ask = |base: &str, url: &str| {
        let host = Host { base, source: format!("@use \"{url}\" as x;"), asked: RefCell::default() };
        let mut tree = FileTree::default();
        tree.insert("/a.scss".to_owned(), format!("@use \"{base}\" as x;").into_bytes());
        let options = Options { importers: &[&host], ..Options::default() };
        let error = compile(&tree, "/a.scss", &options).map(|_| ()).unwrap_err();
        (host.asked.take().split_off(1), shown(&error.error).lines().next().unwrap().to_owned())
    };
    let deep = "https://x.org/a/b/c?q#f";
    let relative = [
        ("host:colors", "./x", "host:x", "x"),
        ("host:colors", "../../x", "host:x", "../../x"),
        ("host:colors", "/x", "host:/x", "/x"),
        ("host:colors", "a/..", "host:", "./"),
        ("host:a/b/c", "../x", "host:a/x", "../x"),
        ("host:a/b/c", "x/.", "host:a/b/x/", "x/"),
        (deep, "x", "https://x.org/a/b/x", "x"),
        (deep, "../../../x", "https://x.org/x", "../../../x"),
        (deep, "/x", "https://x.org/x", "/x"),
        (deep, "//y.org/x", "https://y.org/x", "//y.org/x"),
        (deep, "x?q", "https://x.org/a/b/x?q", "x?q"),
        (deep, "", "https://x.org/a/b/c?q", ""),
        ("file:///d/e/f.scss", "../%7ex y", "file:///d/~x%20y", "../~x%20y"),
    ];
    let missing = "Error: Can't find stylesheet to import.";
    for (base, url, first, second) in relative {
        let asked = vec![(first.to_owned(), None), (second.to_owned(), Some(base.to_owned()))];
        assert_eq!(ask(base, url), (asked, missing.to_owned()), "{url} in {base}");
    }
    let absolute = [
        ("pkg:@a/B", "pkg:@a/B"),
        ("HTTP://X.org:81/a/..", "http://x.org:81/"),
        ("file:a", "file:///a"),
        ("data:,a b", "data:,a b"),
    ];
    for (url, first) in absolute {
        assert_eq!(ask("host:a", url), (vec![(first.to_owned(), None)], missing.to_owned()), "{url}");
    }
    let (asked, error) = ask("host:a", "secret:x");
    assert_eq!(asked, [("secret:x".to_owned(), Some("host:a".to_owned()))]);
    assert_eq!(
        error,
        "Error: An importer canonicalized secret:x to secret:x, which uses a scheme declared as non-canonical."
    );
    assert_eq!(ask("host:a", "./a").1, "Error: Module loop: this module is already being loaded.");
}

#[test]
fn prints_compressed_css() {
    let run = |source: &str| {
        let mut tree = FileTree::default();
        tree.insert("/a.scss".to_owned(), source.as_bytes().to_vec());
        let options = Options { compressed: true, source_map: true, ..Options::default() };
        let output = compile(&tree, "/a.scss", &options).map_err(|e| shown(&e.error)).unwrap();
        (output.css, output.map.unwrap().mappings)
    };
    let source = "/* gone */\n/*! kept */\n$list: 0.50px, 1.0px;\n.a > .b,\n.c { margin: $list; color: #ff0000; background: rgba(0, 0, 0, 0.5); }\n\
                  @media screen and (min-width: 1px), print { .d { color: hsl(120, 50%, 50%); } }";
    let css = "/*! kept */.a>.b,.c{margin:.5px,1px;color:red;background:rgba(0,0,0,.5)}\
               @media screen and (min-width: 1px),print{.d{color:rgb(25%,75%,25%)}}\n";
    assert_eq!(run(source).0, css);
    // Text that the stylesheet goes on with is as usual.
    let source = "$list: 0.5, #ff0000; a { b: \"#{$list}\"; c: foo($list); d: 0.0000000001 -0.5 }";
    assert_eq!(run(source).0, "a{b:\"0.5, #ff0000\";c:foo(0.5, #ff0000);d:0.0000000001 -0.5}\n");
    // A byte order mark takes the place of `@charset`, and one column.
    assert_eq!(run("a { b: \"é\" }"), ("\u{feff}a{b:\"é\"}\n".to_owned(), "CAAA".to_owned()));
}

/// Makes an edit and takes it back twice, and compares each time with a whole
/// compile. Returns why these started from nothing.
fn edits(files: &[(&str, &str)], file: &str, from: &str, to: &str) -> [Option<&'static str>; 2] {
    let before = files.iter().find(|f| f.0 == file).unwrap().1;
    assert!(before.contains(from), "{from}");
    edited(files, &[(file, Some(&before.replacen(from, to, 1)))])
}

/// The same for files with their new text, or None if they are gone then. Once
/// they come from an importer and the output is compressed.
fn edited(files: &[(&str, &str)], new: &[(&str, Option<&str>)]) -> [Option<&'static str>; 2] {
    let path = |path: &str| format!("/{path}");
    let old = |path: &str| files.iter().find(|f| f.0 == path).map(|f| f.1);
    let changes = |after: bool| {
        let text = |&(path, text): &(_, _)| if after { text } else { old(path) };
        new.iter().map(|f| (path(f.0), text(f).map(|text| text.as_bytes().to_vec()))).collect::<Edits>()
    };
    let all: Vec<_> = files.iter().map(|f| (path(f.0), f.1.as_bytes().to_vec())).collect();
    let edits = [changes(true), changes(false), changes(true), changes(false)];
    let host = Host::default();
    let whole = |done: &[(Option<_>, usize)]| [1, 2].map(|now| done[now].0.or(done[now + 2].0));
    let options = Options { source_map: true, ..Options::default() };
    let done = session(&all, &options, &edits, &host);
    let importer = Disk { files: &all[1..], edits: &edits, host: &host };
    let options = Options { compressed: true, importers: &[&importer], ..options };
    let (entry, others): (Vec<_>, Vec<_>) =
        edits.iter().map(|e| e.iter().cloned().partition(|f| f.0 == all[0].0)).unzip();
    drop::<Vec<Edits>>(others);
    assert_eq!(whole(&session(&all[..1], &options, &entry, &host)), whole(&done), "{new:?}");
    whole(&done)
}

/// What the parts of a host share: which compile this is, and what they were
/// asked in it.
#[derive(Default)]
struct Host {
    now: Cell<usize>,
    asked: RefCell<Vec<String>>,
}

impl Host {
    fn start(&self, now: usize) {
        self.now.set(now);
        self.asked.borrow_mut().clear();
    }

    fn note(&self, question: String) {
        self.asked.borrow_mut().push(question);
    }
}

/// An importer for files that have a new text in some compiles.
struct Disk<'t> {
    files: &'t [(String, Vec<u8>)],
    edits: &'t [Edits],
    host: &'t Host,
}

impl Disk<'_> {
    fn text(&self, path: &str) -> Option<&[u8]> {
        let mut edits = self.edits[..self.host.now.get()].iter().rev().flatten();
        match edits.find(|edit| edit.0 == path) {
            Some((_, text)) => text.as_deref(),
            None => self.files.iter().find(|f| f.0 == path).map(|f| &f.1[..]),
        }
    }
}

impl Importer for Disk<'_> {
    fn canonicalize(&self, url: &str, context: &Context) -> Result<Option<String>, String> {
        self.host.note(format!("{url} {} {:?}", context.from_import, context.containing_url()));
        let path = format!("/{}", url.strip_prefix("file:///").unwrap_or(url));
        let (dir, name) = path.rsplit_once('/').unwrap();
        let ends = [".import.scss", "", ".scss", ".sass", ".css", "/_index.scss"];
        for end in &ends[usize::from(!context.from_import)..] {
            let paths = ["_", ""].map(|start| format!("{dir}/{start}{name}{end}"));
            match paths.each_ref().map(|path| self.text(path).is_some()) {
                [true, true] => return Err(format!("It is not clear what {name} is.")),
                [false, false] => {}
                [first, _] => return Ok(Some(format!("file://{}", paths[usize::from(!first)]))),
            }
        }
        Ok(None)
    }

    fn load(&self, url: &str) -> Result<Option<Loaded>, String> {
        self.host.note(format!("load {url}"));
        let syntax = if url.ends_with(".sass") { Syntax::Sass } else { Syntax::Scss };
        let text = self.text(&url["file://".len()..]).map(|text| String::from_utf8(text.to_vec()).unwrap());
        Ok(text.map(|text| Loaded { text, syntax, source_map_url: Some(url.to_owned()) }))
    }
}

/// Compiles the first of the files again after each of the edits, and compares
/// that with a whole compile, also what the host was asked. Returns why these
/// started from nothing, and how many statements ran.
fn session(
    files: &[(String, Vec<u8>)],
    options: &Options,
    edits: &[Edits],
    host: &Host,
) -> Vec<(Option<&'static str>, usize)> {
    let style = Style { ascii: true, directory: "/".to_owned(), ..Style::default() };
    let options = &Options { messages: Messages::Some, style, ..*options };
    let show = |result: Result<new_engine::Output, new_engine::Failure>| match result {
        Ok(o) => (o.css, o.messages, o.map.map(|m| (m.sources, m.mappings)), o.loaded, host.asked.take()),
        Err(e) => (shown(&e.error), e.messages, None, Arc::default(), host.asked.take()),
    };
    let entry = &files[0].0;
    let mut tree = FileTree::default();
    files.iter().for_each(|(path, text)| tree.insert(path.clone(), text.clone()));
    let mut whole = tree.clone();
    let mut expected = Vec::new();
    // Miri only looks at the session. That the results are right does not take it.
    for now in (0..=edits.len()).filter(|_| !cfg!(miri)) {
        for (path, text) in now.checked_sub(1).map_or(&Vec::new(), |last| &edits[last]) {
            whole.remove(path);
            text.iter().for_each(|text| whole.insert(path.clone(), text.clone()));
        }
        host.start(now);
        expected.push(show(compile(&whole, entry, options)));
    }
    let mut done = Vec::new();
    host.start(0);
    new_engine::watch(&tree, entry, options, &mut |result, work| {
        let (now, result) = (done.len(), show(result));
        let edit =
            || edits[now.max(1) - 1].iter().map(|(path, text)| (path, text.as_deref().map(String::from_utf8_lossy)));
        if !cfg!(miri) {
            assert_eq!(result.0, expected[now].0, "{:?} {now}", edit().collect::<Vec<_>>());
            assert_eq!(result, expected[now], "{:?} {now}", edit().collect::<Vec<_>>());
        }
        done.push((work.whole, work.ran));
        host.start(now + 1);
        edits.get(now).cloned()
    });
    done
}

/// The files of several tests.
const MODULES: &[(&str, &str)] = &[
    (
        "a.scss",
        "@use 'b' with ($size: 3px);\n@use 'c';\n@use 'b' as other;\n.x {\n  width: b.$size;\n  @extend %p;\n}\n\
         .y { @include c.m; }\n.last { a: b.double(2px); }\n",
    ),
    (
        "_b.scss",
        "$size: 1px !default;\n$twice: $size * 2;\n@function double($x) {\n  @return $x * 2 + $twice;\n}\n%p {\n  \
         color: red;\n}\n.b {\n  height: $twice; /* same line */\n}\n",
    ),
    (
        "_c.scss",
        "@use 'b';\n@use 'sass:map';\n$all: (a: 1, b: b.$size);\n@mixin m($k: b) {\n  z: map.get($all, $k);\n}\n\
         @each $k, $v in $all {\n  .c-#{$k} {\n    v: $v;\n    w: b.double($v);\n  }\n}\n",
    ),
];

const OLD: &[(&str, &str)] = &[
    (
        "a.scss",
        "$a: 1px;\n@import 'b';\n.x { a: $a; b: $b; }\n$a: 9px;\n.y { a: $a; c: twice($a); }\n@import 'c';\n.z { \
         @extend .b; }\n",
    ),
    (
        "_b.scss",
        "$b: $a + 1 !default;\n@function twice($x) {\n  @warn 'twice';\n  @return $x*2/1;\n}\n.b { a: twice($b); }\n\
         @media (width > $a) {\n  .m { a: b }\n  .n { @extend .m; }\n}\n",
    ),
    (
        "_c.scss",
        "@if $a == 9px {\n  .nine { d: $b; }\n}\n@mixin m { e: 1 }\n.c { @include m; }\n@mixin m { e: 2 }\n.d { @include m }",
    ),
];

const BLOCKS: &[(&str, &str)] = &[
    (
        "a.scss",
        "@use 'sass:meta';\n@use 'm';\n@use 'n' as *;\n.a { @import 'i'; }\n.b { @include meta.load-css('l'); }\n\
         .c { @include m.pass { d: m.$x; } }\n.d { e: abs(-1); f: m.f(); }\n@media print { .e { @include m.pass { @extend .n; } } }\n",
    ),
    ("_i.scss", "$i: 1;\n.i { j: $i; }\n@import 'k';\n"),
    ("_k.scss", "/* k */\n.k { l: $i }"),
    ("_l.scss", "@use 'm';\n@import 'o.css';\n.l { m: m.$x }\n"),
    ("_m.scss", "$x: 1;\n@mixin pass { $x: 5 !global; g: $x; @content; }\n@function f() { @return $x; }\n"),
    ("_n.scss", "@function abs($x) { @return 'mine' $x; }\n@media print { .n { o: p } }\n"),
];

#[test]
fn compiles_modules_again() {
    for (file, from, to) in [
        ("a.scss", "width: b.$size", "width: b.$size + 1"),
        ("a.scss", "@extend %p;", ""),
        ("a.scss", ".x {", "/* new */\n.x,\n.z {"),
        ("a.scss", ".y { @include c.m; }\n", ""),
        ("a.scss", ".y { @include c.m; }", ".y { @include c.m(a); } @debug 1;"),
        ("_b.scss", "$size * 2", "$size * 5"),
        ("_b.scss", "$x * 2", "$x * 7"),
        ("_b.scss", "color: red", "color: blue"),
        ("_b.scss", "%p {", ".q %p {"),
        ("_b.scss", "/* same line */", "\n  /* next line */"),
        ("_c.scss", "a: 1", "a: 4px"),
        ("_c.scss", "z: map", "zz: map"),
        ("_c.scss", ".c-#{$k}", ".d-#{$k}"),
    ] {
        assert_eq!(edits(MODULES, file, from, to), [None; 2], "{from} {to}");
    }
}

#[test]
fn compiles_other_names_and_loads_again() {
    for (file, from, to) in [
        // Names that are new, gone or something else.
        ("_b.scss", "$twice: $size * 2;", "$twice: $size * 2; $new: 1;"),
        ("_b.scss", "@function double($x) {", "@mixin m { a: b }\n@function double($x) {"),
        ("_c.scss", "@mixin m($k: b) {", "@mixin n { c: d }\n@mixin m($k: b) {"),
        // Other things to load.
        ("_c.scss", "@use 'b';", "@use 'b' as *;\n@use 'b';"),
        ("_c.scss", "@use 'b';", "@use 'b';\n@use 'sass:math';"),
        ("a.scss", "@use 'b' as other;\n", ""),
        ("a.scss", "$size: 3px", "$size: 4px"),
        ("a.scss", " with ($size: 3px)", ""),
        // A module that prints nothing, and one that does after all.
        ("_c.scss", "@each $k, $v in $all {\n  .c-#{$k} {\n    v: $v;\n    w: b.double($v);\n  }\n}\n", ""),
    ] {
        assert_eq!(edits(MODULES, file, from, to), [None; 2], "{from} {to}");
    }
}

#[test]
fn compiles_imports_again() {
    for (file, from, to) in [
        ("a.scss", "$a: 1px", "$a: 2px"),
        ("a.scss", "$a: 9px", "$a: 8px"),
        ("a.scss", "$a: 9px;\n", ""),
        ("a.scss", ".x {", "$b: 7;\n.x {"),
        ("a.scss", "@extend .b", "@extend .c"),
        ("_b.scss", "$x*2", "$x*3"),
        ("_b.scss", ".b { a", ".b .bb { a"),
        ("_b.scss", "@warn 'twice';", ""),
        ("_c.scss", "e: 1", "e: 3"),
        ("_c.scss", ".d { @include m }", ".d { @include m; }\n"),
        ("_c.scss", "@mixin m { e: 2 }\n", ""),
        ("a.scss", "@import 'c';\n", ""),
        ("a.scss", "@import 'c';\n", "@import 'c';\n@import 'c';\n"),
        ("_b.scss", "$b: $a", "@import 'x.css';\n$b: $a"),
        ("_b.scss", ".b {", "/* c */ .b {"),
    ] {
        assert_eq!(edits(OLD, file, from, to), [None; 2], "{from} {to}");
    }
    // These start from nothing, and still give the same.
    edits(OLD, "_b.scss", "twice($x)", "abs($x)");
}

/// The importer is a new one in each compile, and says nothing of what it
/// changed.
#[test]
fn compiles_what_importers_load_again() {
    struct Changing<'t>(&'t Host);
    impl Importer for Changing<'_> {
        fn canonicalize(&self, url: &str, context: &Context) -> Result<Option<String>, String> {
            self.0.note(format!("{url} {:?}", context.containing_url()));
            match (self.0.now.get(), url) {
                (3, "lib") => Err("not now".to_owned()),
                (4, "lib") => Ok(Some("host:/other/lib".to_owned())),
                (_, "lib" | "in") => Ok(Some(format!("host:/{url}"))),
                (_, "host:/in" | "host:/other/in") => Ok(Some(url.to_owned())),
                _ => Ok(None),
            }
        }
        fn load(&self, url: &str) -> Result<Option<Loaded>, String> {
            self.0.note(format!("load {url}"));
            let now = self.0.now.get();
            let (text, syntax) = match (now, url) {
                (6, "host:/lib") => return Ok(None),
                (1, "host:/lib") => ("$a: 2;\nb { @import 'in'; }", Syntax::Scss),
                (5, "host:/lib") => ("$a: 1\nb\n  c: $a", Syntax::Sass),
                (_, "host:/lib" | "host:/other/lib") => ("$a: 1;\nb { @import 'in'; }", Syntax::Scss),
                (7, "host:/in") => ("d { e: 1 }", Syntax::Css),
                (2, "host:/in") => ("d { e: $a + 1 }\n@warn 'in';", Syntax::Scss),
                _ => ("d { e: $a }", Syntax::Scss),
            };
            let source_map_url = (now != 8).then(|| format!("{url}.scss"));
            Ok(Some(Loaded { text: text.to_owned(), syntax, source_map_url }))
        }
    }
    let host = Host::default();
    let options = Options { importers: &[&Changing(&host)], source_map: true, ..Options::default() };
    for load in ["@use 'lib';\na { b: lib.$a }", "@import 'lib';\na { b: $a }"] {
        let files = [("/a.scss".to_owned(), load.as_bytes().to_vec())];
        let done = session(&files, &options, &vec![Edits::new(); 10], &host);
        let errors: Vec<_> = (0..done.len()).filter(|&now| done[now].0 == Some("an error")).collect();
        assert_eq!((errors, done.iter().filter(|done| done.0.is_some()).count()), (vec![3, 6], 3), "{load} {done:?}");
    }
}

/// Files that use modules, or forward them, and one that imports them in blocks
/// and between other statements.
const IMPORTS: &[(&str, &str)] = &[
    (
        "a.scss",
        "$size: 3px;\n$own: 1;\n@function f() { @return own; }\n@import 'lib';\n.x { a: $size; b: $own; c: f(); @include m; }\n\
         $size: 5px;\n.y { a: $size; b: twice($twice); }\n@import 'other';\n.z { a: $size; b: $twice; @extend .lib; }\n\
         .w { .n { o: p; }\n  @import 'inner';\n  q: $size; }\n.v { @extend .n; }\n",
    ),
    ("_lib.scss", "@forward 'b';\n@forward 'c' hide $hidden;\n@use 'b';\n.lib { d: b.$size; }\n"),
    (
        "_b.scss",
        "$size: 1px !default;\n$twice: $size * 2;\n@function twice($x) { @return $x * 2; }\n@mixin m { e: $size; }\n\
         .b { f: $twice; }\n",
    ),
    ("_c.scss", "$own: 2 !default;\n$hidden: 3;\n@function f() { @return c; }\n.c { g: $own; }\n"),
    ("_other.scss", "@use 'c';\n@forward 'd';\n.other { h: c.$own; }\n"),
    ("_d.scss", "$twice: d;\n@function round($x) { @return d; }\n.d { i: $twice; }\n"),
    ("_inner.scss", "@use 'c';\n@use 'e';\n.inner { j: c.$own; k: e.$e; }\n"),
    ("_e.scss", "$e: 1;\n.e { l: m; }\n"),
];

#[test]
fn compiles_imports_of_modules_again() {
    for (file, from, to) in [
        ("a.scss", "$size: 3px", "$size: 4px"),
        ("a.scss", "$size: 3px;\n", ""),
        ("a.scss", "$own: 1;\n", ""),
        ("a.scss", "$size: 5px", "$size: 6px"),
        ("a.scss", "$size: 5px", "$else: 6px"),
        ("a.scss", ".x {", "$size: 7px;\n.x {"),
        ("a.scss", "b: $own", "b: $own + 1"),
        ("a.scss", "@import 'lib';\n", "@import 'lib';\n@import 'other';\n"),
        ("a.scss", "@function f() { @return own; }\n", ""),
        ("a.scss", "q: $size", "q: round($size)"),
        ("_lib.scss", ".lib {", ".new { r: s }\n.lib {"),
        ("_lib.scss", " hide $hidden", ""),
        ("_lib.scss", " hide $hidden", " hide $own"),
        ("_lib.scss", " hide $hidden", " hide f"),
        ("_lib.scss", "@forward 'c' hide $hidden;\n", ""),
    ] {
        let expected = [to.ends_with("@import 'other';\n").then_some("an error"), None];
        assert_eq!(edits(IMPORTS, file, from, to), expected, "{from} {to}");
    }
}

#[test]
fn compiles_modules_that_are_imported_again() {
    for (file, from, to) in [
        ("_b.scss", "$size * 2", "$size * 3"),
        ("_b.scss", "$size: 1px !default", "$size: 1px"),
        ("_b.scss", "$x * 2", "$x * 4"),
        ("_b.scss", "e: $size", "e: $twice"),
        ("_b.scss", ".b {", ".b, .bb {"),
        ("_b.scss", ".b {", "$own: 8;\n.b {"),
        ("_c.scss", "$own: 2", "$own: 4"),
        ("_c.scss", "$hidden: 3", "$hidden: 3; $new: 4"),
        ("_other.scss", "@forward 'd';\n", ""),
        ("_other.scss", "@forward 'd';\n", "@forward 'd' as d-*;\n"),
        ("_d.scss", "$twice: d", "$size: d"),
        ("_d.scss", "@function round($x) { @return d; }\n", ""),
        ("_inner.scss", ".inner {", ".inner, .in {"),
        ("_inner.scss", "e.$e", "e.$e + 1"),
        ("_inner.scss", "@use 'e';", "@use 'd' as e;"),
        ("_e.scss", "$e: 1", "$e: 2"),
        ("_e.scss", "l: m", "l: n"),
    ] {
        let wrong = ["e: $twice", "$own: 8;\n.b {", "$size: d", "@use 'd' as e;"];
        let expected = [wrong.contains(&to).then_some("an error"), None];
        assert_eq!(edits(IMPORTS, file, from, to), expected, "{from} {to}");
    }
}

/// A name can come from an `@import`, a `@use` or a `@forward`, before or after
/// the statement that uses it.
#[test]
fn finds_imported_names_again() {
    let files = [
        (
            "a.scss",
            "@use 'star' as *;\n@use 'both';\n@use 'two';\n.p { a: $x; b: variable-exists(y); c: both.$x both.$z; }\n\
             @import 'f';\n.q { a: $x; b: variable-exists(y); }\n",
        ),
        ("_star.scss", "@forward 'one';\n"),
        ("_both.scss", "@forward 'one';\n@forward 'three';\n@import 'f';\n.both { a: $x $y; }\n"),
        ("_f.scss", "@forward 'two';\n"),
        ("_one.scss", "$x: 1;\n"),
        ("_two.scss", "$x: 2;\n$y: 2;\n"),
        ("_three.scss", "$z: 3;\n"),
    ];
    for (file, from, to) in [
        ("a.scss", ".p {", ".p, .pp {"),
        ("a.scss", "@import 'f';", "@import 'f', 'three';"),
        ("a.scss", "@import 'f';", "@import 'star';\n$y: 1;"),
        ("_star.scss", "'one'", "'two'"),
        ("_f.scss", "'two'", "'one'"),
        ("_f.scss", "'two'", "'two' hide $x"),
        ("_both.scss", "@import 'f';\n", ""),
        ("_both.scss", "@import 'f'", "$x: 5;\n@import 'f';\n$x: 6"),
        ("_both.scss", "@import 'f';", "@forward 'two';"),
        ("_both.scss", "@forward 'one';\n", ""),
        ("_both.scss", ".both {", ".both, .b {"),
        ("_one.scss", "$x", "$y"),
        ("_two.scss", "$x: 2", "$x: 1"),
        ("_two.scss", "$x: 2;\n", ""),
        ("_three.scss", "$z: 3", "$z: 3;\n$x: 3"),
    ] {
        // These leave a name without a variable, or give it two.
        let wrong = match file {
            "_f.scss" | "_one.scss" => true,
            "_both.scss" => from.starts_with("@import") && !to.starts_with('$'),
            _ => to.is_empty() || to.ends_with("$x: 3"),
        };
        assert_eq!(edits(&files, file, from, to), [wrong.then_some("an error"), None], "{file} {from} {to}");
    }
}

/// What such a file and its modules print moves to the file that imports it.
#[test]
fn compiles_imports_in_imports_again() {
    let files = [
        ("a.scss", "/* a */\n@import 'x';\n.a { @extend .n; }\n@import 'x';\n"),
        ("_x.scss", "@use 'm';\n@import 'y';\n/* x */\n.x { @extend .m; b: c; }\n"),
        (
            "_y.scss",
            "/* y */\n@use 'n';\n@import url(y.css);\n.y { @extend .n; d: e; }\n@media print { .y { f: g; } }\n",
        ),
        ("_m.scss", "@import url(m.css);\n/* m */\n.m { h: i; @media print { h: j; } }\n.k .m { j: k; }\n"),
        ("_n.scss", "@use 'm';\n/* n */\n.n { @extend .m; l: m; }\n@media print { .n { n: o; } }\n"),
    ];
    for (file, from, to) in [
        ("a.scss", "@extend .n", "@extend .y"),
        ("a.scss", "/* a */", ".aa { @extend .m; }"),
        ("a.scss", "@import 'x';\n", ""),
        ("_x.scss", "@import 'y';\n", ""),
        ("_x.scss", "/* x */", "@import url(x.css);"),
        ("_x.scss", "@extend .m;", ""),
        ("_y.scss", "/* y */\n", ""),
        ("_y.scss", "@extend .n", "@extend .m"),
        ("_y.scss", "f: g", "f: h"),
        ("_m.scss", ".k .m", ".k .m .l"),
        ("_m.scss", "/* m */", ""),
        ("_n.scss", "@extend .m;", ""),
        ("_n.scss", "/* n */", "/* n */\n.o { p: q; }"),
        ("_n.scss", "n: o", "n: p"),
    ] {
        // Without that import nothing has the `.n` that a.scss extends.
        let wrong = (from == "@import 'y';\n").then_some("an error");
        assert_eq!(edits(&files, file, from, to), [wrong, None], "{file} {from} {to}");
    }
}

/// What a block loads prints between its own rules, and an `@extend` finds all
/// of them.
#[test]
fn extends_what_stands_before_a_load_in_a_block() {
    let files = [
        (
            "a.scss",
            "@use 'sass:meta';\n.a { .n { b: c; }\n  @include meta.load-css('l'); }\n.d { @extend .n; }\n.n { p: q; }",
        ),
        ("_l.scss", "@import 'm';\n.l { e: f; }"),
        ("_m.scss", "@use 'o';\n.m { g: h; }"),
        ("_o.scss", ".o { i: j; }"),
    ];
    for (file, from, to) in [("a.scss", ".d {", ".k, .d {"), ("_o.scss", "i: j", "i: k"), ("_m.scss", "g: h", "g: i")] {
        assert_eq!(edits(&files, file, from, to), [None; 2], "{from}");
    }
}

/// What an `@import` brings along belongs to the module that imports it. An
/// `@extend` in that has to find it when another module printed the same before.
#[test]
fn extends_what_another_module_imports_now() {
    let files = [
        ("a.scss", "@import 'n';\n"),
        ("_m.scss", ".m { a: b; }\n"),
        ("_n.scss", "@use 'o';\n"),
        ("_o.scss", ".o { c: d; }\n"),
    ];
    let extends = "@import 'n';\n.m { @extend .o !optional; }\n";
    assert_eq!(edited(&files, &[("a.scss", Some("@use 'm';\n")), ("_m.scss", Some(extends))]), [None; 2]);
}

/// A file that a block loads leaves no records. Those of an earlier compile, when
/// it was loaded at the top level, may not be out of step with its statements.
#[test]
fn compiles_files_again_that_move_into_blocks() {
    let files = [("a.scss", "@use 'y';\n"), ("_n.scss", ""), ("_y.scss", "")];
    let all = files.map(|(path, text)| (format!("/{path}"), text.as_bytes().to_vec()));
    let edit = |path: &str, text: &str| (format!("/{path}"), Some(text.as_bytes().to_vec()));
    let edits = [
        vec![
            edit("a.scss", "@use 'sass:meta';\n@include meta.load-css('y');\n"),
            edit("_y.scss", "@use 'n';\n.x { a: b; }\n.y { c: d; }\n"),
        ],
        vec![edit("_y.scss", "@use 'n';\n.x { a: b; }\n")],
        vec![edit("a.scss", "@use 'y';\n")],
    ];
    let done = session(&all, &Options::default(), &edits, &Host::default());
    assert!(done[1..].iter().all(|done| done.0.is_none()), "{done:?}");
}

/// Where a rule goes depends on whether an `@extend` before it shows one that was
/// hidden, also if there was no `@extend` yet when the statement ran.
#[test]
fn notices_the_first_extend_before_a_hidden_rule() {
    let hidden = ".a { b: c; }\n\n%h { @media print { a: b; @media (width > 1px) { c: d; } .q & { e: f; } } }\n";
    assert_eq!(edits(&[("a.scss", hidden)], "a.scss", "\n\n", "\n.k { @extend %h; }\n\n"), [None; 2]);
}

/// What a statement did before it failed is gone together with the statement.
#[test]
fn forgets_what_failed() {
    let files = [("a.scss", ".a { b: c; }\n\n.d { e: f; }\n")];
    for wrong in [".x { @extend .a; y: $none; }", ".x { @extend [y]z; }"] {
        assert_eq!(edits(&files, "a.scss", "\n\n", &format!("\n{wrong}\n\n")), [Some("an error"), None], "{wrong}");
        assert_eq!(edits(&files, "a.scss", ".d { e: f; }", wrong), [Some("an error"), None], "{wrong}");
    }
}

/// A selector has to be parsed again to warn again.
#[test]
fn warns_again_about_selectors_without_white_space() {
    assert_eq!(edits(&[("a.scss", "$a: 1;\n\n[b]c { d: $a; }\n")], "a.scss", "1", "2"), [None; 2]);
}

/// A statement that calls a function of the host does so in each compile. What
/// uses its value runs only if that is another one.
/// A warning comes, is said again when something else changes, and goes.
#[test]
fn follows_the_options_for_warnings_again() {
    const FILES: [(&str, &str); 5] = [
        (
            "/a.scss",
            "@use 'near';\n@use 'dep';\n@use 'last';\n.x { a: dep.half(4) near.half(4) dep.half(4); }\n.y { b: 1; }\n",
        ),
        ("/_near.scss", "@function half($x) { @return $x*1; }\n"),
        ("/path/_dep.scss", "@function half($x) { @return $x*1; }\n.d { e: 1; }\n@import 'both';\n"),
        ("/path/_both.scss", ".b { @warn 'w'; c: 1; }\n"),
        ("/_last.scss", ".l { m: 1; }\n"),
    ];
    let with = |file: usize, from: &str, to: &str| {
        let (path, text) = FILES[file];
        assert!(text.contains(from));
        vec![(path.to_owned(), Some(text.replace(from, to).into_bytes()))]
    };
    let edits: Vec<Edits> = [
        (0, "b: 1", "b: 1/2 + 1"),
        (0, "b: 1", "b: 1/2 + 1; c: red(red)"),
        (1, "*1", "/2"),
        (2, "*1", "/2"),
        (2, "e: 1", "e: 1/2 + 1"),
        (3, "c: 1", "c: 1/2 + 1"),
        (3, "c: 1", "c: red(red)"),
    ]
    .iter()
    .flat_map(|&(file, from, to)| [with(file, from, to), with(4, "1", "3"), with(4, "1", "1"), with(file, "", "")])
    .collect();
    let files = FILES.map(|(path, text)| (path.to_owned(), text.as_bytes().to_vec()));
    let load_paths = ["/path".to_owned()];
    // The compiles that start from nothing: three for each edit that fails.
    for (quiet_deps, silence, fatal, whole) in [
        (false, &[][..], &[][..], 0),
        (true, &[], &[], 0),
        (false, &["slash-div"], &[], 0),
        (true, &["import"], &["global-builtin"], 3),
        (true, &[], &["slash-div"], 9),
        (false, &["global-builtin"], &["slash-div"], 18),
    ] {
        let options = Options { load_paths: &load_paths, quiet_deps, silence, fatal, ..Options::default() };
        let done = session(&files, &options, &edits, &Host::default());
        assert_eq!(
            done[1..].iter().filter(|work| work.0.is_some()).count(),
            whole,
            "{quiet_deps} {silence:?} {fatal:?}"
        );
    }
}

#[test]
fn calls_functions_of_the_host_again() {
    let host = Host::default();
    let number = |value: usize| {
        let (numerators, denominators) = Default::default();
        Ok(Value::Number(Number { value: value as f64, numerators, denominators, slash: None }))
    };
    let same = |args: &[Value]| {
        host.note(format!("same {args:?}"));
        Ok(args[0].clone())
    };
    let now = |_: &[Value]| {
        host.note("now".to_owned());
        number(host.now.get())
    };
    let count = |_: &[Value]| {
        host.note("count".to_owned());
        number(host.asked.borrow().len())
    };
    let fails = |_: &[Value]| {
        host.note("fails".to_owned());
        if host.now.get() == 2 { Err("no".to_owned()) } else { number(1) }
    };
    let options = Options {
        functions: &[("same($a)", &same), ("now()", &now), ("count($a...)", &count), ("fails()", &fails)],
        source_map: true,
        ..Options::default()
    };
    let files = [
        ("/a.scss", "@use 'b';\n@use 'c' with ($a: now());\n.d { e: b.$same }\n.f { g: b.$now }\n@include b.m;\n.h { i: b.f() }\n.j { k: l }"),
        ("/b.scss", "$same: same(1);\n$now: now();\n@function f() { @return count() + fails(); }\n@mixin m { n { o: count($now) } }"),
        ("/c.scss", "$a: 0 !default;\n.p { q: r }\n@if random(1) == 1 { .s { t: $a } }"),
    ]
    .map(|f| (f.0.to_owned(), f.1.as_bytes().to_vec()));
    let mut edits = vec![Edits::new(); 5];
    let other = files[1].1.iter().chain(b"\n@function same($x) { @return 1 }").copied().collect();
    edits[3].push((files[1].0.clone(), Some(other)));
    let done = session(&files, &options, &edits, &host);
    // Only what calls a function or gets something from `now()` runs again.
    assert_eq!(done.iter().map(|done| done.1).collect::<Vec<_>>(), [12, 7, 7, 7, 9, 7]);
    assert_eq!(done.iter().filter(|done| done.0.is_some()).count(), 2);
}

#[test]
fn compiles_files_that_are_no_text_again() {
    let files = [("/a.scss", "@import 'b';"), ("/b.scss", "c { d: e }")].map(|f| (f.0.to_owned(), f.1.into()));
    let edits = [&b"c { d: \xff }"[..], b"c { d: \xfe\xfe }", b"c { d: f }"]
        .map(|text| vec![("/b.scss".to_owned(), Some(text.to_vec()))]);
    let done = session(&files, &Options::default(), &edits, &Host::default());
    assert_eq!(done[1..].iter().map(|done| done.0).collect::<Vec<_>>(), [Some("an error"), Some("an error"), None]);
}

#[test]
fn compiles_again_after_an_error() {
    // An error starts from nothing, but the edit after it does not.
    for (files, file, from, to) in [
        (OLD, "_c.scss", ".c {", ".c "),
        (OLD, "_c.scss", "e: 2", "e: 2; @error 'no';"),
        (OLD, "_c.scss", ".c {", ".c#{'%%'} {"),
        (OLD, "_b.scss", "twice($x)", "other($x) { @return 1 } @function twice()"),
        (MODULES, "_b.scss", "$twice: $size * 2;", ""),
        (MODULES, "_c.scss", "@use 'b';", "@use 'none';"),
        (MODULES, "_c.scss", "@use 'b';", ""),
        (MODULES, "a.scss", "@extend %p", "@extend %q"),
        (MODULES, "a.scss", "$size: 3px", "$none: 3px"),
    ] {
        assert_eq!(edits(files, file, from, to), [Some("an error"), None], "{from} {to}");
    }
}

#[test]
fn compiles_again_when_files_come_and_go() {
    // Files that come and go.
    assert_eq!(edited(MODULES, &[("_b.scss", None)]), [Some("an error"), None]);
    assert_eq!(edited(MODULES, &[("b.scss", Some("a { b: c }"))]), [Some("an error"), None]);
    let more: &[(&str, &str)] = &[
        ("a.scss", "@use 'x/b';\n@import 'c';\nd { e: b.$a }"),
        ("x/_index.scss", ""),
        ("x/b/_index.scss", "$a: 1"),
        ("_c.scss", "f { g: h }"),
    ];
    for new in [("x/_b.scss", "$a: 2;\nb { c: $a }"), ("_c.import.scss", "i { j: k }"), ("unused.scss", "l { m: n }")] {
        assert_eq!(edited(more, &[(new.0, Some(new.1))]), [None; 2], "{new:?}");
    }
}

#[test]
fn compiles_assignments_to_other_modules_again() {
    // Assignments to a variable of another module.
    let star: &[(&str, &str)] = &[
        (
            "a.scss",
            "@use 'b' as *;\n$c: 1;\n$size: 4px;\n@if $c == 1 {\n  $size: 5px;\n}\n.a { b: $size; c: size(); }\n",
        ),
        ("_b.scss", "$size: 1px;\n@function size() { @return $size; }\n.b { c: $size }"),
    ];
    for (file, from, to) in [
        ("a.scss", "$size: 4px;\n", ""),
        ("a.scss", "$size: 4px;", "$size: 6px;"),
        ("a.scss", "$size: 5px", "$size: 7px"),
        ("a.scss", "$c: 1", "$c: 2"),
        ("a.scss", "$size: 4px;", "$size: 4px; $new: 3px;"),
        ("_b.scss", "$size: 1px", "$size: 2px"),
        ("_b.scss", "$size: 1px;", "$size: 1px; $c: 3;"),
    ] {
        assert_eq!(edits(star, file, from, to), [None; 2], "{from} {to}");
    }
}

#[test]
fn compiles_what_blocks_load_again() {
    for (file, from, to) in [
        ("_i.scss", "$i: 1", "$i: 2"),
        ("_i.scss", "@import 'k';\n", ""),
        ("_k.scss", "/* k */\n", ""),
        ("_l.scss", "@import 'o.css';\n", ""),
        ("_l.scss", ".l {", ".l, .ll {"),
        ("_m.scss", "$x: 5 !global;", ""),
        ("_m.scss", "$x: 1;", "$x: 2;"),
        ("_n.scss", "'mine'", "'yours'"),
        ("_n.scss", "@function abs($x) { @return 'mine' $x; }\n", ""),
        ("_n.scss", ".n {", ".n, .nn {"),
        ("a.scss", "@use 'n' as *;\n", "@use 'n' as *;\n@function abs($x) { @return 3; }\n"),
        ("a.scss", ".a { @import 'i'; }\n", ""),
        ("a.scss", "d: m.$x;", "d: m.$x; @at-root .dd { a: b }"),
        ("a.scss", "@use 'sass:meta';", "\u{feff}@use 'sass:meta';"),
    ] {
        assert_eq!(edits(BLOCKS, file, from, to), [None; 2], "{from} {to}");
    }
}

#[test]
fn compiles_other_files_in_blocks_again() {
    for (file, from, to) in [("_m.scss", "$x: 1;", "@use 'a';\n$x: 1;"), ("_k.scss", ".k {", "@import 'i'; .k {")] {
        assert_eq!(edits(BLOCKS, file, from, to), [Some("an error"), None], "{from} {to}");
    }
    for file in ["_i.scss", "_k.scss", "_l.scss", "_n.scss"] {
        for text in ["", "\n", "// a", ".x { y: z }"] {
            let whole = edited(BLOCKS, &[(file, Some(text))]);
            assert_eq!(whole[1], None, "{file} {text}");
        }
    }
    let two =
        [("_m.scss", Some("$x: 7;\n@mixin pass { @content; }\n@function f() { @return 1; }")), ("_k.scss", Some(""))];
    assert_eq!(edited(BLOCKS, &two), [None; 2]);
}

/// Each compile asks once for the import in a block of a file that runs twice.
/// Nothing else keeps that answer, as the importer looks at the file.
#[test]
fn asks_once_for_imports_in_a_file_that_runs_twice() {
    let files = [
        ("/a.scss", "@import 'd/x';\n@import 'd/x';\n"),
        ("/d/_x.scss", "@use 'sass:map';\n@media print { @import 'n'; }\n"),
        ("/_n.scss", ".n { o: p; }\n"),
    ];
    let files = files.map(|(path, text)| (path.to_owned(), text.as_bytes().to_vec()));
    let host = Host::default();
    let edits = [Vec::new()];
    let importer = Disk { files: &files[1..], edits: &edits, host: &host };
    let options = Options { importers: &[&importer], ..Options::default() };
    assert_eq!(session(&files[..1], &options, &edits, &host)[1], (None, 0));
}

#[test]
fn compiles_what_modules_forward_again() {
    // What a module passes on to others, and extends of several modules.
    let chain: &[(&str, &str)] = &[
        (
            "a.scss",
            "@use 'v';\n@use 'f' with ($p-one: v.$x, $two: 9);\n@use 'g';\n.a { @extend .g; b: f.$p-one f.$two f.p-fn(); }\n",
        ),
        ("_v.scss", "$x: 1;"),
        (
            "_f.scss",
            "@forward 'one' as p-*;\n@forward 'two' show $two, $three;\n@forward 'g';\n.f { @extend .g !optional; }\n",
        ),
        (
            "_one.scss",
            "$one: 3 !default;\n@function fn() { @return $one; }\n.one { @extend %p; c: $one; }\n%p { q: r }\n",
        ),
        ("_two.scss", "$two: 4 !default;\n$three: 5;\n$four: 6;\n.two { d: $two $three; }\n"),
        ("_g.scss", ".g { h: i; &:hover { j: k; } }\n.x .g > .y { l: m }\n"),
    ];
    for (file, from, to) in [
        ("_v.scss", "1", "2"),
        ("a.scss", "$two: 9", "$three: 9"),
        ("a.scss", "$two: 9", "$two: v.$x"),
        ("a.scss", ".g; b", ".y; b"),
        ("_f.scss", "@forward 'g';\n", ""),
        ("_f.scss", ", $three", ", $four"),
        (
            "_f.scss",
            "@forward 'one' as p-*;\n@forward 'two'",
            "@forward 'g' as g-*;\n@forward 'one' as p-*;\n@forward 'two'",
        ),
        ("_f.scss", " as p-*", " as q-*"),
        ("_one.scss", "@return $one", "@return $one + 1"),
        ("_one.scss", "%p; c: $one;", "%p; c: $one + 1;"),
        ("_one.scss", "$one: 3 !default;", "$one: 3 !default; $new: 4;"),
        ("_two.scss", "$four: 6;", ""),
        ("_two.scss", "$two: 4 !default;", "$two: 4;"),
        ("_g.scss", "h: i;", "h: j;"),
        ("_g.scss", "&:hover", "&:focus"),
        ("_g.scss", ".x .g", ".g .g"),
        ("_g.scss", ".g { h: i;", "/* c */ .g { h: i;"),
    ] {
        assert_eq!(edits(chain, file, from, to)[1], None, "{from} {to}");
    }
}

#[test]
fn compiles_the_indented_syntax_again() {
    let indented: &[(&str, &str)] = &[
        (
            "a.sass",
            "@use 'b' as *\n\n$x: 1px\n.a\n  b: $x\n\n  .c\n    d: $y\n@if $x == 1px\n  .e\n    f: g\n@else\n  .h\n    i: j\n\n.k\n  @extend .a\n",
        ),
        ("_b.sass", "$y: 2px\n=m\n  n: $y\n.o\n  +m"),
    ];
    for (file, from, to) in [
        ("a.sass", "$x: 1px", "$x: 2px"),
        ("a.sass", "  b: $x\n", "  b: $x + 1\n  bb: 1\n"),
        ("a.sass", ".k\n", ".l\n  m: n\n.k\n"),
        ("a.sass", "@else\n  .h\n    i: j\n", ""),
        ("a.sass", "  @extend .a\n", "  @extend .a\n.p\n  q: r"),
        ("_b.sass", "  +m", "  +m\n  p: q\n"),
        ("_b.sass", "$y: 2px", "$y: 3px"),
    ] {
        assert_eq!(edits(indented, file, from, to), [None; 2], "{from} {to}");
    }
}

/// Modules by URL. The entry changes with each compile.
struct Shelf<'t> {
    entries: &'t [&'t str],
    now: Cell<usize>,
    entry: &'t str,
    asked: RefCell<Vec<String>>,
}

impl Importer for Shelf<'_> {
    fn canonicalize(&self, url: &str, context: &Context) -> Result<Option<String>, String> {
        self.asked.borrow_mut().push(format!("{url} from {:?}", context.containing_url()));
        Ok(Some(if url.contains(':') { url.to_owned() } else { format!("x:{url}") }))
    }

    fn load(&self, url: &str) -> Result<Option<Loaded>, String> {
        self.asked.borrow_mut().push(format!("load {url}"));
        let modules = [("a", "@import 'l';"), ("b", "$n: 1;"), ("c", "c { d: e; }"), ("l", "l { m: n; }")];
        let text =
            match modules.iter().find(|(name, _)| url.ends_with(&format!("/{name}")) || url == format!("x:{name}")) {
                _ if url == self.entry => self.entries[self.now.get()],
                found => found.unwrap().1,
            };
        Ok(Some(Loaded { text: text.to_owned(), syntax: Syntax::Scss, source_map_url: None }))
    }
}

#[test]
fn takes_the_entry_from_an_importer() {
    let start = "@use 'b';\n@use 'sass:meta';\n@import 'c';\n.x { @import 'l'; @include meta.load-css('c'); }\n";
    let [first, second] = ["b.$n", "2"].map(|v| format!("{start}a {{ b: {v}; @debug 'd'; @warn 'w'; }}"));
    let without = "a { b: c; }";
    let entries = [&first[..], &second, &first, without, &second];
    for (entry, base) in [("file:///d/a.scss", "file:///d/"), ("mem:d/a", "mem:d/"), ("", "x:")] {
        let path = if base == "file:///d/" {
            "/d/a.scss"
        } else if base == "x:" {
            "-"
        } else {
            entry
        };
        let host = Shelf { entries: &entries, now: Cell::new(0), entry, asked: RefCell::default() };
        let options = Options { entry: Some(&host), messages: Messages::Some, source_map: true, ..Options::default() };
        let tree = FileTree::default();
        new_engine::watch(&tree, entry, &options, &mut |result, work| {
            let now = host.now.get();
            let (output, asked) = (result.map_err(|e| shown(&e.error)).unwrap(), host.asked.take());
            let whole = compile(&tree, entry, &options).map_err(|e| shown(&e.error)).unwrap();
            assert_eq!((&output.css, &output.messages, &output.loaded), (&whole.css, &whole.messages, &whole.loaded));
            assert_eq!(output.map.map(|m| (m.sources, m.mappings)), whole.map.map(|m| (m.sources, m.mappings)));
            assert_eq!(asked, host.asked.take());
            assert_eq!(work.whole.is_some(), now == 0);
            let modules = if entries[now] == without { &[][..] } else { &["b", "c", "l"] };
            let own = Some(entry.to_owned()).filter(|url| !url.is_empty());
            let loaded: Vec<_> = own.into_iter().chain(modules.iter().map(|m| format!("{base}{m}"))).collect();
            assert_eq!(output.loaded[..], loaded);
            if modules.is_empty() {
                assert_eq!(asked, [format!("load {entry}")]);
            } else {
                // What Dart Sass 1.109.0 asks and says.
                let question = if entry.is_empty() { "b".to_owned() } else { format!("{base}b") };
                // An `@import` in a block is not asked for in the same order.
                let load = format!("{question} from None");
                let at = asked.iter().position(|a| *a == load).unwrap();
                assert_eq!((&asked[0], &asked[at + 1]), (&format!("load {entry}"), &format!("load {base}b")));
                let last: Vec<_> = output.messages[output.messages.len() - 2..].iter().map(shown).collect();
                let column = entries[now].lines().last().unwrap().find("@warn").unwrap() + 1;
                assert_eq!(last[0], format!("{path}:5 DEBUG: d"));
                assert_eq!(last[1], format!("WARNING: w\n    {path} 5:{column}  root stylesheet\n"));
            }
            host.now.set(now + 1);
            (now + 1 < entries.len()).then(Vec::new)
        });
    }
}

/// An importer that looks at the file is asked again for each load. The answers
/// are those of Dart Sass 1.109.0, where one of two importers looks, or none.
#[test]
fn asks_importers_as_often_as_dart_sass() {
    struct Half<'t> {
        number: usize,
        looks: bool,
        files: &'t [(&'t str, &'t str)],
        asked: &'t RefCell<Vec<String>>,
    }
    impl Importer for Half<'_> {
        fn canonicalize(&self, url: &str, context: &Context) -> Result<Option<String>, String> {
            // As if the answer said so.
            let from = context.peek().unwrap_or("null").to_owned();
            let from = if self.looks { format!(" from {from}") } else { String::new() };
            if self.looks {
                context.containing_url();
            }
            self.asked.borrow_mut().push(format!("{} {url}{from}", self.number));
            let name = url.trim_start_matches("x:");
            Ok(self.files.iter().any(|f| f.0 == name).then(|| format!("x:{name}")))
        }
        fn load(&self, url: &str) -> Result<Option<Loaded>, String> {
            self.asked.borrow_mut().push(format!("{} load {url}", self.number));
            let text = self.files.iter().find(|f| url[2..] == *f.0).unwrap().1.to_owned();
            Ok(Some(Loaded { text, syntax: Syntax::Scss, source_map_url: None }))
        }
    }
    let first = [("a", "@forward 'b'; @forward 'c';")];
    let second = [("b", "@use 'c'; b { c: d; }"), ("c", "c { d: e; }")];
    let start = "@use 'sass:meta';\n@use 'a';\n@use 'c';\n@import 'b', 'b';\n\
                 @for $i from 1 through 2 {\n  @include meta.load-css('c');\n}\n";
    let expected = [
        "2 x:a; 0 a; 0 load x:a; 0 x:b; 0 b; 1 b; 1 load x:b; 1 x:c; 1 load x:c; 0 x:c; 0 c; 1 c; 2 x:c; 2 x:b; 0 b; 1 b",
        "2 x:a; 0 a from x:main; 0 load x:a; 0 x:b from null; 0 b from x:a; 1 b; 1 load x:b; 1 x:c; 1 load x:c; 0 x:c from null; 0 c from x:a; 1 c; 2 x:c; 0 c from x:main; 2 x:b; 0 b from x:main; 1 b; 0 b from x:main; 0 c from x:main; 0 c from x:main",
        "2 x:a; 0 a; 0 load x:a; 0 x:b; 0 b; 1 b from x:a; 1 load x:b; 1 x:c from null; 1 load x:c; 0 x:c; 0 c; 1 c from x:a; 2 x:c; 1 c from x:main; 2 x:b; 0 b; 1 b from x:main; 1 b from x:main; 1 c from x:main; 1 c from x:main",
    ];
    let tree = FileTree::default();
    // An error makes the engine compile once more, with the same answers.
    for (text, fails) in [(start.to_owned(), false), (format!("{start}a {{ b: 1px + 1s; }}"), true)] {
        for (looks, expected) in expected.into_iter().enumerate() {
            let (asked, main) = (RefCell::default(), [("main", &text[..])]);
            let half = |number: usize, files| Half { number, looks: looks == number + 1, files, asked: &asked };
            let [first, second, entry] = [half(0, &first[..]), half(1, &second), half(2, &main)];
            let options = Options { entry: Some(&entry), importers: &[&first, &second], ..Options::default() };
            let mut times = 0;
            new_engine::watch(&tree, "x:main", &options, &mut |result, _| {
                assert_eq!(result.is_err(), fails);
                assert_eq!(asked.take().join("; "), format!("2 load x:main; {expected}"));
                times += 1;
                (times < 3).then(Vec::new)
            });
        }
    }
}

#[test]
fn finds_files_next_to_an_entry_with_dots_in_its_path() {
    let function = |_: &[Value]| -> Result<Value, String> { Ok(Value::Null) };
    let mut tree = FileTree::default();
    tree.insert("/x/../d/a.scss".to_owned(), b"@use 'b';".to_vec());
    tree.insert("/d/_b.scss".to_owned(), b"b { c: d; }".to_vec());
    for functions in [&[][..], &[("f()", &function as &dyn new_engine::host::Function)]] {
        let options = Options { functions, ..Options::default() };
        assert!(compile(&tree, "/x/../d/a.scss", &options).is_ok());
    }
}

/// What Dart Sass 1.109.0 passes to a logger, and what its exception has.
#[test]
fn gives_messages_and_errors_in_parts() {
    let source = "/* é😀 */ @mixin m($x) {\n  a { b: $x/2; }\n}\n@include m(4px);\n@debug \"é\"; @warn \"w\";\n.p .q\n\
                  [r] s[t]u { c: d; }\n.m > { &.n { c: d; } }\n";
    let mut tree = FileTree::default();
    tree.insert("/a.scss".to_owned(), source.as_bytes().to_vec());
    let options = Options { messages: Messages::Some, ..Options::default() };
    let failure = compile(&tree, "/a.scss", &options).map(|_| ()).unwrap_err();
    let point = |p: Point| [p.offset, p.line, p.column];
    let parts = |m: &Message| {
        let first = m.message.lines().next().unwrap().to_owned();
        let spots = m.spots.iter().map(|s| {
            assert_eq!(s.url.as_deref(), Some("file:///a.scss"));
            (point(s.start), point(s.end), s.text.clone(), s.context.clone(), s.label.clone())
        });
        (m.kind, first, spots.collect::<Vec<_>>(), m.stack(&options.style))
    };
    let spot = |start, end, text: &str, context: &str, label: Option<&str>| {
        (start, end, text.to_owned(), context.to_owned(), label.map(str::to_owned))
    };
    let expected = [
        (
            Kind::Deprecation("slash-div"),
            "Using / for division outside of calc() is deprecated and will be removed in Dart Sass 2.0.0.",
            vec![spot([34, 1, 9], [38, 1, 13], "$x/2", "  a { b: $x/2; }\n", None)],
            "/a.scss 2:10  m()\n/a.scss 4:1   root stylesheet\n",
        ),
        (
            Kind::Debug,
            "é",
            vec![spot([61, 4, 0], [71, 4, 10], "@debug \"é\"", "@debug \"é\"; @warn \"w\";\n", None)],
            "",
        ),
        (Kind::Warning, "w", vec![], "/a.scss 5:13  root stylesheet\n"),
        (
            Kind::Deprecation("adjacent-compounds"),
            "Adjacent compound selectors must be separated by whitespace. This will be an error in Dart Sass 2.0.0. \
             Suggestion:",
            vec![spot([94, 6, 4], [99, 6, 9], "s[t]u", "[r] s[t]u { c: d; }\n", None)],
            "",
        ),
        (
            Kind::Error,
            "Selector \".m >\" can't be used as a parent in a compound selector.",
            vec![
                spot([110, 7, 0], [114, 7, 4], ".m >", ".m > { &.n { c: d; } }\n", Some("outer selector")),
                spot([117, 7, 7], [118, 7, 8], "&", ".m > { &.n { c: d; } }\n", Some("parent selector")),
            ],
            "/a.scss 8:1  root stylesheet\n",
        ),
    ];
    let got: Vec<_> = failure.messages.iter().chain([&failure.error]).map(parts).collect();
    let expected = expected.map(|(kind, message, spots, stack)| (kind, message.to_owned(), spots, stack.to_owned()));
    assert_eq!(got, expected);
}

#[test]
fn messages_show_paths_of_windows() {
    let style = Style { directory: "/C:/Users/a".to_owned(), ..Style::default() };
    for (path, expected) in [
        ("/C:/Users/a/x.scss", "x.scss"),
        ("/c:/users/A/b/x.scss", "b\\x.scss"),
        ("/C:/Users/b/x.scss", "..\\b\\x.scss"),
        // The whole path is shorter, or the only one.
        ("/C:/x.scss", "C:\\x.scss"),
        ("/D:/b/x.scss", "D:\\b\\x.scss"),
    ] {
        assert_eq!(style.path(path), expected);
    }
}
