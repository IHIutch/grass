//! The compiler reuses a function's result when it is called again with the
//! same arguments. Each test calls a function several times, changes something
//! the result depends on, then calls it again with the same arguments.
//!
//! The first calls come in threes because the first one of a kind may emit a
//! deprecation warning, which keeps its result from being reused. A single
//! call before the change could pass by accident.
//!
//! Expected CSS comes from dart-sass 1.101.0.

use grass::Options;
use macros::{TestFs, TestLogger};

#[macro_use]
mod macros;

fn compile_with_files(input: &str, files: &[(&'static str, &'static str)]) -> String {
    let mut fs = TestFs::new();
    for (name, contents) in files {
        fs.add_file(name, contents);
    }
    grass::from_string(input.to_owned(), &Options::default().quiet(true).fs(&fs)).expect(input)
}

// Variables the function reads

test!(
    global_reassigned_at_root,
    r#"$g: 1;
@function f($x) { @return $g + $x; }
a { b: f(1); c: f(1); d: f(1); }
$g: 100;
a { b: f(1); }
"#,
    r#"a {
  b: 2;
  c: 2;
  d: 2;
}

a {
  b: 101;
}
"#
);

test!(
    global_reassigned_by_mixin,
    r#"$g: 1;
@function f($x) { @return $g + $x; }
@mixin set { $g: 100 !global; }
a { b: f(1); c: f(1); d: f(1); @include set; e: f(1); }
"#,
    r#"a {
  b: 2;
  c: 2;
  d: 2;
  e: 101;
}
"#
);

test!(
    global_reassigned_in_control_flow,
    r#"$g: 1;
@function f($x) { @return $g + $x; }
@each $i in 1, 2, 3 { a { b: f(1); c: f(1); d: f(1); } $g: $g * 10; }
a { b: f(1); }
"#,
    r#"a {
  b: 2;
  c: 2;
  d: 2;
}

a {
  b: 11;
  c: 11;
  d: 11;
}

a {
  b: 101;
  c: 101;
  d: 101;
}

a {
  b: 1001;
}
"#
);

#[test]
fn module_variable_reassigned() {
    let css = compile_with_files(
        r#"@use "m";
@function f($x) { @return m.$v + $x; }
a { b: f(1); c: f(1); d: f(1); }
a { b: m.get(1); c: m.get(1); d: m.get(1); }
m.$v: 100;
a { b: f(1); c: m.get(1); }
"#,
        &[(
            "_m.scss",
            r#"$v: 1;
@function get($x) { @return $v + $x; }
"#,
        )],
    );
    assert_eq!(
        css,
        r#"a {
  b: 2;
  c: 2;
  d: 2;
}

a {
  b: 2;
  c: 2;
  d: 2;
}

a {
  b: 101;
  c: 101;
}
"#
    );
}

#[test]
fn global_module_variable_reassigned() {
    let css = compile_with_files(
        r#"@use "m" as *;
@function f($x) { @return $v + $x; }
a { b: f(1); c: f(1); d: f(1); }
a { b: get(1); c: get(1); d: get(1); }
$v: 100;
a { b: f(1); c: get(1); }
"#,
        &[(
            "_m.scss",
            r#"$v: 1;
@function get($x) { @return $v + $x; }
"#,
        )],
    );
    assert_eq!(
        css,
        r#"a {
  b: 2;
  c: 2;
  d: 2;
}

a {
  b: 2;
  c: 2;
  d: 2;
}

a {
  b: 101;
  c: 101;
}
"#
    );
}

#[test]
fn prefixed_module_variable_reassigned() {
    let css = compile_with_files(
        r#"@use "fwd";
a { b: fwd.$p-v; }
a { b: fwd.p-get(1); c: fwd.p-get(1); d: fwd.p-get(1); }
fwd.$p-v: 100;
a { b: fwd.p-get(1); }
"#,
        &[
            (
                "_fwd.scss",
                r#"@forward "m" as p-*;
"#,
            ),
            (
                "_m.scss",
                r#"$v: 1;
@function get($x) { @return $v + $x; }
"#,
            ),
        ],
    );
    assert_eq!(
        css,
        r#"a {
  b: 1;
}

a {
  b: 2;
  c: 2;
  d: 2;
}

a {
  b: 101;
}
"#
    );
}

#[test]
fn prefixed_module_variable_set_inside_module() {
    let css = compile_with_files(
        r#"@use "fwd";
@function f($x) { @return fwd.$q-p-v + $x; }
a { b: f(1); c: f(1); d: f(1); @include fwd.q-p-set; e: f(1); }
"#,
        &[
            (
                "_fwd.scss",
                r#"@forward "mid" as q-*;
"#,
            ),
            (
                "_m.scss",
                r#"$v: 1;
@mixin set { $v: 100 !global; }
"#,
            ),
            (
                "_mid.scss",
                r#"@forward "m" as p-*;
"#,
            ),
        ],
    );
    assert_eq!(
        css,
        r#"a {
  b: 2;
  c: 2;
  d: 2;
  e: 101;
}
"#
    );
}

#[test]
fn two_prefixes_for_one_variable() {
    let css = compile_with_files(
        r#"@use "left";
@use "right";
@function f($x) { @return left.$l_v + $x; }
a { b: f(1); c: f(1); d: f(1); }
right.$r_v: 100;
a { b: f(1); }
"#,
        &[
            (
                "_left.scss",
                r#"@forward "m" as l_*;
"#,
            ),
            (
                "_m.scss",
                r#"$v: 1;
"#,
            ),
            (
                "_right.scss",
                r#"@forward "m" as r_*;
"#,
            ),
        ],
    );
    assert_eq!(
        css,
        r#"a {
  b: 2;
  c: 2;
  d: 2;
}

a {
  b: 101;
}
"#
    );
}

