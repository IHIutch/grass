#[macro_use]
mod macros;

error!(
    variable_after_varargs,
    "@function foo($a..., $b) {\n  @return $a;\n}\n", "Error: expected \")\"."
);
error!(
    two_varargs,
    "@function foo($a..., $b...) {\n  @return $a;\n}\n", "Error: expected \")\"."
);
error!(
    varargs_one_period,
    "@function foo($a.) {\n  @return $a;\n}\n", "Error: expected \".\"."
);
error!(
    varargs_two_periods,
    "@function foo($a..) {\n  @return $a;\n}\n", "Error: expected \".\"."
);
test!(
    mixin_varargs_are_comma_separated,
    "@mixin foo($a...) {\n  color: $a;\n}\n\na {\n  @include foo(1, 2, 3, 4, 5);\n}\n",
    "a {\n  color: 1, 2, 3, 4, 5;\n}\n"
);
test!(
    function_varargs_are_comma_separated,
    "@function foo($a...) {\n  @return $a;\n}\n\na {\n  color: foo(1, 2, 3, 4, 5);\n}\n",
    "a {\n  color: 1, 2, 3, 4, 5;\n}\n"
);
test!(
    default_args_are_lazily_evaluated,
    "$da: a;\n\n@mixin foo($x: $da) {\n  color: $x;\n}\n$da: b;\n\na {\n  @include foo();\n}\n",
    "a {\n  color: b;\n}\n"
);
test!(
    variable_being_subtracted,
    "$index: 1;\n\n@function foo($a) {\n  @return $a;\n}\n\na {\n  color: foo($index - 1);\n}\n",
    "a {\n  color: 0;\n}\n"
);
test!(
    parens_in_default_arg_value,
    "@function foo($arg1: bar()) {\n    @return true;\n}\n\na {\n    color: foo();\n}\n",
    "a {\n  color: true;\n}\n"
);
test!(
    self_referential_default_arg_value,
    "@function foo($a, $b: $a) {\n    @return $b;\n}\n\na {\n    color: foo(2);\n}\n",
    "a {\n  color: 2;\n}\n"
);
test!(
    arg_errors_are_lazy_for_if,
    "a {\n  color: if(false, unit(foo), red);\n}\n",
    "a {\n  color: red;\n}\n"
);
test!(
    silent_comments_in_arg_with_default_val,
    "@function foo($a//
    ://
    red//
    ) {
      @return $a;
    }
    
    a {
      color: foo();
    }",
    "a {\n  color: red;\n}\n"
);
error!(
    nothing_after_open,
    "a { color:rgb(; }", "Error: expected \")\"."
);
error!(
    nothing_after_open_paren_in_fn_args,
    "@function foo(", "Error: expected \")\"."
);
error!(
    args_are_evaluated_eagerly,
    "@function foo($a) {\n    @return foo;\n}\n\na {\n    color: foo(unit(bar));\n}\n",
    "Error: $number: bar is not a number."
);
test!(
    variable_is_only_hyphens,
    "$--: red;

    a {
        color: foo($--);
    }",
    "a {\n  color: foo(red);\n}\n"
);
test!(
    no_space_after_colon_in_keyword_arg,
    "@function foo($a) {
        @return $a;
    }

    $b: red;

    a {
        color: foo($a:$b);
    }",
    "a {\n  color: red;\n}\n"
);
test!(
    comment_after_comma_in_func_args,
    "@mixin a(
      $foo,//foo
    ) {
        color: $foo;
    }

    a {
        @include a(red);
    }",
    "a {\n  color: red;\n}\n"
);
test!(
    filter_one_arg,
    "a {\n  color: foo(a=a);\n}\n",
    "a {\n  color: foo(a=a);\n}\n"
);
test!(
    filter_two_args,
    "a {\n  color: foo(a=a, b=b);\n}\n",
    "a {\n  color: foo(a=a, b=b);\n}\n"
);
test!(
    filter_whitespace,
    "a {\n  color: foo(   a  =  a  );\n}\n",
    "a {\n  color: foo(a=a);\n}\n"
);
test!(
    filter_whitespace_list,
    "a {\n  color: foo( A  a  =  a  );\n}\n",
    "a {\n  color: foo(A a=a);\n}\n"
);
test!(
    filter_function_call,
    "a {\n  color: foo(hue(green)=hue(green));\n}\n",
    "a {\n  color: foo(120deg=120deg);\n}\n"
);
test!(
    filter_addition,
    "a {\n  color: foo(1+1=1+1);\n}\n",
    "a {\n  color: foo(2=2);\n}\n"
);
test!(
    filter_splat_of_single_value,
    "a {\n  color: foo(a=a...);\n}\n",
    "a {\n  color: foo(a=a);\n}\n"
);
test!(
    filter_splat_of_list,
    "a {\n  color: foo(a=[a, b]...);\n}\n",
    "a {\n  color: foo(a=[a, b]);\n}\n"
);
test!(
    filter_both_null,
    "a {\n  color: foo(null=null);\n}\n",
    "a {\n  color: foo(=);\n}\n"
);
error!(
    filter_splat_missing_third_period,
    "a {\n  color: foo(1 + 1 = a..);\n}\n", "Error: expected \".\"."
);
error!(
    filter_invalid_css_value,
    "a {\n  color: foo((a: b)=a);\n}\n", "Error: (a: b) isn't a valid CSS value."
);
error!(
    filter_nothing_before_equal,
    "a {\n  color: foo(=a);\n}\n", "Error: expected \")\"."
);
error!(
    filter_nothing_after_equal,
    "a {\n  color: foo(a=);\n}\n", "Error: Expected expression."
);
error!(
    filter_equal_is_last_char,
    "a {\n  color: foo(a=", "Error: Expected expression."
);
error!(
    filter_value_after_equal_is_last_char,
    "a {\n  color: foo(a=a", "Error: expected \")\"."
);
error!(
    unclosed_paren_in_nested_args,
    "a { color: a(b(red); }", "Error: expected \")\"."
);
error!(
    filter_rhs_missing_closing_paren,
    "a { color: lighten(red=(green); }", "Error: expected \")\"."
);
test!(
    space_after_loud_comment,
    "@mixin foo($x) {
        color: $x;
    }

    a {
      @include foo($x /* blah */ : kwd-y);
    }",
    "a {\n  color: kwd-y;\n}\n"
);
test!(
    quoted_string_as_default_argument_value,
    r#"@function foo($font-family: 'Roboto, "Helvetica Neue", sans-serif') {
        @return $font-family;
    }

    a {
        color: foo();
    }"#,
    "a {\n  color: 'Roboto, \"Helvetica Neue\", sans-serif';\n}\n"
);
test!(
    args_do_not_affect_existing_outer_variables,
    "@mixin mixin2($a) {
        color: $a;
    }

    @mixin mixin1($a) {
        color: $a;
        @include mixin2(bar);
        color: $a;
    }

    a {
        @include mixin1(foo);
    }",
    "a {\n  color: foo;\n  color: bar;\n  color: foo;\n}\n"
);
test!(
    splat_ends_with_comma,
    "@function foo($arg1) {
      @return $arg1;
    }    

    a {
        color: foo(a...,);
    }",
    "a {\n  color: a;\n}\n"
);
test!(
    two_splat_ends_with_comma,
    "@function foo($arg1, $arg2) {
      @return $arg1 $arg2;
    }    

    a {
        color: foo((value1,)..., (arg2: value2)...);
    }",
    "a {\n  color: value1 value2;\n}\n"
);
error!(
    splat_ends_with_two_commas,
    "@function foo($arg1) {
      @return $arg1;
    }    

    a {
        color: foo(a...,,);
    }",
    "Error: expected \")\"."
);
error!(
    arg_ends_with_two_commas,
    "@function foo($arg1) {
      @return $arg1;
    }    

    a {
        color: foo(a,,);
    }",
    "Error: expected \")\"."
);
error!(
    duplicate_named_arg,
    "@function foo($a) {
        @return $a;
    }

    a {
        color: foo($a: red, $a: green);
    }",
    "Error: Duplicate argument."
);
error!(
    keyword_arg_before_positional,
    "@function foo($a, $b) {
        @return $a, $b;
    }

    a {
        color: foo($a: red, green);
    }",
    "Error: Positional arguments must come before keyword arguments."
);
error!(
    duplicate_arg_in_declaration,
    "@function foo($a, $a) {
        @return $a;
    }",
    "Error: Duplicate argument."
);
error!(
    variable_keyword_args_is_list,
    "@function foo($a...) {
        @return inspect($a);
    }

    a {
        color: foo(a..., a b...);
    }",
    "Error: Variable keyword arguments must be a map (was a b)."
);
error!(
    unknown_parameter_after_positional_argument,
    "@function f($a) { @return $a; } a { b: f(1, $foo: 2); }", "Error: No parameter named $foo."
);
error!(
    unknown_parameters_in_call_order,
    "@function f($a) { @return $a; } a { b: f(1, $foo: 2, $bar: 3); }",
    "Error: No parameters named $foo or $bar."
);
error!(
    mixin_unknown_parameter,
    "@mixin m($a) { b: $a; } a { @include m(1, $foo: 2); }", "Error: No parameter named $foo."
);
error!(
    if_unknown_parameter,
    "a { color: if(true, 1, 2, $foo: 3); }", "Error: No parameter named $foo."
);
error!(
    indirect_if_unknown_parameter,
    "a { b: call(get-function(if), true, 1, 2, $foo: 3); }", "Error: No parameter named $foo."
);
error!(
    indirect_if_checks_unselected_parameter,
    "a { b: call(get-function(if), true, 1, $foo: 3); }", "Error: Missing argument $if-false."
);
error!(
    math_abs_unknown_parameter,
    "@use 'sass:math'; a { b: math.abs(1, $foo: 2); }", "Error: No parameter named $foo."
);
error!(
    global_abs_unknown_parameters,
    "a { b: abs(1, $foo: 2, $bar: 3); }", "Error: No parameters named $foo or $bar."
);
error!(
    math_abs_duplicate_parameter,
    "@use 'sass:math'; a { b: math.abs(1, $number: 3); }",
    "Error: Argument $number was passed both by position and by name."
);
error!(
    join_unknown_parameters,
    "a { b: join(a, b, $foo: c, $bar: d); }", "Error: No parameters named $foo or $bar."
);
error!(
    zip_unknown_parameters,
    "a { b: zip(a, b, $z: c, $a: d, $b: e); }", "Error: No parameters named $z, $a or $b."
);
error!(
    keyword_arg_to_function_expecting_varargs,
    "a {\n  color: zip(a, b, $a: c);\n}\n", "Error: No parameter named $a."
);
error!(
    too_many_keyword_args_passed_one_extra_arg,
    "@function foo($a) {
        @return $a;
    }

    a {
        color: foo($a: red, $b: green);
    }",
    "Error: No parameter named $b."
);
error!(
    too_many_keyword_args_passed_two_extra_args,
    "@function foo($a) {
        @return $a;
    }

    a {
        color: foo($a: red, $b: green, $c: blue);
    }",
    "Error: No parameters named $b or $c."
);
error!(
    too_many_keyword_args_passed_three_extra_args,
    "@function foo($a) {
        @return $a;
    }

    a {
        color: foo($a: red, $b: green, $c: blue, $d: brown);
    }",
    "Error: No parameters named $b, $c or $d."
);
// Calls with only positional arguments bind them straight into the callee's
// scope. These cover the semantics that path has to preserve.
// `$b: $a` reads `$a` just before the callable is declared, so the closure
// captures a variable-lookup cache pointing at the global `$a`.
test!(
    positional_param_shadows_recently_read_outer_variable,
    "$a: outer;\n$b: $a;\n@function f($a) {\n  @return $a;\n}\nx {\n  y: f(inner);\n}\n",
    "x {\n  y: inner;\n}\n"
);
test!(
    positional_mixin_param_shadows_recently_read_outer_variable,
    "$a: outer;\n$b: $a;\n@mixin m($a) {\n  y: $a;\n}\nx {\n  @include m(inner);\n}\n",
    "x {\n  y: inner;\n}\n"
);
test!(
    default_after_positional_sees_earlier_param,
    "@function f($a, $b: $a * 2) {\n  @return $b;\n}\nx {\n  y: f(3);\n}\n",
    "x {\n  y: 6;\n}\n"
);
test!(
    positional_args_past_declared_go_to_rest,
    "@use \"sass:list\";\n@function f($a, $rest...) {\n  @return list.length($rest) list.separator($rest);\n}\nx {\n  y: f(1, 2, 3);\n  z: f(1);\n}\n",
    "x {\n  y: 2 comma;\n  z: 0 comma;\n}\n"
);
test!(
    positional_only_rest_has_no_keywords,
    "@use \"sass:meta\";\n@use \"sass:list\";\n@mixin m($args...) {\n  y: meta.inspect(meta.keywords($args));\n  z: list.length($args);\n}\nx {\n  @include m(1, 2);\n}\n",
    "x {\n  y: ();\n  z: 2;\n}\n"
);
test!(
    positional_args_nested_calls_to_same_function,
    "@function f($a, $b: 10) {\n  @return $a + $b;\n}\nx {\n  y: f(f(1), f(2, f(3, 4)));\n}\n",
    "x {\n  y: 20;\n}\n"
);
test!(
    positional_args_recursive_function,
    "@function fib($n) {\n  @if $n < 2 {\n    @return $n;\n  }\n  @return fib($n - 1) + fib($n - 2);\n}\nx {\n  y: fib(15);\n}\n",
    "x {\n  y: 610;\n}\n"
);
error!(
    positional_missing_argument,
    "@function f($a, $b) {\n  @return $a;\n}\nx {\n  y: f(1);\n}\n", "Error: Missing argument $b."
);
error!(
    positional_missing_argument_reported_before_defaults_evaluate,
    "@function f($a, $b: $undefined, $c) {\n  @return $a;\n}\nx {\n  y: f(1);\n}\n",
    "Error: Missing argument $c."
);
error!(
    positional_argument_error_reported_before_missing_argument,
    "@function f($a, $b) {\n  @return $a;\n}\nx {\n  y: f($undefined);\n}\n",
    "Error: Undefined variable."
);
error!(
    positional_rest_argument_error,
    "@function f($a, $rest...) {\n  @return $a;\n}\nx {\n  y: f(1, 2, $undefined);\n}\n",
    "Error: Undefined variable."
);

