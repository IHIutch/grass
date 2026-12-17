#[macro_use]
mod macros;

test!(
    if_true,
    "a {\n  color: if(true, 1, 2)\n}\n",
    "a {\n  color: 1;\n}\n"
);
test!(
    if_equal,
    "a {\n  color: if(1 == 1, 1, 2)\n}\n",
    "a {\n  color: 1;\n}\n"
);
test!(
    if_not_equal,
    "a {\n  color: if(1 != 1, 1, 2)\n}\n",
    "a {\n  color: 2;\n}\n"
);
test!(
    if_named_args,
    "a {\n  color: if($condition: true, $if-true: 1, $if-false: 2)\n}\n",
    "a {\n  color: 1;\n}\n"
);
test!(
    if_false,
    "a {\n  color: if(false, 1, 2);\n}\n",
    "a {\n  color: 2;\n}\n"
);
test!(
    if_is_global_fn,
    "a {
        $a: get-function(if);
        color: call($a, true, 2, 3);
        color: call($a, false, 2, 3);
    }",
    "a {\n  color: 2;\n  color: 3;\n}\n"
);
error!(
    if_inside_call_does_not_lazily_eval_args,
    "a {
        $a: get-function(if);
        color: call($a, true, 2, red % 5);
    }",
    "Error: Undefined operation \"red % 5\"."
);
test!(
    feature_exists_dbl_quoted,
    "a {\n  color: feature-exists(\"at-error\")\n}\n",
    "a {\n  color: true;\n}\n"
);
test!(
    feature_exists_sgl_quoted,
    "a {\n  color: feature-exists('at-error')\n}\n",
    "a {\n  color: true;\n}\n"
);
test!(
    feature_exists_no_quotes,
    "a {\n  color: feature-exists(at-error)\n}\n",
    "a {\n  color: true;\n}\n"
);
test!(
    feature_exists_at_error,
    "a {\n  color: feature-exists(at-error)\n}\n",
    "a {\n  color: true;\n}\n"
);
test!(
    feature_exists_named_arg,
    "a {\n  color: feature-exists($feature: at-error)\n}\n",
    "a {\n  color: true;\n}\n"
);
test!(
    feature_exists_case_sensitive,
    "a {\n  color: feature-exists(at-erroR)\n}\n",
    "a {\n  color: false;\n}\n"
);
test!(
    feature_exists_global_variable_shadowing,
    "a {\n  color: feature-exists(global-variable-shadowing)\n}\n",
    "a {\n  color: true;\n}\n"
);
test!(
    feature_exists_extend_selector_pseudoclass,
    "a {\n  color: feature-exists(extend-selector-pseudoclass)\n}\n",
    "a {\n  color: true;\n}\n"
);
test!(
    feature_exists_units_level_3,
    "a {\n  color: feature-exists(units-level-3)\n}\n",
    "a {\n  color: true;\n}\n"
);
test!(
    feature_exists_custom_property,
    "a {\n  color: feature-exists(custom-property)\n}\n",
    "a {\n  color: true;\n}\n"
);
test!(
    feature_exists_nonsense,
    "a {\n  color: feature-exists(foo)\n}\n",
    "a {\n  color: false;\n}\n"
);
test!(
    feature_exists_at_error_named_arg,
    "a {\n  color: feature-exists($feature: at-error)\n}\n",
    "a {\n  color: true;\n}\n"
);
test!(
    unit_px,
    "a {\n  color: unit(1px)\n}\n",
    "a {\n  color: \"px\";\n}\n"
);
test!(
    unit_none,
    "a {\n  color: unit(1)\n}\n",
    "a {\n  color: \"\";\n}\n"
);
test!(
    unit_named_args,
    "a {\n  color: unit($number: 1px)\n}\n",
    "a {\n  color: \"px\";\n}\n"
);
test!(
    type_of_number,
    "a {\n  color: type-of(1)\n}\n",
    "a {\n  color: number;\n}\n"
);
test!(
    type_of_number_unit,
    "a {\n  color: type-of(1px)\n}\n",
    "a {\n  color: number;\n}\n"
);
test!(
    type_of_unquoted,
    "a {\n  color: type-of(foo)\n}\n",
    "a {\n  color: string;\n}\n"
);
test!(
    type_of_sgl_unquoted,
    "a {\n  color: type-of('red')\n}\n",
    "a {\n  color: string;\n}\n"
);
test!(
    type_of_dbl_unquoted,
    "a {\n  color: type-of(\"red\")\n}\n",
    "a {\n  color: string;\n}\n"
);
test!(
    type_of_3_hex_color,
    "a {\n  color: type-of(#fff)\n}\n",
    "a {\n  color: color;\n}\n"
);
test!(
    type_of_6_hex_color,
    "a {\n  color: type-of(#ffffff)\n}\n",
    "a {\n  color: color;\n}\n"
);
test!(
    type_of_named_color,
    "a {\n  color: type-of(red)\n}\n",
    "a {\n  color: color;\n}\n"
);
test!(
    type_of_empty_list,
    "a {\n  color: type-of(())\n}\n",
    "a {\n  color: list;\n}\n"
);
test!(
    type_of_spaced_list,
    "a {\n  color: type-of(1 2 3)\n}\n",
    "a {\n  color: list;\n}\n"
);
test!(
    type_of_important,
    "a {\n  color: type-of(!important)\n}\n",
    "a {\n  color: string;\n}\n"
);
test!(
    type_of_true,
    "a {\n  color: type-of(true)\n}\n",
    "a {\n  color: bool;\n}\n"
);
test!(
    type_of_false,
    "a {\n  color: type-of(false)\n}\n",
    "a {\n  color: bool;\n}\n"
);
test!(
    type_of_null,
    "a {\n  color: type-of(null)\n}\n",
    "a {\n  color: null;\n}\n"
);
test!(
    type_of_ident_plus_ident,
    "a {\n  color: type-of(hi + bye)\n}\n",
    "a {\n  color: string;\n}\n"
);
test!(
    type_of_map,
    "a {\n  color: type-of((a: b, c: d))\n}\n",
    "a {\n  color: map;\n}\n"
);
test!(
    type_of_parens,
    "a {\n  color: type-of(((a)))\n}\n",
    "a {\n  color: string;\n}\n"
);
test!(
    type_of_unary_op,
    "a {\n  color: type-of(- 2)\n}\n",
    "a {\n  color: number;\n}\n"
);
test!(
    type_of_nan,
    "a {\n  color: type-of((0 / 0))\n}\n",
    "a {\n  color: number;\n}\n"
);
test!(
    type_of_calculation,
    "a {\n  color: type-of(calc(var(--bs-border-width) * 2))\n}\n",
    "a {\n  color: calculation;\n}\n"
);
test!(
    type_of_arglist,
    "@mixin foo($a...) {color: type-of($a);}\na {@include foo(1, 2, 3, 4, 5);}",
    "a {\n  color: arglist;\n}\n"
);
test!(
    unitless_px,
    "a {\n  color: unitless(1px)\n}\n",
    "a {\n  color: false;\n}\n"
);
test!(
    unitless_num,
    "a {\n  color: unitless(1)\n}\n",
    "a {\n  color: true;\n}\n"
);
error!(
    unitless_string,
    "a {\n  color: unitless(foo)\n}\n", "Error: $number: foo is not a number."
);
test!(
    variable_does_exist,
    "$a: red; a {\n  color: variable-exists(a)\n}\n",
    "a {\n  color: true;\n}\n"
);
test!(
    variable_does_not_exist,
    "a {\n  color: variable-exists(a)\n}\n",
    "a {\n  color: false;\n}\n"
);
test!(
    variable_exists_named,
    "$a: red; a {\n  color: variable-exists($name: a)\n}\n",
    "a {\n  color: true;\n}\n"
);
test!(
    variable_exists_quoted,
    "$a: red; a {\n  color: variable-exists('a')\n}\n",
    "a {\n  color: true;\n}\n"
);
test!(
    variable_exists_local_is_null,
    "a {\n  $a: null; color: variable-exists(a)\n}\n",
    "a {\n  color: true;\n}\n"
);
test!(
    variable_exists_global_is_null,
    "$a: null; a {\n  color: variable-exists(a)\n}\n",
    "a {\n  color: true;\n}\n"
);
error!(
    variable_exists_not_string,
    "a {\n  color: variable-exists(12px)\n}\n", "Error: $name: 12px is not a string."
);
test!(
    mixin_does_exist,
    "@mixin a{} a {\n  color: mixin-exists(a)\n}\n",
    "a {\n  color: true;\n}\n"
);
test!(
    mixin_does_not_exist,
    "a {\n  color: mixin-exists(a)\n}\n",
    "a {\n  color: false;\n}\n"
);
test!(
    mixin_exists_named,
    "@mixin a{} a {\n  color: mixin-exists($name: a)\n}\n",
    "a {\n  color: true;\n}\n"
);
test!(
    function_does_exist,
    "@function a(){} a {\n  color: function-exists(a)\n}\n",
    "a {\n  color: true;\n}\n"
);
test!(
    builtin_function_does_exist,
    "a {\n  color: function-exists(function-exists)\n}\n",
    "a {\n  color: true;\n}\n"
);
test!(
    function_does_not_exist,
    "a {\n  color: function-exists(a)\n}\n",
    "a {\n  color: false;\n}\n"
);
test!(
    function_exists_named,
    "@function a(){} a {\n  color: function-exists($name: a)\n}\n",
    "a {\n  color: true;\n}\n"
);
test!(
    function_exists_not_global,
    "a {
      @function foo () {}
      color: function-exists($name: 'foo');
    }",
    "a {\n  color: true;\n}\n"
);
error!(
    function_exists_non_string,
    "a {color: function-exists(12px)}", "Error: $name: 12px is not a string."
);
error!(
    mixin_exists_non_string,
    "a {color: mixin-exists(12px)}", "Error: $name: 12px is not a string."
);
test!(
    local_mixin_exists,
    "a {
      @mixin a {}
      color: mixin-exists($name: a);
    }",
    "a {\n  color: true;\n}\n"
);
error!(
    call_single_arg_is_named,
    "a {
      color: call($function: get-function(\"red\"));
    }",
    "Error: Missing argument $color."
);
test!(
    call_all_args_named,
    "a {
      color: call($function: get-function(\"red\"), $color: #fff);
    }",
    "a {\n  color: 255;\n}\n"
);
test!(
    call_function_is_string_and_exists,
    "a {
      color: call(\"red\", blue);
    }",
    "a {\n  color: 0;\n}\n"
);
test!(
    call_function_is_string_and_dne,
    "a {
      color: call(\"reddd\", blue);
    }",
    "a {\n  color: reddd(blue);\n}\n"
);
test!(
    call_function_is_string_and_is_user_defined,
    "@function foo() {
        @return 5;
    }

    a {
      color: call(\"foo\");
    }",
    "a {\n  color: 5;\n}\n"
);
test!(
    get_function_css_parameter,
    "a {
      color: inspect(get-function('empty', $css: true));
    }",
    "a {\n  color: get-function(\"empty\");\n}\n"
);
error!(
    feature_exists_no_args,
    "a {\n  color: feature-exists();\n}\n", "Error: Missing argument $feature."
);
error!(
    unit_no_args,
    "a {\n  color: unit();\n}\n", "Error: Missing argument $number."
);
error!(
    unitless_no_args,
    "a {\n  color: unitless();\n}\n", "Error: Missing argument $number."
);

test!(
    if_positional_then_named,
    "a {\n  color: if(false, 1, $if-false: 2);\n}\n",
    "a {\n  color: 2;\n}\n"
);
test!(
    if_named_out_of_order,
    "a {\n  color: if($if-false: 2, $if-true: 1, $condition: false);\n}\n",
    "a {\n  color: 2;\n}\n"
);
test!(
    if_named_underscore,
    "a {\n  color: if(true, 1, $if_false: 2);\n}\n",
    "a {\n  color: 1;\n}\n"
);
test!(
    if_trailing_comma,
    "a {\n  color: if(true, 1, 2,);\n}\n",
    "a {\n  color: 1;\n}\n"
);
test!(
    if_does_not_evaluate_unselected_positional_branch,
    "a {\n  color: if(false, $undefined, 2);\n}\n",
    "a {\n  color: 2;\n}\n"
);
test!(
    if_does_not_evaluate_unselected_named_branch,
    "a {\n  color: if(true, 1, $if-false: $undefined);\n}\n",
    "a {\n  color: 1;\n}\n"
);
error!(
    if_no_args,
    "a {\n  color: if();\n}\n", "Error: Missing argument $condition."
);
error!(
    if_two_positional_args,
    "a {\n  color: if(true, 1);\n}\n", "Error: Missing argument $if-false."
);
error!(
    if_missing_named_if_true,
    "a {\n  color: if(true, $if-false: 2);\n}\n", "Error: Missing argument $if-true."
);
error!(
    if_too_many_positional_args,
    "a {\n  color: if(true, 1, 2, 3);\n}\n", "Error: Only 3 arguments allowed, but 4 were passed."
);
error!(
    if_arg_passed_by_position_and_name,
    "a {\n  color: if(true, 1, 2, $condition: false);\n}\n",
    "Error: Argument $condition was passed both by position and by name."
);
error!(
    if_splat_missing_if_false,
    "a {\n  color: if((true, 1)...);\n}\n", "Error: Missing argument $if-false."
);
test!(
    if_splat_skips_unselected_positional_branch,
    "a {\n  color: if(false, $undefined, (2,)...);\n}\n",
    "a {\n  color: 2;\n}\n"
);
test!(
    if_splat_skips_unselected_named_branch,
    "a {\n  color: if(true, $if-false: $undefined, (if-true: 1)...);\n}\n",
    "a {\n  color: 1;\n}\n"
);
error!(
    if_splat_duplicate_condition,
    "a {\n  color: if(true, 1, 2, (condition: false)...);\n}\n",
    "Error: Argument $condition was passed both by position and by name."
);
test!(
    if_splat_positional,
    "a {\n  color: if((true, 1, 2)...);\n}\n",
    "a {\n  color: 1;\n}\n"
);
test!(
    if_splat_named,
    "a {\n  color: if((condition: true, if-true: 1, if-false: 2)...);\n}\n",
    "a {\n  color: 1;\n}\n"
);
error!(
    if_splat_validates_before_evaluating_condition,
    "a {\n  color: if($undefined, (1,)...);\n}\n", "Error: Missing argument $if-false."
);
error!(
    if_splat_evaluates_list_before_selecting_branch,
    "a {\n  color: if((true, 1, $undefined)...);\n}\n", "Error: Undefined variable."
);
test!(
    if_splat_overrides_explicit_named_branch,
    "a {\n  color: if(true, $if-true: $undefined, (if-true: 1, if-false: 2)...);\n}\n",
    "a {\n  color: 1;\n}\n"
);
test!(
    if_splat_evaluates_selected_explicit_branch,
    "a {\n  color: if(false, $if-false: 5 + 3, (if-true: 1)...);\n}\n",
    "a {\n  color: 8;\n}\n"
);
error!(
    if_splat_preserves_underscores_in_map_keys,
    "a {\n  color: if(true, 1, (if_false: 2)...);\n}\n", "Error: Missing argument $if-false."
);
error!(
    if_splat_preserves_underscores_in_second_map,
    "a {\n  color: if(false, (1,)..., (if_false: 2)...);\n}\n",
    "Error: Missing argument $if-false."
);
error!(
    if_splat_preserves_map_keys_in_forwarded_arguments,
    "@function f($args...) { @return if($args...); }\na { color: f(false, 1, (if_false: 2)...); }",
    "Error: Missing argument $if-false."
);
test!(
    if_splat_accepts_hyphenated_map_key,
    "a {\n  color: if(false, (1,)..., (if-false: 2)...);\n}\n",
    "a {\n  color: 2;\n}\n"
);
test!(
    if_splat_normalizes_explicit_keyword,
    "a {\n  color: if(false, 1, $if_false: 2, ()...);\n}\n",
    "a {\n  color: 2;\n}\n"
);

#[test]
fn if_splat_reports_unknown_names_like_explicit_keywords() {
    fn diagnostic(input: &str) -> String {
        let error = grass::from_string(input.to_owned(), &grass::Options::default()).unwrap_err();
        match error.kind() {
            grass::ErrorKind::ParseError { message, .. } => message,
            other => panic!("expected a Sass diagnostic, got {other:?}"),
        }
    }

    assert_eq!(
        diagnostic("a { color: if(true, 1, 2, (foo: 3)...); }"),
        diagnostic("a { color: if(true, 1, 2, $foo: 3); }")
    );
    assert_eq!(
        diagnostic("a { color: if(true, 1, (if-false: 2, foo: 3, bar: 4)...); }"),
        diagnostic("a { color: if(true, 1, 2, $foo: 3, $bar: 4); }")
    );
}