test!(
    conditional_dependency,
    r#"$mode: a;
$a: 1;
$b: 2;
@function f($x) { @if $mode == a { @return $a + $x; } @return $b + $x; }
a { b: f(1); c: f(1); d: f(1); }
$b: 200;
a { b: f(1); }
$mode: b;
a { b: f(1); c: f(1); d: f(1); }
$b: 300;
a { b: f(1); }
$mode: a;
a { b: f(1); }
"#,
    r#"a {
  b: 2;
  c: 2;
  d: 2;
}

a {
  b: 2;
}

a {
  b: 201;
  c: 201;
  d: 201;
}

a {
  b: 301;
}

a {
  b: 2;
}
"#
);

test!(
    local_shadow_of_global,
    r#"$g: 1;
@function f($x) { @if $x == 1 { $g: 10; @return $g; } @return $g; }
@function dflt($x) { $g: 7 !default; $fresh: 7 !default; @return $g $fresh; }
a { b: f(1); c: f(1); d: f(1); e: f(2); f: f(2); g: f(2); }
a { b: dflt(1); c: dflt(1); d: dflt(1); }
$g: 100;
$fresh: 8;
a { b: f(1); c: f(2); d: dflt(1); }
$g: null;
a { d: dflt(1); }
"#,
    r#"a {
  b: 10;
  c: 10;
  d: 10;
  e: 1;
  f: 1;
  g: 1;
}

a {
  b: 1 7;
  c: 1 7;
  d: 1 7;
}

a {
  b: 10;
  c: 100;
  d: 100 8;
}

a {
  d: 7 8;
}
"#
);

test!(
    default_argument_reads_global,
    r#"$g: 1;
@function f($x, $y: $g) { @return $x + $y; }
a { b: f(1); c: f(1); d: f(1); }
$g: 100;
a { b: f(1); }
"#,
    r#"a {
  b: 2;
  c: 2;
  d: 2;
}

a {
  b: 101;
}
"#
);

// A variable on its own is read in another way than the operand of an operation.
#[test]
fn variables_read_on_their_own() {
    let css = compile_with_files(
        r#"@use "m";
@use "n" as *;
@function f($x) { @return $v; }
@function g($x) { @return m.$v; }
a { b: f(1); c: f(1); d: f(1); }
a { b: g(1); c: g(1); d: g(1); }
$v: 100;
m.$v: 200;
a { b: f(1); c: g(1); }
"#,
        &[("_m.scss", "$v: 2;\n"), ("_n.scss", "$v: 1;\n")],
    );
    assert_eq!(
        css,
        r#"a {
  b: 1;
  c: 1;
  d: 1;
}

a {
  b: 2;
  c: 2;
  d: 2;
}

a {
  b: 100;
  c: 200;
}
"#
    );
}

// A `!default` assignment reads the variable to find out whether it is set.
test!(
    default_assignment_reads_global,
    r#"@function f($x) { $later: 1 !default; @return $later + $x; }
a { b: f(1); c: f(1); d: f(1); }
$later: 100;
a { b: f(1); }
"#,
    r#"a {
  b: 2;
  c: 2;
  d: 2;
}

a {
  b: 101;
}
"#
);

#[test]
fn default_assignment_reads_module_variable() {
    let css = compile_with_files(
        r#"@use "m";
@function f($x) { m.$v: 100 !default; @return $x; }
a { b: f(1); c: f(1); d: f(1); }
m.$v: null;
a { b: f(1); c: m.$v; }
"#,
        &[("_m.scss", "$v: 1;\n")],
    );
    assert_eq!(
        css,
        r#"a {
  b: 1;
  c: 1;
  d: 1;
}

a {
  b: 1;
  c: 100;
}
"#
    );
}

// Functions the function calls

test!(
    helper_reads_global,
    r#"$g: 1;
@function h() { @return $g; }
@function f($x) { @return h() + $x; }
a { b: f(1); c: f(1); d: f(1); }
$g: 100;
a { b: f(1); }
"#,
    r#"a {
  b: 2;
  c: 2;
  d: 2;
}

a {
  b: 101;
}
"#
);

test!(
    cached_helper_dependency_reaches_outer_function,
    r#"$g: 1;
@function h($x) { @return $g + $x; }
@function f($x) { @return h($x) * 2; }
a { b: h(1); c: h(1); d: h(1); }
a { b: f(1); c: f(1); d: f(1); }
$g: 100;
a { b: f(1); c: h(1); }
"#,
    r#"a {
  b: 2;
  c: 2;
  d: 2;
}

a {
  b: 4;
  c: 4;
  d: 4;
}

a {
  b: 202;
  c: 101;
}
"#
);

test!(
    helper_function_redefined,
    r#"@function h() { @return 1; }
@function f($x) { @return h() + $x; }
a { b: f(1); c: f(1); d: f(1); }
@function h() { @return 100; }
a { b: f(1); }
"#,
    r#"a {
  b: 2;
  c: 2;
  d: 2;
}

a {
  b: 101;
}
"#
);

test!(
    helper_called_by_name_redefined,
    r#"@use "sass:meta";
@function h() { @return 1; }
@function f($x) { @return meta.call(meta.get-function("h")) + $x; }
a { b: f(1); c: f(1); d: f(1); }
@function h() { @return 100; }
a { b: f(1); }
"#,
    r#"a {
  b: 2;
  c: 2;
  d: 2;
}

a {
  b: 101;
}
"#
);

test!(
    plain_css_function_later_defined,
    r#"@function f($x) { @return h($x); }
a { b: f(1); c: f(1); d: f(1); }
@function h($x) { @return 100 + $x; }
a { b: f(1); }
"#,
    r#"a {
  b: h(1);
  c: h(1);
  d: h(1);
}

a {
  b: 101;
}
"#
);

test!(
    builtin_function_later_shadowed,
    r#"@function f($x) { @return grayscale($x) + 1; }
a { b: f(1); c: f(1); d: f(1); }
@function grayscale($x) { @return 100; }
a { b: f(1); }
"#,
    r#"a {
  b: grayscale(1)1;
  c: grayscale(1)1;
  d: grayscale(1)1;
}

a {
  b: 101;
}
"#
);

