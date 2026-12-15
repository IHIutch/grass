#[macro_use]
mod macros;

test!(
    each_space_separated_inner,
    "a {\n  @each $i in 1 2 3 {\n    color: $i;\n  }\n}\n",
    "a {\n  color: 1;\n  color: 2;\n  color: 3;\n}\n"
);
test!(
    each_comma_separated_inner,
    "a {\n  @each $i in 1, 2, 3 {\n    color: $i;\n  }\n}\n",
    "a {\n  color: 1;\n  color: 2;\n  color: 3;\n}\n"
);
test!(
    each_space_separated_outer,
    "@each $i in 1 2 3 {\n  a {\n    color: $i;\n  }\n}\n",
    "a {\n  color: 1;\n}\n\na {\n  color: 2;\n}\n\na {\n  color: 3;\n}\n"
);
test!(
    each_two_variables_one_null,
    "a {\n  @each $i, $c in 1 2 3 {\n    color: $i;\n  }\n}\n",
    "a {\n  color: 1;\n  color: 2;\n  color: 3;\n}\n"
);
test!(
    each_one_var_in_one_map,
    "a {\n  @each $i in (a: b) {\n    color: $i;\n  }\n}\n",
    "a {\n  color: a b;\n}\n"
);
test!(
    each_two_vars_in_one_map,
    "a {\n  @each $i, $c in (a: b) {\n    color: $i;\n  }\n}\n",
    "a {\n  color: a;\n}\n"
);
test!(
    each_two_vars_in_3_2_list,
    "a {\n  @each $i, $c in (1 2 3, 4 5) {\n    color: $i, $c;\n  }\n}\n",
    "a {\n  color: 1, 2;\n  color: 4, 5;\n}\n"
);
test!(
    each_paren_space_separated,
    "a {\n  @each $i in (1 2 3) {\n    color: $i;\n  }\n}\n",
    "a {\n  color: 1;\n  color: 2;\n  color: 3;\n}\n"
);
test!(
    type_of_each_space_separated_single_var,
    "a {\n  @each $i in 1 2 3 {\n    color: type-of($i);\n  }\n}\n",
    "a {\n  color: number;\n  color: number;\n  color: number;\n}\n"
);
test!(
    list_of_single_map_with_multiple_elements,
    "a {
        $settings: ();

        @each $config in [(a: b, c: d)] {
            $settings: map-merge($settings, $config);
        }

        color: inspect($settings);
    }",
    "a {\n  color: (a: b, c: d);\n}\n"
);
test!(
    indexing_variable_does_not_affect_outer_scopes,
    "a {
        $a: 1;
        $b: 1;

        @each $a in a b {
            color: $a;
            $b: $a;
        }

        color: $a;
        color: $b;
    }",
    "a {\n  color: a;\n  color: b;\n  color: 1;\n  color: b;\n}\n"
);
// todo: newlines are not correct
test!(
    multiline_comments_everywhere,
    "  /**/  @each  /**/  $a  /**/  ,  /**/  $b  /**/  in  /**/  (  /**/  a  /**/  ,  /**/  b  /**/  )  /**/  {  /**/  
        a {
            color: $a;
            color: $b;
        }
    }  /**/  ",
    "/**/ /**/\na {\n  color: a;\n}\n\n/**/\na {\n  color: b;\n}\n\n/**/\n"
);
test!(
    each_three_vars_in_map_pads_with_null,
    "a {\n  @each $k, $v, $x in (a: 1, b: 2) {\n    color: $k $v inspect($x);\n  }\n}\n",
    "a {\n  color: a 1 null;\n  color: b 2 null;\n}\n"
);
test!(
    each_one_var_in_map_is_space_separated_pair,
    "@use 'sass:list';\na {\n  @each $p in (a: 1, b: 2) {\n    color: list.length($p) list.separator($p) $p;\n  }\n}\n",
    "a {\n  color: 2 space a 1;\n  color: 2 space b 2;\n}\n"
);
test!(
    each_two_vars_in_map_keeps_list_keys_and_values,
    "a {\n  @each $k, $v in ((1 2): (3, 4)) {\n    color: inspect($k);\n    color: inspect($v);\n  }\n}\n",
    "a {\n  color: 1 2;\n  color: 3, 4;\n}\n"
);
test!(
    each_two_vars_in_empty_map,
    "@use 'sass:map';\na {\n  @each $k, $v in map.remove((a: 1), a) {\n    color: $k;\n  }\n  color: b;\n}\n",
    "a {\n  color: b;\n}\n"
);
test!(
    each_map_rebinding_variable_in_body_iterates_original_entries,
    "@use 'sass:map';\na {\n  $m: (a: 1, b: 2);\n  @each $k, $v in $m {\n    $m: map.set($m, z#{$k}, $v);\n    color: $k;\n  }\n  length: length($m);\n}\n",
    "a {\n  color: a;\n  color: b;\n  length: 4;\n}\n"
);
test!(
    each_two_vars_in_map_strips_slash_from_value,
    "a {\n  @each $k, $v in (q: 1/2) {\n    color: $v;\n  }\n}\n",
    "a {\n  color: 0.5;\n}\n"
);
test!(
    return_from_each_over_map,
    "@function first-over($map, $n) {\n  @each $k, $v in $map {\n    @if $v > $n {\n      @return $k;\n    }\n  }\n  @return null;\n}\n@function first-pair($map) {\n  @each $p in $map {\n    @return $p;\n  }\n}\na {\n  color: first-over((a: 1, b: 2, c: 3), 1);\n  color: inspect(first-over((a: 1), 9));\n  color: first-pair((a: 1, b: 2));\n}\n",
    "a {\n  color: b;\n  color: null;\n  color: a 1;\n}\n"
);
error!(
    each_two_vars_in_map_propagates_body_error,
    "a {\n  @each $k, $v in (a: 1) {\n    color: $v + $nope;\n  }\n}\n",
    "Error: Undefined variable."
);
error!(
    list_of_single_map,
    "a {
        @each $a in [(a: b)] {
          color: $a;
        }
      }",
    "Error: (a: b) isn't a valid CSS value."
);
error!(
    missing_closing_curly_brace,
    "@each $i in 1 {", "Error: expected \"}\"."
);
error!(
    in_has_characters_after,
    "@each $i inaa 0 1 2 {}", "Error: Expected \"in\"."
);
