//! Operators whose operands are variables. The evaluator reads such operands
//! in place instead of cloning them (#47); these pin down that evaluation
//! order, results and errors stay those of dart-sass 1.101.0.

use macros::TestFs;

#[macro_use]
mod macros;

test!(
    variable_is_read_before_right_operand_runs,
    "$a: 1;
    @function bump() {
      $a: 10 !global;
      @return 1;
    }
    a {
      left-var: $a + bump();
      right-var: bump() + $a;
    }",
    "a {\n  left-var: 2;\n  right-var: 11;\n}\n"
);
test!(
    logical_operators_with_variable_left_operand,
    "$t: 3px;
    $f: false;
    $n: null;
    a {
      and-truthy: $t and 4;
      and-falsy: $f and 4;
      or-truthy: $t or 4;
      or-null: $n or 4;
      or-falsy: $f or $n or 5;
    }",
    "a {\n  and-truthy: 4;\n  and-falsy: false;\n  or-truthy: 3px;\n  or-null: 4;\n  or-falsy: 5;\n}\n"
);
test!(
    variable_conditions,
    "$t: 3px;
    $f: false;
    $n: null;
    a {
      if-var: if($t, yes, no);
      if-null: if($n, yes, no);
      @if $f { bad: true; } @else if $t { good: true; }
    }",
    "a {\n  if-var: yes;\n  if-null: no;\n  good: true;\n}\n"
);
test!(
    variable_operand_shapes,
    "@use \"sass:math\";
    $w: 10px;
    $u: 2;
    $s: \"abc\";
    $c: red;
    $l: 1 2 3;
    a {
      var-var-mul: $w * $u;
      var-lit-plus: $w + 5;
      lit-var-minus: 100px - $w;
      var-var-ge: $w >= $w;
      var-lit-lt: $u < 3;
      var-str-eq: $s == \"abc\";
      var-str-ne: $s != abc;
      var-color-eq: $c == red;
      str-plus: $s + $w;
      str-plus-r: x + $s;
      list-plus: $l + $u;
      unit-convert: $w + 1in;
      module-var: math.$pi * $u;
      complex-unit: $w * $w;
      paren: ($w + 1) * $u;
    }",
    "a {\n  var-var-mul: 20px;\n  var-lit-plus: 15px;\n  lit-var-minus: 90px;\n  var-var-ge: true;\n  var-lit-lt: true;\n  var-str-eq: true;\n  var-str-ne: false;\n  var-color-eq: true;\n  str-plus: \"abc10px\";\n  str-plus-r: xabc;\n  list-plus: 1 2 32;\n  unit-convert: 106px;\n  module-var: 6.2831853072;\n  complex-unit: calc(100px * 1px);\n  paren: 22px;\n}\n"
);
// The two operands fail with different errors, so each test only passes if
// the left operand is read first.
error!(
    left_variable_error_is_reported_first,
    "a {\n  b: $x + unknown.$y;\n}\n", "Error: Undefined variable."
);
error!(
    left_namespaced_variable_error_is_reported_first,
    "a {\n  b: unknown.$y + $x;\n}\n", "Error: There is no module with the namespace \"unknown\"."
);
error!(
    undefined_variable_with_literal,
    "a {\n  b: $x + 1;\n}\n", "Error: Undefined variable."
);
error!(
    undefined_operation_on_variable,
    "$a: red;\na {\n  b: $a * 2;\n}\n", "Error: Undefined operation \"red * 2\"."
);

#[test]
fn variables_from_global_modules() {
    let mut fs = TestFs::new();
    fs.add_file("_vars.scss", "$size: 4px;\n$on: true;\n");

    let input = "@use \"vars\" as *;
    a {
      b: $size * 2;
      c: $on and $size;
      d: 1px + $size;
    }";

    assert_eq!(
        "a {\n  b: 8px;\n  c: 4px;\n  d: 5px;\n}\n",
        &grass::from_string(input.to_string(), &grass::Options::default().fs(&fs)).expect(input)
    );
}