test!(
    calculation_function_later_shadowed,
    r#"@function f($x) { @return min($x, 2) + 1; }
a { b: f(1); c: f(1); d: f(1); }
@function min($a, $b) { @return 100; }
a { b: f(1); }
"#,
    r#"a {
  b: 2;
  c: 2;
  d: 2;
}

a {
  b: 101;
}
"#
);

test!(
    function_reference_returned,
    r#"@use "sass:meta";
@function h($x) { @return $x + 1; }
@function f($n) { @return meta.get-function($n); }
a { b: meta.call(f("h"), 1); c: meta.call(f("h"), 1); d: meta.call(f("h"), 1); }
@function h($x) { @return $x + 100; }
a { b: meta.call(f("h"), 1); }
"#,
    r#"a {
  b: 2;
  c: 2;
  d: 2;
}

a {
  b: 101;
}
"#
);

test!(
    function_reference_to_nested_closure,
    r#"@use "sass:meta";
$ref: null;
@function f($x) { @return meta.call($ref, $x); }
.a {
  $local: 1;
  @function nested($x) { @return $local + $x; }
  $ref: meta.get-function("nested") !global;
  b: f(1); c: f(1); d: f(1);
  $local: 100;
  e: f(1);
}
"#,
    r#".a {
  b: 2;
  c: 2;
  d: 2;
  e: 101;
}
"#
);

#[test]
fn one_partial_imported_by_two_modules() {
    let css = compile_with_files(
        r#"@use "one";
@use "two";
a { b: one.f(1); c: one.f(1); d: one.f(1); }
a { b: two.f(1); c: two.f(1); d: two.f(1); }
a { b: one.f(1); c: two.f(1); }
"#,
        &[
            (
                "_one.scss",
                r#"$v: 1;
@import "shared";
"#,
            ),
            (
                "_shared.scss",
                r#"@function f($x) { @return $v + $x; }
"#,
            ),
            (
                "_two.scss",
                r#"$v: 100;
@import "shared";
"#,
            ),
        ],
    );
    assert_eq!(
        css,
        r#"a {
  b: 2;
  c: 2;
  d: 2;
}

a {
  b: 101;
  c: 101;
  d: 101;
}

a {
  b: 2;
  c: 101;
}
"#
    );
}

// Names that start to exist, or arrive with an import

test!(
    variable_starts_to_exist,
    r#"@use "sass:meta";
@function f($x) { @return meta.variable-exists("later"); }
@function g($x) { @return meta.global-variable-exists("later"); }
a { b: f(1); c: f(1); d: f(1); }
a { b: g(1); c: g(1); d: g(1); }
$later: 1;
a { b: f(1); c: g(1); }
"#,
    r#"a {
  b: false;
  c: false;
  d: false;
}

a {
  b: false;
  c: false;
  d: false;
}

a {
  b: true;
  c: true;
}
"#
);

#[test]
fn variable_in_untaken_import_branch_starts_to_exist() {
    let css = compile_with_files(
        r#"@use "sass:meta";
@function f($x) { @return meta.variable-exists("later"); }
a { b: f(1); c: f(1); d: f(1); }
@import "late";
a { b: f(1); }
"#,
        &[(
            "_late.scss",
            r#"@if false { $later: 1 !global; }
"#,
        )],
    );
    assert_eq!(
        css,
        r#"a {
  b: false;
  c: false;
  d: false;
}

a {
  b: true;
}
"#
    );
}

test!(
    function_and_mixin_start_to_exist,
    r#"@use "sass:meta";
@function f($x) { @return meta.function-exists("later"); }
@function g($x) { @return meta.mixin-exists("later"); }
a { b: f(1); c: f(1); d: f(1); }
a { b: g(1); c: g(1); d: g(1); }
@function later() { @return 1; }
@mixin later { b: c; }
a { b: f(1); c: g(1); }
"#,
    r#"a {
  b: false;
  c: false;
  d: false;
}

a {
  b: false;
  c: false;
  d: false;
}

a {
  b: true;
  c: true;
}
"#
);

test!(
    only_a_mixin_starts_to_exist,
    r#"@use "sass:meta";
@function f($x) { @return meta.mixin-exists("later"); }
a { b: f(1); c: f(1); d: f(1); }
@mixin later { b: c; }
a { b: f(1); }
"#,
    r#"a {
  b: false;
  c: false;
  d: false;
}

a {
  b: true;
}
"#
);

#[test]
fn module_variables_change() {
    let css = compile_with_files(
        r#"@use "sass:meta";
@use "m";
@function f($x) { @return meta.inspect(meta.module-variables("m")); }
a { b: f(1); c: f(1); d: f(1); }
m.$v: 100;
a { b: f(1); }
"#,
        &[("_m.scss", "$v: 1;\n")],
    );
    assert_eq!(
        css,
        r#"a {
  b: ("v": 1);
  c: ("v": 1);
  d: ("v": 1);
}

a {
  b: ("v": 100);
}
"#
    );
}

#[test]
fn module_members_change() {
    let css = compile_with_files(
        r#"@use "sass:meta";
@use "sass:map";
@use "m";
@function f($x) { @return map.get(meta.module-variables("m"), "v") map.has-key(meta.module-functions("m"), "get"); }
@function g($x) { @return meta.variable-exists("v") meta.global-variable-exists("v", "m"); }
a { b: f(1); c: f(1); d: f(1); }
a { b: g(1); c: g(1); d: g(1); }
m.$v: 100;
a { b: f(1); c: g(1); }
@include meta.load-css("other");
a { b: f(1); c: g(1); }
"#,
        &[
            (
                "_m.scss",
                r#"$v: 1;
@function get() { @return 1; }
"#,
            ),
            (
                "_other.scss",
                r#"@use "m";
m.$v: 1000;
"#,
            ),
        ],
    );
    assert_eq!(
        css,
        r#"a {
  b: 1 true;
  c: 1 true;
  d: 1 true;
}

a {
  b: false true;
  c: false true;
  d: false true;
}

a {
  b: 100 true;
  c: false true;
}

a {
  b: 1000 true;
  c: false true;
}
"#
    );
}