test!(
    wide_and_small_calls_reuse_frames_with_defaults,
    "@function wide($a,$b,$c,$d,$e,$f,$g,$h,$i,$j:$a + $i) { @return $j; }\n@function small($x) { @return $x; }\na { x: wide(1,2,3,4,5,6,7,8,9); y: small(42); z: wide(9,8,7,6,5,4,3,2,1,7); }\n",
    "a {\n  x: 10;\n  y: 42;\n  z: 7;\n}\n"
);

// Frames sized for every declared parameter (defaults, named arguments and
// rest included) and frames whose locals outgrow the inline scope store,
// reusing pooled maps in both directions. Verified against dart-sass 1.101.0.
test!(
    wide_calls_with_defaults_named_rest_and_locals,
    "@use \"sass:list\";\n@function d9($a, $b: 2, $c: 3, $d: 4, $e: 5, $f: 6, $g: 7, $h: 8, $i: 9) { @return $a + $b + $c + $d + $e + $f + $g + $h + $i; }\n@function l8($a, $b, $c, $d, $e, $f, $g, $h) { $x: $a + $h; $y: $x * 2; $z: $y - $b; @return $x + $y + $z + $c + $d + $e + $f + $g; }\n@function r9($a, $b, $c, $d, $e, $f, $g, $h, $rest...) { @return $a + $h + list.length($rest); }\na {\n  all-defaults: d9(1);\n  one-default: d9(1, 1, 1, 1, 1, 1, 1, 1);\n  named: d9($i: 0, $a: 10, $e: 0);\n  small-then-wide: l8(1, 2, 3, 4, 5, 6, 7, 8);\n  rest: r9(1, 2, 3, 4, 5, 6, 7, 8, 9, 10);\n  again: d9(1) + l8(1, 1, 1, 1, 1, 1, 1, 1);\n}\n",
    "a {\n  all-defaults: 45;\n  one-default: 17;\n  named: 40;\n  small-then-wide: 68;\n  rest: 11;\n  again: 59;\n}\n"
);