// `$late` only starts to exist when the mixin runs, because the file that
// declares it is imported and has a `@use` of its own. In dart-sass it exists
// all along, so `$before` differs, but not the CSS.
#[test]
fn module_variable_starts_to_exist() {
    let css = compile_with_files(
        r#"@use "sass:meta";
@use "m";
@function f($x) { @return meta.global-variable-exists("late", "m"); }
$before: f(1) f(1) f(1);
@include m.declare;
a { b: f(1); }
"#,
        &[
            ("_m.scss", "@import \"inner\";\n"),
            (
                "_inner.scss",
                "@use \"sass:meta\";\n@mixin declare { $late: 1 !global; }\n",
            ),
        ],
    );
    assert_eq!(css, "a {\n  b: true;\n}\n");
}

#[test]
fn import_brings_names() {
    let css = compile_with_files(
        r#"$v: 1;
@function h() { @return 1; }
@function f($x) { @return h() + $v + $x; }
a { b: f(1); c: f(1); d: f(1); }
@import "late";
a { b: f(1); }
"#,
        &[(
            "_late.scss",
            r#"$v: 100;
@function h() { @return 1000; }
"#,
        )],
    );
    assert_eq!(
        css,
        r#"a {
  b: 3;
  c: 3;
  d: 3;
}

a {
  b: 1101;
}
"#
    );
}

#[test]
fn import_brings_forwarded_names() {
    let css = compile_with_files(
        r#"@use "sass:meta";
$v: 1;
@function h() { @return 1; }
@function f($x) { @return h() + $v + $x; }
@function g($x) { @return meta.mixin-exists("late-mixin") meta.variable-exists("late-var"); }
a { b: f(1); c: f(1); d: f(1); }
a { b: g(1); c: g(1); d: g(1); }
@import "late";
a { b: f(1); c: g(1); }
"#,
        &[
            (
                "_late.scss",
                r#"@forward "m";
"#,
            ),
            (
                "_m.scss",
                r#"$v: 100;
$late-var: 1;
@function h() { @return 1000; }
@mixin late-mixin { b: c; }
"#,
            ),
        ],
    );
    assert_eq!(
        css,
        r#"a {
  b: 3;
  c: 3;
  d: 3;
}

a {
  b: false false;
  c: false false;
  d: false false;
}

a {
  b: 1101;
  c: true true;
}
"#
    );
}

// The forwarded names only arrive at the end of the import, after the imported
// file has called the function.
#[test]
fn function_called_while_forwarded_names_are_imported() {
    let css = compile_with_files(
        r#"@use "sass:meta";
@function f($x) { @return meta.variable-exists("late-var"); }
@import "late";
a { b: f(1); }
"#,
        &[
            (
                "_late.scss",
                "@forward \"m\";\na { b: f(1); c: f(1); d: f(1); }\n",
            ),
            ("_m.scss", "$late-var: 1;\n"),
        ],
    );
    assert_eq!(
        css,
        r#"a {
  b: false;
  c: false;
  d: false;
}

a {
  b: true;
}
"#
    );
}

#[test]
fn nested_import_names_stay_nested() {
    let css = compile_with_files(
        r#"$v: 1;
@function h() { @return 1; }
@function f($x) { @return h() + $v + $x; }
a { b: f(1); c: f(1); d: f(1); }
a { @import "late"; b: f(1); c: inner(1); d: inner(1); e: inner(1); $v: 5; f: inner(1); }
a { b: f(1); }
"#,
        &[(
            "_late.scss",
            r#"$v: 100;
@function h() { @return 1000; }
@function inner($x) { @return h() + $v + $x; }
"#,
        )],
    );
    assert_eq!(
        css,
        r#"a {
  b: 3;
  c: 3;
  d: 3;
}

a {
  b: 3;
  c: 1101;
  d: 1101;
  e: 1101;
  f: 1006;
}

a {
  b: 3;
}
"#
    );
}

#[test]
fn nested_import_sets_global() {
    let css = compile_with_files(
        r#"$v: 1;
@function f($x) { @return $v + $x; }
a { b: f(1); c: f(1); d: f(1); }
a { @import "late"; b: f(1); }
a { b: f(1); }
"#,
        &[(
            "_late.scss",
            r#"$v: 100 !global;
"#,
        )],
    );
    assert_eq!(
        css,
        r#"a {
  b: 2;
  c: 2;
  d: 2;
}

a {
  b: 101;
}

a {
  b: 101;
}
"#
    );
}

// Context and side effects

test!(
    parent_selector_read,
    r##"@function f($x) { @return "#{&}" $x; }
.one { b: f(1); c: f(1); d: f(1); }
.two { b: f(1); .three & { b: f(1); } }
"##,
    r#".one {
  b: ".one" 1;
  c: ".one" 1;
  d: ".one" 1;
}

.two {
  b: ".two" 1;
}
.three .two {
  b: ".three .two" 1;
}
"#
);

test!(
    function_assigns_global_counter,
    r#"$n: 0;
@function f($x) { $n: $n + 1 !global; @return $x; }
@function g($x) { @return f($x); }
a { b: f(1); c: f(1); d: $n; e: g(1); f: g(1); g: $n; }
"#,
    r#"a {
  b: 1;
  c: 1;
  d: 2;
  e: 1;
  f: 1;
  g: 4;
}
"#
);

test!(
    context_dependent_calculation,
    r#"@function f($x) { @return calc(1px + 1px); }
@function g($x) { @return min(1px, $x); }
a { b: f(1); c: f(1); d: f(1); }
@supports (width: f(1)) { a { b: f(1); } }
@supports (width: calc(1px + 1px)) { a { b: g(2px); c: g(2px); } }
@supports (width: g(2px)) { a { b: g(2px); } }
"#,
    r#"a {
  b: 2px;
  c: 2px;
  d: 2px;
}

@supports (width: calc(1px + 1px)) {
  a {
    b: 2px;
  }
}
@supports (width: calc(1px + 1px)) {
  a {
    b: 1px;
    c: 1px;
  }
}
@supports (width: min(1px, 2px)) {
  a {
    b: 1px;
  }
}
"#
);

// Telling arguments apart

test!(
    argument_map_changed,
    r#"@use "sass:map";
$m: (a: 1);
@function f($m) { @return map.get($m, a) map.get($m, b); }
@function big($m) { @return map.get($m, k9) map.get($m, b); }
$big: ();
@for $i from 1 through 20 { $big: map.merge($big, (k#{$i}: $i)); }
a { b: f($m); c: f($m); d: f($m); }
a { b: big($big); c: big($big); d: big($big); }
$m: map.merge($m, (a: 100, b: 2));
$big: map.merge($big, (k9: 100, b: 2));
a { b: f($m); c: big($big); }
"#,
    r#"a {
  b: 1;
  c: 1;
  d: 1;
}

a {
  b: 9;
  c: 9;
  d: 9;
}

a {
  b: 100 2;
  c: 100 2;
}
"#
);

test!(
    argument_map_changed_in_loop,
    r#"@use "sass:map";
$m: ();
@function f($m) { @return length(map.keys($m)) map.get($m, last); }
@for $i from 1 through 12 { $m: map.merge($m, (k#{$i}: $i, last: $i)); a { b: f($m); c: f($m); d: f($m); } }
"#,
    r#"a {
  b: 2 1;
  c: 2 1;
  d: 2 1;
}

a {
  b: 3 2;
  c: 3 2;
  d: 3 2;
}

a {
  b: 4 3;
  c: 4 3;
  d: 4 3;
}

a {
  b: 5 4;
  c: 5 4;
  d: 5 4;
}

a {
  b: 6 5;
  c: 6 5;
  d: 6 5;
}

a {
  b: 7 6;
  c: 7 6;
  d: 7 6;
}

a {
  b: 8 7;
  c: 8 7;
  d: 8 7;
}

a {
  b: 9 8;
  c: 9 8;
  d: 9 8;
}

a {
  b: 10 9;
  c: 10 9;
  d: 10 9;
}

a {
  b: 11 10;
  c: 11 10;
  d: 11 10;
}

a {
  b: 12 11;
  c: 12 11;
  d: 12 11;
}

a {
  b: 13 12;
  c: 13 12;
  d: 13 12;
}
"#
);

test!(
    argument_list_changed,
    r#"@use "sass:list";
$l: 1 2 3 4 5 6 7 8;
$n: (1 2) (3 (4 5));
@function f($l) { @return list.nth($l, 2) list.length($l); }
a { b: f($l); c: f($l); d: f($l); }
a { b: f($n); c: f($n); d: f($n); }
$l: list.set-nth($l, 2, 100);
$n: list.set-nth($n, 2, 3 (4 6));
a { b: f($l); c: f($n); }
a { b: f(1 2 3); c: f((1, 2, 3)); d: f([1 2 3]); }
"#,
    r#"a {
  b: 2 8;
  c: 2 8;
  d: 2 8;
}

a {
  b: 3 4 5 2;
  c: 3 4 5 2;
  d: 3 4 5 2;
}

a {
  b: 100 8;
  c: 3 4 6 2;
}

a {
  b: 2 3;
  c: 2 3;
  d: 2 3;
}
"#
);

test!(
    equal_arguments_with_different_spelling,
    r#"@use "sass:meta";
@function f($x) { @return meta.inspect($x); }
a { b: f(red); c: f(red); d: f(red); e: f(#f00); f: f(#ff0000); g: f(rgb(255, 0, 0)); h: f(hsl(0, 100%, 50%)); }
a { b: f(96px); c: f(96px); d: f(96px); e: f(1in); f: f(96); }
a { b: f(1); c: f(1); d: f(1); e: f(1px); f: f(1%); h: f(-0.0); i: f(0); j: f(0.0); }
a { b: f("s"); c: f("s"); d: f("s"); e: f(s); f: f(""); g: f(null); h: f(()); i: f(true); j: f(false); }
a { b: f(1foo); c: f(1foo); d: f(1foo); e: f(1bar); f: f(1px * 1px); g: f(1px * 1em); }
a { b: f((1 2)); c: f((1 2)); d: f((1 2)); e: f((1, 2)); f: f([1 2]); g: f((1 (2 3))); h: f(((1 2) 3)); i: f((1 2 3)); }
a { b: f((red blue)); c: f((red blue)); d: f((red blue)); e: f((#f00 blue)); }
"#,
    r#"a {
  b: red;
  c: red;
  d: red;
  e: #f00;
  f: #ff0000;
  g: rgb(255, 0, 0);
  h: hsl(0, 100%, 50%);
}

a {
  b: 96px;
  c: 96px;
  d: 96px;
  e: 1in;
  f: 96;
}

a {
  b: 1;
  c: 1;
  d: 1;
  e: 1px;
  f: 1%;
  h: 0;
  i: 0;
  j: 0;
}

a {
  b: "s";
  c: "s";
  d: "s";
  e: s;
  f: "";
  g: null;
  h: ();
  i: true;
  j: false;
}

a {
  b: 1foo;
  c: 1foo;
  d: 1foo;
  e: 1bar;
  f: calc(1px * 1px);
  g: calc(1px * 1em);
}

a {
  b: 1 2;
  c: 1 2;
  d: 1 2;
  e: 1, 2;
  f: [1 2];
  g: 1 (2 3);
  h: (1 2) 3;
  i: 1 2 3;
}

a {
  b: red blue;
  c: red blue;
  d: red blue;
  e: #f00 blue;
}
"#
);

test!(
    slash_arguments,
    r#"@use "sass:math";
@function f($x) { @return $x; }
@function g($l) { @return $l; }
a { b: f(10px/8px); c: f(10px/8px); d: f(10px/8px); e: f(1.25); f: f(math.div(10px, 8px)); }
a { b: g((10px/8px 1)); c: g((10px/8px 1)); d: g((10px/8px 1)); e: g((1.25 1)); f: g((1.25 1)); g: g((10px/8px 1)); }
"#,
    r#"a {
  b: 1.25;
  c: 1.25;
  d: 1.25;
  e: 1.25;
  f: 1.25;
}

a {
  b: 10px/8px 1;
  c: 10px/8px 1;
  d: 10px/8px 1;
  e: 1.25 1;
  f: 1.25 1;
  g: 10px/8px 1;
}
"#
);

test!(
    missing_color_channels,
    r#"@use "sass:color";
@use "sass:meta";
@function f($x) { @return meta.inspect($x) color.is-missing($x, "hue"); }
a { b: f(hsl(none 50% 50%)); c: f(hsl(none 50% 50%)); d: f(hsl(none 50% 50%)); e: f(hsl(0 50% 50%)); f: f(hsl(0deg 50% 50% / none)); g: f(hsl(0deg 50% 50% / 0)); }
"#,
    r#"a {
  b: hsl(none 50% 50%) true;
  c: hsl(none 50% 50%) true;
  d: hsl(none 50% 50%) true;
  e: hsl(0, 50%, 50%) false;
  f: hsl(0deg 50% 50% / none) false;
  g: hsla(0, 50%, 50%, 0) false;
}
"#
);

test!(
    rest_and_keyword_arguments,
    r#"@use "sass:meta";
@use "sass:list";
@function pos($a, $rest...) { @return $a list.length($rest) meta.inspect($rest); }
@function kw($args...) { @return meta.inspect(meta.keywords($args)) list.length($args); }
@function named($a, $b: 2) { @return $a - $b; }
a { b: pos(1, 2, 3); c: pos(1, 2, 3); d: pos(1, 2, 3); e: pos(1, 2); f: pos(1, 2 3); g: pos(1, (2, 3)...); h: pos(1, (2 3)...); }
a { b: kw($x: 1); c: kw($x: 1); d: kw($x: 1); e: kw($x: 2); f: kw($y: 1); g: kw(); h: kw(1, $x: 1); i: kw((x: 3)...); }
a { b: named(1); c: named(1); d: named(1); e: named($b: 1, $a: 2); f: named(2, 1); g: named(1, $b: 3); }
"#,
    r#"a {
  b: 1 2 2, 3;
  c: 1 2 2, 3;
  d: 1 2 2, 3;
  e: 1 1 (2,);
  f: 1 1 (2 3,);
  g: 1 2 2, 3;
  h: 1 2 2 3;
}

a {
  b: (x: 1) 0;
  c: (x: 1) 0;
  d: (x: 1) 0;
  e: (x: 2) 0;
  f: (y: 1) 0;
  g: () 0;
  h: (x: 1) 1;
  i: (x: 3) 0;
}

a {
  b: -1;
  c: -1;
  d: -1;
  e: 1;
  f: 1;
  g: -2;
}
"#
);

test!(
    argument_list_passed_as_value,
    r#"@use "sass:meta";
@function inner($l) { @return meta.inspect(meta.keywords($l)) meta.type-of($l); }
@function outer($args...) { @return inner($args); }
a { b: outer(1, $x: 1); c: outer(1, $x: 1); d: outer(1, $x: 1); e: outer(1, $x: 2); f: outer(1); g: outer(1); }
@function t($l) { @return meta.type-of($l); }
@function tt($args...) { @return t($args); }
a { b: tt(1, 2); c: tt(1, 2); d: tt(1, 2); e: t((1, 2)); f: t((1, 2)); }
"#,
    r#"a {
  b: (x: 1) arglist;
  c: (x: 1) arglist;
  d: (x: 1) arglist;
  e: (x: 2) arglist;
  f: () arglist;
  g: () arglist;
}

a {
  b: arglist;
  c: arglist;
  d: arglist;
  e: list;
  f: list;
}
"#
);

#[cfg(feature = "random")]
#[test]
fn unique_id_differs_on_every_call() {
    let input = "@use \"sass:string\";\n\
                 @function f($x) { @return string.unique-id(); }\n\
                 @function g($x) { @return f($x); }\n\
                 a { b: f(1); c: f(1); d: f(1); e: g(1); f: g(1); g: g(1); }\n";
    let css = grass::from_string(input.to_owned(), &Options::default()).unwrap();
    let ids: std::collections::HashSet<&str> = css
        .lines()
        .filter_map(|line| line.split_once(": "))
        .map(|(_, id)| id)
        .collect();
    assert_eq!(ids.len(), 6, "{css}");
}

#[cfg(feature = "random")]
#[test]
fn random_differs_on_every_call() {
    let input = "@use \"sass:math\";\n\
                 @function f($x) { @return math.random(1000000000); }\n\
                 a { b: f(1); c: f(1); d: f(1); e: f(1); }\n";
    let css = grass::from_string(input.to_owned(), &Options::default()).unwrap();
    let values: std::collections::HashSet<&str> = css
        .lines()
        .filter_map(|line| line.split_once(": "))
        .map(|(_, value)| value)
        .collect();
    assert!(values.len() > 1, "{css}");
}

// Errors

#[test]
fn error_does_not_affect_a_later_compile() {
    let source = |ok: bool| {
        format!(
            "$ok: true;\n\
             @function inner($x) {{ @if not $ok {{ @error \"not ok\"; }} @return $x; }}\n\
             @function f($x) {{ @return inner($x) + 1; }}\n\
             a {{ b: f(1); c: f(1); d: f(1); }}\n\
             $ok: {ok};\n\
             a {{ b: f(1); }}\n"
        )
    };
    let options = Options::default();
    let expected = "a {\n  b: 2;\n  c: 2;\n  d: 2;\n}\n\na {\n  b: 2;\n}\n";

    assert_eq!(
        grass::from_string(source(true), &options).unwrap(),
        expected
    );
    let error = grass::from_string(source(false), &options).unwrap_err();
    assert!(error.to_string().contains("not ok"), "{error}");
    assert_eq!(
        grass::from_string(source(true), &options).unwrap(),
        expected
    );
}

test!(
    zero_and_negative_zero_are_different_arguments,
    r#"@use "sass:math";
@function f($x) { @return math.div(1, $x); }
a { b: f(0); c: f(0); d: f(-0.0); e: f(-0.0); f: f(0); }
"#,
    r#"a {
  b: calc(infinity);
  c: calc(infinity);
  d: calc(-infinity);
  e: calc(-infinity);
  f: calc(infinity);
}
"#
);

#[test]
fn nested_import_of_forwarded_members() {
    let files = [
        ("_plain.scss", "$v: 100;\n@function h() { @return 1000; }\n"),
        (
            "_own.scss",
            "$w: 7;\n@function inner($x) { @return $w + $x; }\n",
        ),
        ("_fwd.scss", "@forward \"plain\";\n@forward \"own\";\n"),
        (
            "_late.scss",
            "@import \"fwd\";\n@function g($x) { @return $v + $w + $x; }\n",
        ),
    ];
    let css = compile_with_files(
        r#"$v: 1;
@function h() { @return 1; }
@function f($x) { @return h() + $v + $x; }
a { b: f(1); c: f(1); }
a { @import "fwd"; b: f(1); c: h() + $v; d: inner(1); e: inner(1); $w: 50; f: inner(1); }
a { @import "late"; b: g(1); c: g(1); $v: 5; d: g(1); }
a { b: f(1); c: h() + $v; }
"#,
        &files,
    );
    assert_eq!(
        css,
        r#"a {
  b: 3;
  c: 3;
}

a {
  b: 3;
  c: 2;
  d: 8;
  e: 8;
  f: 51;
}

a {
  b: 52;
  c: 52;
  d: 56;
}

a {
  b: 3;
  c: 2;
}
"#
    );
}

#[test]
fn mixin_references_and_lists() {
    let css = compile_with_files(
        r#"@use "sass:meta";
@use "sass:map";
@use "m";
@function names($x) { @return map.keys(meta.module-mixins("m")); }
@function takes($x) { @return meta.accepts-content(meta.get-mixin($x)); }
@mixin one { a: b }
a { b: takes("one"); c: takes("one"); d: names(1); e: names(1); }
@mixin one { @content }
a { b: takes("one"); }
"#,
        &[("_m.scss", "@mixin p { a: b }\n")],
    );
    assert_eq!(
        css,
        r#"a {
  b: false;
  c: false;
  d: "p";
  e: "p";
}

a {
  b: true;
}
"#
    );
}

// `abs()` retries its argument as Sass math when it isn't a valid
// calculation, so the error from the first attempt is dropped.
test!(
    function_still_works_after_a_swallowed_error,
    r#"$g: 1;
@function inner($x) { @return $x; }
@function f($x) { @return abs(inner($x) + $g * 1px); }
a { b: f(1); c: f(1); d: f(1); }
$g: 100;
a { b: f(1); }
"#,
    r#"a {
  b: 2px;
  c: 2px;
  d: 2px;
}

a {
  b: 101px;
}
"#
);

// The retry also drops an error raised by `inner` itself, after which the
// compile goes on. dart-sass reports that error, so either outcome is fine
// here, but not a result kept from the failed attempt.
#[test]
fn function_that_fails_and_then_succeeds() {
    let input = r#"$ok: false;
$calls: 0;
@function inner($x) {
  $calls: $calls + 1 !global;
  @if not $ok { $ok: true !global; @error "not ok"; }
  @return $x + $calls;
}
@function f($x) { @return abs(inner($x) + 0); }
a { b: f(1); c: f(1); }
"#;
    match grass::from_string(input.to_owned(), &Options::default()) {
        Ok(css) => assert_eq!(css, "a {\n  b: 3;\n  c: 4;\n}\n"),
        Err(error) => assert!(error.to_string().contains("not ok"), "{error}"),
    }
}

/// Debug builds overflow cargo test's 2 MiB stack before the depth limit; see
/// `deep_nesting.rs`.
fn compile_on_8mib_stack(input: &str) -> Result<String, String> {
    let input = input.to_owned();
    std::thread::Builder::new()
        .stack_size(8 * 1024 * 1024)
        .spawn(move || {
            grass::from_string(input, &Options::default()).map_err(|error| error.to_string())
        })
        .unwrap()
        .join()
        .unwrap()
}

#[test]
fn unbounded_recursion_errors_after_shallow_calls_succeeded() {
    let input = "@function f($n) { @if $n > 0 and $n <= 10 { @return f($n - 1); } \
                 @if $n == 0 { @return 0; } @return f($n + 1); }\n\
                 a { b: f(10); c: f(10); d: f(10); e: f(5); }\n\
                 a { b: f(11); }\n";
    let error = compile_on_8mib_stack(input).unwrap_err();
    assert!(error.contains("Too much nesting."), "{error}");
}

// `sum(60)` fits on its own, but not below 60 calls to `below`, whether or not
// its result is already known.
#[test]
fn known_result_does_not_hide_a_depth_error() {
    let functions = "@function sum($n) { @if $n <= 0 { @return 0; } @return $n + sum($n - 1); }\n\
                     @function below($n) { @if $n <= 0 { @return sum(60); } @return below($n - 1); }\n";

    let shallow =
        format!("{functions}a {{ b: sum(60); c: sum(60); d: below(40); e: below(40); }}\n");
    assert_eq!(
        compile_on_8mib_stack(&shallow).unwrap(),
        "a {\n  b: 1830;\n  c: 1830;\n  d: 1830;\n  e: 1830;\n}\n"
    );

    for depth in [50, 60] {
        let deep = format!("{functions}a {{ b: sum(60); c: sum(60); d: below({depth}); }}\n");
        let error = compile_on_8mib_stack(&deep).unwrap_err();
        assert!(error.contains("Too much nesting."), "{error}");
    }
}

// The same, one level removed: `middle` is recorded while `sum`'s result is
// already known, so its own depth has to include what `sum` would have used.
#[test]
fn known_result_inside_a_known_result_does_not_hide_a_depth_error() {
    let input = "@function sum($n) { @if $n <= 0 { @return 0; } @return $n + sum($n - 1); }\n\
                 @function middle($n) { @return sum($n); }\n\
                 @function below($n) { @if $n <= 0 { @return middle(60); } @return below($n - 1); }\n\
                 a { b: sum(60); c: sum(60); d: middle(60); e: middle(60); f: below(50); }\n";
    let error = compile_on_8mib_stack(input).unwrap_err();
    assert!(error.contains("Too much nesting."), "{error}");
}

// What the host sees

#[cfg(feature = "custom-builtin-fns")]
#[test]
fn custom_function_is_called_every_time() {
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };

    use grass::sass_value::{SassNumber, Value};

    let calls = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&calls);
    let options = Options::default()
        .add_custom_fn_with_signature("host($x)", move |_, _| {
            let previous = counter.fetch_add(1, Ordering::Relaxed);
            Ok(Value::Dimension(SassNumber::new_unitless(previous + 1)))
        })
        .unwrap();
    let input = "@function f($x) { @return host($x); }\n\
                 @function g($x) { @return f($x); }\n\
                 a { b: f(1); c: f(1); d: g(1); e: g(1); }\n";

    let css = grass::from_string(input.to_owned(), &options).unwrap();

    assert_eq!(css, "a {\n  b: 1;\n  c: 2;\n  d: 3;\n  e: 4;\n}\n");
    assert_eq!(calls.load(Ordering::Relaxed), 4);
}

// `Builtin::new` takes a plain function pointer, like the compiler's own
// builtins, but the host's function can still have side effects.
#[cfg(feature = "custom-builtin-fns")]
#[test]
fn custom_function_pointer_is_called_every_time() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use grass::{
        sass_value::{ArgumentResult, SassNumber, Value},
        Builtin, Result, Visitor,
    };

    static CALLS: AtomicUsize = AtomicUsize::new(0);

    fn host(_: ArgumentResult, _: &mut Visitor) -> Result<Value> {
        let previous = CALLS.fetch_add(1, Ordering::Relaxed);
        Ok(Value::Dimension(SassNumber::new_unitless(previous + 1)))
    }

    let options = Options::default().add_custom_fn("host", Builtin::new(host));
    let input = "@function f($x) { @return host($x); }\n\
                 a { b: f(1); c: f(1); d: f(1); }\n";

    let css = grass::from_string(input.to_owned(), &options).unwrap();

    assert_eq!(css, "a {\n  b: 1;\n  c: 2;\n  d: 3;\n}\n");
}

// A host function can also hand Sass a reference to another host function.
#[cfg(feature = "custom-builtin-fns")]
#[test]
fn custom_function_reached_by_reference_is_called_every_time() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use grass::{
        sass_value::{ArgumentResult, SassFunction, SassNumber, Value},
        Builtin, Result, Visitor,
    };

    static CALLS: AtomicUsize = AtomicUsize::new(0);

    fn host(_: ArgumentResult, _: &mut Visitor) -> Result<Value> {
        let previous = CALLS.fetch_add(1, Ordering::Relaxed);
        Ok(Value::Dimension(SassNumber::new_unitless(previous + 1)))
    }

    fn get_host(_: ArgumentResult, _: &mut Visitor) -> Result<Value> {
        Ok(Value::FunctionRef(Box::new(SassFunction::Builtin(
            Builtin::new(host),
            "host".into(),
        ))))
    }

    let options = Options::default().add_custom_fn("get-host", Builtin::new(get_host));
    let input = "@use \"sass:meta\";\n\
                 $host: get-host();\n\
                 @function f($x) { @return meta.call($host, $x); }\n\
                 a { b: f(1); c: f(1); d: f(1); }\n";

    let css = grass::from_string(input.to_owned(), &options).unwrap();

    assert_eq!(css, "a {\n  b: 1;\n  c: 2;\n  d: 3;\n}\n");
}

#[test]
fn debug_and_warn_fire_as_often_as_without_reuse() {
    let input = "@function f($x) { @debug \"debug #{$x}\"; @return $x; }\n\
                 @function g($x) { @warn \"warn #{$x}\"; @return $x; }\n\
                 @function h($x) { @return f($x) + g($x); }\n\
                 a { b: f(1); c: f(1); d: f(1); e: g(1); f: g(1); g: g(1); h: h(1); i: h(1); }\n";
    let logger = TestLogger::default();
    grass::from_string(input.to_owned(), &Options::default().logger(&logger)).unwrap();

    assert_eq!(logger.debug_messages().len(), 5);
    // grass prints each `@warn` rule once.
    assert_eq!(logger.warning_messages(), ["warn 1"]);
}

// The suggested replacement names the amount, so each amount warns once.
#[test]
fn warning_that_depends_on_the_argument_fires_for_each_argument() {
    let input = "@function f($c, $by) { @return lighten($c, $by); }\n\
                 a { b: f(red, 10%); c: f(red, 10%); d: f(red, 10%); \
                 e: f(red, 20%); f: f(red, 20%); g: f(red, 10%); }\n";
    let logger = TestLogger::default();
    grass::from_string(input.to_owned(), &Options::default().logger(&logger)).unwrap();

    let warnings = logger.warning_messages();
    let suggesting = |amount: &str| {
        let suggestion = format!("color.adjust($color, $lightness: {amount})");
        warnings
            .iter()
            .filter(|warning| warning.contains(&suggestion))
            .count()
    };
    assert_eq!(suggesting("10%"), 1, "{warnings:?}");
    assert_eq!(suggesting("20%"), 1, "{warnings:?}");
}

#[test]
fn deprecation_warning_fires_once_for_each_call_site() {
    let input = "@function f($x) { @return percentage($x); }\n\
                 @function g($x) { @return percentage($x); }\n\
                 a { b: f(1); c: f(1); d: f(1); e: g(1); f: g(1); }\n";
    let logger = TestLogger::default();
    grass::from_string(input.to_owned(), &Options::default().logger(&logger)).unwrap();

    assert_eq!(logger.warning_messages().len(), 2);
}
