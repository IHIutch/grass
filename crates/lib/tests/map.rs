#[macro_use]
mod macros;
test!(
    map_get_key_exists,
    "a {\n  color: map-get((a: b), a);\n}\n",
    "a {\n  color: b;\n}\n"
);
test!(
    map_get_key_exists_named,
    "a {\n  color: map-get($map: (a: b), $key: a);\n}\n",
    "a {\n  color: b;\n}\n"
);
test!(
    map_get_key_does_not_exist,
    "a {\n  color: map-get((a: b), foo);\n}\n",
    ""
);
test!(
    map_get_empty_list,
    "a {\n  color: map-get((), foo);\n}\n",
    ""
);
error!(
    map_get_non_map,
    "a {\n  color: map-get(foo, foo);\n}\n", "Error: $map: foo is not a map."
);
test!(
    map_get_nested,
    "a {\n  color: map-get((a: (b: (c: d))), a, b, c);\n}\n",
    "a {\n  color: d;\n}\n"
);
// it's an odd thing to do, but the spec suggests that the user
// can call the function like:
//     map.get("key2", "key3", $map: $my-map, $key: "key1")
// in this case we are to use the named argument $key as the
// first key and use the positional arguments at the front as
// $keys.  this test verifies this behavior.
test!(
    map_get_nested_named_and_positional,
    "a {\n  color: map-get(b, c, $map: (a: (b: (c: d))), $key: a);\n}\n",
    "a {\n  color: d;\n}\n"
);
test!(
    map_get_nested_key_does_not_exist,
    "a {\n  color: map-get((a: (b: (c: d))), a, d, e, f);\n}\n",
    ""
);
test!(
    map_get_nested_non_map,
    "a {\n  color: map-get((a: (b: c)), a, b, c, d);\n}\n",
    ""
);
error!(
    map_get_no_args,
    "a {\n  color: map-get();\n}\n", "Error: Missing argument $key."
);
error!(
    map_get_one_arg,
    "a {\n  color: map-get(1);\n}\n", "Error: Missing argument $key."
);
test!(
    map_has_key_true,
    "a {\n  color: map-has-key((a: b), a);\n}\n",
    "a {\n  color: true;\n}\n"
);
test!(
    map_has_key_false,
    "a {\n  color: map-has-key((a: b), foo);\n}\n",
    "a {\n  color: false;\n}\n"
);
test!(
    map_has_key_empty_list,
    "a {\n  color: map-has-key((), foo);\n}\n",
    "a {\n  color: false;\n}\n"
);
error!(
    map_has_key_non_map,
    "a {\n  color: map-has-key(foo, foo);\n}\n", "Error: $map: foo is not a map."
);
test!(
    map_keys_one,
    "a {\n  color: map-keys((a: b));\n}\n",
    "a {\n  color: a;\n}\n"
);
test!(
    map_keys_are_comma_separated,
    "a {\n  color: map-keys((a: b, c: d));\n}\n",
    "a {\n  color: a, c;\n}\n"
);
test!(
    map_keys_empty,
    "a {\n  color: inspect(map-keys(()));\n}\n",
    "a {\n  color: ();\n}\n"
);
error!(
    map_keys_non_map,
    "a {\n  color: map-keys(foo);\n}\n", "Error: $map: foo is not a map."
);
test!(
    map_values_one,
    "a {\n  color: map-values((a: b));\n}\n",
    "a {\n  color: b;\n}\n"
);
test!(
    map_values_empty,
    "a {\n  color: inspect(map-values(()));\n}\n",
    "a {\n  color: ();\n}\n"
);
test!(
    map_values_are_comma_separated,
    "a {\n  color: map-values((a: b, c: d));\n}\n",
    "a {\n  color: b, d;\n}\n"
);
error!(
    map_values_non_map,
    "a {\n  color: map-values(foo);\n}\n", "Error: $map: foo is not a map."
);
test!(
    map_projections_of_shared_entries,
    r#"@use "sass:map";
@use "sass:meta";
$original: ("first": (1 2), second: null, third: (nested: 3));
$updated: map.set($original, first, 4);
a {
  keys: meta.inspect(map.keys($original));
  values: meta.inspect(map.values($original));
  updated: meta.inspect($updated);
}"#,
    "a {\n  keys: \"first\", second, third;\n  values: 1 2, null, (nested: 3);\n  updated: (\"first\": 4, second: null, third: (nested: 3));\n}\n"
);
test!(
    map_merge_one,
    "a {\n  color: inspect(map-merge((a: b), (c: d)));\n}\n",
    "a {\n  color: (a: b, c: d);\n}\n"
);
test!(
    map_merge_both_empty,
    "a {\n  color: inspect(map-merge((), ()));\n}\n",
    "a {\n  color: ();\n}\n"
);
test!(
    map_merge_same_keys,
    "a {\n  color: inspect(map-merge((c: d, e: f), (c: 1, e: 2)));\n}\n",
    "a {\n  color: (c: 1, e: 2);\n}\n"
);
test!(
    map_merge_nested_empty,
    "a {b: inspect(map-merge((c: ()), c, ()))}",
    "a {\n  b: (c: ());\n}\n"
);
test!(
    map_merge_nested_overlapping_keys,
    "a {b: inspect(map-merge((c: (d: e, f: g, h: i)), c, (j: 1, f: 2, k: 3)))}",
    "a {\n  b: (c: (d: e, f: 2, h: i, j: 1, k: 3));\n}\n"
);
test!(
    map_merge_nested_intermediate_is_not_map,
    "a {b: inspect(map-merge((c: 1), c, d, (e: f)))}",
    "a {\n  b: (c: (d: (e: f)));\n}\n"
);
test!(
    map_merge_nested_leaf_is_not_map,
    "a {b: inspect(map-merge((c: 1), c, (d: e)))}",
    "a {\n  b: (c: (d: e));\n}\n"
);
test!(
    map_merge_nested_multiple_keys,
    "a {b: inspect(map-merge((c: (d: (e: (f: (g: h))))), c, d, e, f, (g: 1)))}",
    "a {\n  b: (c: (d: (e: (f: (g: 1)))));\n}\n"
);
error!(
    map_merge_map1_non_map,
    "a {\n  color: map-merge(foo, (a: b));\n}\n", "Error: $map1: foo is not a map."
);
error!(
    map_merge_map2_non_map,
    "a {\n  color: map-merge((a: b), foo);\n}\n", "Error: $map2: foo is not a map."
);
test!(
    map_dbl_quoted_key,
    "a {\n  color: map-get((\"a\": b), \"a\");\n}\n",
    "a {\n  color: b;\n}\n"
);
test!(
    map_key_quoting_ignored,
    "a {\n  color: map-get((\"a\": b), 'a');\n}\n",
    "a {\n  color: b;\n}\n"
);
test!(
    map_arbitrary_number_of_entries,
    "a {\n  color: inspect((a: b, c: d, e: f, g: h, i: j, h: k, l: m, n: o));\n}\n",
    "a {\n  color: (a: b, c: d, e: f, g: h, i: j, h: k, l: m, n: o);\n}\n"
);
test!(
    map_length,
    "a {\n  color: length((a: b, c: d, e: f));\n}\n",
    "a {\n  color: 3;\n}\n"
);
error!(
    map_has_key_one_arg,
    "a {\n  color: map-has-key(1);\n}\n", "Error: Missing argument $key."
);
test!(
    map_remove_one,
    "a {\n  color: inspect(map-remove((\"foo\": 1, \"bar\": 2), \"bar\"));\n}\n",
    "a {\n  color: (\"foo\": 1);\n}\n"
);
test!(
    map_remove_two,
    "a {\n  color: inspect(map-remove((\"foo\": 1, \"bar\": 2, \"baz\": 3), \"bar\", \"baz\"));\n}\n",
    "a {\n  color: (\"foo\": 1);\n}\n"
);
test!(
    map_remove_empty_list,
    "a {\n  color: inspect(map-remove((), foo));\n}\n",
    "a {\n  color: ();\n}\n"
);
error!(
    duplicate_key_in_declaration,
    "a {\n  $a: (foo: a, foo: b);\n}\n", "Error: Duplicate key."
);
error!(
    duplicate_key_appended_to_map_index,
    "$m: (a: 0, b: 0, c: 0, d: 0, e: 0, f: 0, g: 0, h: 0, 1in: null, 96px: 1);",
    "Error: Duplicate key."
);
error!(
    display_map,
    "a {\n  color: (a: b, c: d);\n}\n", "Error: (a: b, c: d) isn't a valid CSS value."
);
test!(
    map_comma_separated_list_as_key,
    "a {\n  color: map-keys(((1, 2): 3));\n}\n",
    "a {\n  color: 1, 2;\n}\n"
);
test!(
    map_inspect_comma_separated_list_as_key,
    "a {\n  color: inspect(((1, 2): 3));\n}\n",
    "a {\n  color: ((1, 2): 3);\n}\n"
);
test!(
    map_with_map_as_value,
    "$foo: (\"21by9\": (x: 21, y: 9));",
    ""
);
test!(
    paren_with_paren_element_and_trailing_comma,
    "$foo: ((\"<\", \"%3c\"), );",
    ""
);
test!(
    map_with_whitespace_after_trailing_comma,
    "$a: (foo: red, ); a {\n  color: inspect($a);\n}\n",
    "a {\n  color: (foo: red);\n}\n"
);
test!(
    map_merge_not_exactly_equal,
    "a {\n  color: inspect(map-merge((0cm: a), (0mm: b)));\n}\n",
    "a {\n  color: (0cm: b);\n}\n"
);
test!(
    map_equality_is_independent_of_order,
    "a {\n  color: (c: d, a: b)==(a: b, c: d);\n}\n",
    "a {\n  color: true;\n}\n"
);
test!(
    map_equality_considers_both_key_and_value,
    "a {\n  color: (a: b)==(a: c);\n}\n",
    "a {\n  color: false;\n}\n"
);
test!(
    important_as_key,
    "a {\n  color: inspect((a: b, !important: c));\n}\n",
    "a {\n  color: (a: b, !important: c);\n}\n"
);
test!(
    map_has_key_multiple_keys_true,
    r#"
    @use "sass:map";
    $fonts: (
        "Helvetica": (
          "weights": (
            "regular": 400,
            "medium": 500,
            "bold": 700
          )
        )
    );
    a {
        color: map.has-key($fonts, "Helvetica", "weights", "regular");
    }"#,
    "a {\n  color: true;\n}\n"
);
test!(
    map_has_key_multiple_keys_false,
    r#"
    @use "sass:map";
    $fonts: (
        "Helvetica": (
          "weights": (
            "regular": 400,
            "medium": 500,
            "bold": 700
          )
        )
    );
    a {
        color: map.has-key($fonts, "Helvetica", "colors");
    }"#,
    "a {\n  color: false;\n}\n"
);
test!(
    map_has_key_multiple_keys_value_is_null,
    "a {\n  color: map-has-key((a: (b: null)), \"a\", \"b\");\n}\n",
    "a {\n  color: true;\n}\n"
);
test!(
    map_has_key_multiple_keys_value_is_false,
    "a {\n  color: map-has-key((a: (b: false)), \"a\", \"b\");\n}\n",
    "a {\n  color: true;\n}\n"
);
test!(
    map_has_key_multiple_keys_deeply_nested,
    "a {\n  color: map-has-key((a: (b: (c: (d: (e: (f: (g: (h: (i: (j: (k: (l: m)))))))))))), a, b, c, d, e, f, g, h, i, j, k, l);\n}\n",
    "a {\n  color: true;\n}\n"
);
test!(
    map_has_key_multiple_keys_empty_map,
    "a {\n  color: map-has-key((), a, b, c);\n}\n",
    "a {\n  color: false;\n}\n"
);
test!(
    map_has_key_multiple_keys_value_isnt_map,
    "a {\n  color: map-has-key((a: (b: 5)), a, b, c);\n}\n",
    "a {\n  color: false;\n}\n"
);
error!(
    bang_identifier_not_important_as_key,
    "a {\n  color: inspect((a: b, !a: c));\n}\n", r#"Error: expected ")"."#
);
error!(
    bang_identifier_not_important_but_starts_with_i_as_key,
    "a {\n  color: inspect((a: b, !i: c));\n}\n", r#"Error: Expected "important"."#
);
error!(
    bang_identifier_not_important_ascii_whitespace_as_key,
    "a {\n  color: inspect((a: b, ! : c));\n}\n", r#"Error: Expected "important"."#
);
error!(
    bang_identifier_not_important_loud_comment_as_key,
    "a {\n  color: inspect((a: b, !/**/: c));\n}\n", r#"Error: expected ")"."#
);
test!(
    empty_with_single_line_comments,
    "$foo: (\n  \n  // :/a.b\n  \n  );
    a {
        color: inspect($foo);
    }",
    "a {\n  color: ();\n}\n"
);
test!(
    trailing_comma_in_doubly_nested_map,
    r#"$a: (
        foo: (
            a: b,
            c: d,
        )
    );"#,
    ""
);
error!(
    second_map_value_missing_colon,
    "a {\n  color: (a: b, c", "Error: expected \":\"."
);
error!(
    second_map_value_missing_closing_paren,
    "$a: (a: b, c: d", "Error: expected \")\"."
);
error!(
    first_map_value_missing_closing_paren,
    "$a: (a: b", "Error: expected \")\"."
);
error!(
    denies_comma_separated_list_without_parens_as_key,
    "$map: (a: 1, b, c, d: e);", "Error: expected \":\"."
);
error!(
    nothing_after_first_comma,
    "$map: (a: b,", "Error: expected \")\"."
);

// Dart Sass 1.101.0 reports each division at the literal, in evaluation order.
// Line and column are one-based and the end column is exclusive.
fn assert_map_divisions(
    logger: &macros::TestLogger,
    expected: &[(usize, std::ops::Range<usize>, &str)],
) {
    let warnings = logger.warnings();
    assert_eq!(warnings.len(), expected.len(), "{warnings:?}");
    for ((span, message), (line, columns, recommendation)) in warnings.iter().zip(expected) {
        assert_eq!(
            (span.begin.line + 1, span.begin.column + 1),
            (*line, columns.start)
        );
        assert_eq!(
            (span.end.line + 1, span.end.column + 1),
            (*line, columns.end)
        );
        assert_eq!(
            message,
            &format!(
                "DEPRECATION WARNING [slash-div]: Using / for division outside of calc() is \
                 deprecated and will be removed in Dart Sass 2.0.0.\n\n\
                 Recommendation: {recommendation}\n\n\
                 More info and automated migrator: https://sass-lang.com/d/slash-div"
            )
        );
    }
}

#[test]
fn map_division_warns_once_before_access() {
    let input = r#"@use "sass:map";
@use "sass:list";
@use "sass:meta";
$m: (q: 1/2);
a {
  get: map.get($m, q);
  insp: meta.inspect($m);
  vals: map.values($m);
  nth: list.nth($m, 1);
  @each $p in $m { pair: $p; }
  @each $k, $v in (q: 3/4) { split: $k $v; }
}"#;
    let logger = macros::TestLogger::default();
    let css =
        grass::from_string(input.to_owned(), &grass::Options::default().logger(&logger)).unwrap();
    assert_eq!(
        css,
        "a {
  get: 0.5;
  insp: (q: 0.5);
  vals: 0.5;
  nth: q 0.5;
  pair: q 0.5;
  split: q 0.75;
}
"
    );
    assert_map_divisions(
        &logger,
        &[
            (4, 9..12, "math.div(1, 2) or calc(1 / 2)"),
            (11, 23..26, "math.div(3, 4) or calc(3 / 4)"),
        ],
    );
}

#[test]
fn map_division_in_first_and_later_keys_and_values() {
    let input = r#"@use "sass:map";
@use "sass:meta";
$m: (1/2: 3/4, 1 / 4: 3 / 8);
a {
  keys: map.keys($m);
  get: map.get($m, 0.25);
  insp: meta.inspect($m);
}"#;
    let logger = macros::TestLogger::default();
    let css =
        grass::from_string(input.to_owned(), &grass::Options::default().logger(&logger)).unwrap();
    assert_eq!(
        css,
        "a {\n  keys: 0.5, 0.25;\n  get: 0.375;\n  insp: (0.5: 0.75, 0.25: 0.375);\n}\n"
    );
    assert_map_divisions(
        &logger,
        &[
            (3, 6..9, "math.div(1, 2) or calc(1 / 2)"),
            (3, 11..14, "math.div(3, 4) or calc(3 / 4)"),
            (3, 16..21, "math.div(1, 4) or calc(1 / 4)"),
            (3, 23..28, "math.div(3, 8) or calc(3 / 8)"),
        ],
    );
}

#[test]
fn map_division_chain_warns_even_without_access() {
    let logger = macros::TestLogger::default();
    let options = grass::Options::default().logger(&logger);
    grass::from_string("$m: (q: 8/2/2);".to_owned(), &options).unwrap();
    assert_map_divisions(
        &logger,
        &[
            (1, 9..12, "math.div(8, 2) or calc(8 / 2)"),
            (1, 9..14, "math.div(math.div(8, 2), 2) or calc(8 / 2 / 2)"),
        ],
    );
}

#[test]
fn map_division_duplicate_key() {
    let logger = macros::TestLogger::default();
    assert_err!(
        "$m: (0.5: a, 1/2: b);",
        "Error: Duplicate key.",
        grass::Options::default().logger(&logger)
    );
    assert_map_divisions(&logger, &[(1, 14..17, "math.div(1, 2) or calc(1 / 2)")]);
}

test!(
    map_division_preserves_slash_lists,
    r#"@use "sass:list";
@use "sass:meta";
$m: (ratio: list.slash(1, 2), font: 12px/2 sans-serif, grid: 1/2);
a { m: meta.inspect($m); aspect-ratio: 16/9; }"#,
    "a {\n  m: (ratio: 1 / 2, font: 12px/2 sans-serif, grid: 1/2);\n  aspect-ratio: 16/9;\n}\n",
    grass::Options::default().fatal_deprecation(grass::Deprecation::SlashDiv)
);

// Both expressions start at column 9, so the same ranges must be reported
// for the map literal and the parenthesized declaration on the next line.
fn assert_division_rewrite(expr: &str, result: &str, warnings: &[(std::ops::Range<usize>, &str)]) {
    let input =
        format!("@use \"sass:math\"; @use \"sass:map\";\n$m: (q: {expr});\na {{ x: ({expr}); y: map.get($m, q); }}");
    let logger = macros::TestLogger::default();
    let options = grass::Options::default().logger(&logger);
    let css = grass::from_string(input.clone(), &options).unwrap();
    assert_eq!(css, format!("a {{\n  x: {result};\n  y: {result};\n}}\n"));
    let expected: Vec<_> = (2..=3)
        .flat_map(|line| {
            warnings
                .iter()
                .map(move |(cols, text)| (line, cols.clone(), *text))
        })
        .collect();
    assert_map_divisions(&logger, &expected);

    assert_suggested_rewrites(&logger, &input, expr, &css);
}

// The exact warning assertions ensure both sites share a recommendation.
// Compile each alternative at both sites, including across loop iterations.
fn assert_suggested_rewrites(logger: &macros::TestLogger, input: &str, expr: &str, css: &str) {
    let messages = logger.warning_messages();
    let line = messages
        .last()
        .unwrap()
        .lines()
        .find_map(|line| line.strip_prefix("Recommendation: "))
        .unwrap();
    let (math, calc) = line.split_once(" or ").unwrap();
    // Dart Sass may keep a parenthesized division inside a math.div argument.
    let math_input = input.replace(expr, math);
    let options = grass::Options::default().silence_deprecation(grass::Deprecation::SlashDiv);
    assert_eq!(grass::from_string(math_input, &options).unwrap(), css);
    let options = grass::Options::default().fatal_deprecation(grass::Deprecation::SlashDiv);
    assert_eq!(
        grass::from_string(input.replace(expr, calc), &options).unwrap(),
        css
    );
}

#[test]
fn map_division_preserves_small_literals_in_rewrites() {
    assert_division_rewrite(
        "8/calc(0.000000000001 * 4000000000000)",
        "2",
        &[(
            9..47,
            "math.div(8, calc(0.000000000001 * 4000000000000)) or \
             calc(8 / calc(0.000000000001 * 4000000000000))",
        )],
    );
}

#[test]
fn map_division_keeps_calculation_constants_and_formats_arguments() {
    assert_division_rewrite(
        "8/calc(pi / pi + math.max(1,3))",
        "2",
        &[(
            9..40,
            "math.div(8, calc(pi / pi + math.max(1, 3))) or calc(8 / calc(pi / pi + math.max(1, 3)))",
        )],
    );
}

#[test]
fn map_division_preserves_escaped_parenthesis_in_function_name() {
    let expr = r"8/foo\(bar(1, 3)";
    let input = format!(
        r#"@use "sass:math"; @use "sass:map";
@function foo\(bar($a, $b) {{ @return $a + $b; }}
$m: (q: {expr});
a {{ x: ({expr}); y: map.get($m, q); }}"#
    );
    let logger = macros::TestLogger::default();
    let options = grass::Options::default().logger(&logger);
    let css = grass::from_string(input.clone(), &options).unwrap();
    assert_eq!(css, "a {\n  x: 2;\n  y: 2;\n}\n");
    let text = r"math.div(8, foo\(bar(1, 3)) or calc(8 / foo\(bar(1, 3))";
    assert_map_divisions(&logger, &[(3, 9..25, text), (4, 9..25, text)]);
    assert_suggested_rewrites(&logger, &input, expr, &css);
}

#[test]
fn map_division_preserves_nested_calls_across_iterations() {
    for call in ["min(1, 2)", "max(0, 1)", "clamp(0, 1, 2)", "math.div(2, 2)"] {
        let expr = format!("8/calc($n + {call})");
        let input = format!(
            r#"@use "sass:math"; @use "sass:map";
@each $n in 1, 3 {{
  $m: (q: {expr});
  a {{ x: ({expr}); y: map.get($m, q); }}
}}"#
        );
        let logger = macros::TestLogger::default();
        let options = grass::Options::default().logger(&logger);
        let css = grass::from_string(input.clone(), &options).unwrap();
        assert_eq!(
            css,
            "a {\n  x: 4;\n  y: 4;\n}\n\na {\n  x: 2;\n  y: 2;\n}\n"
        );
        let text = format!("math.div(8, calc($n + {call})) or calc(8 / calc($n + {call}))");
        let end = 11 + expr.len();
        assert_map_divisions(&logger, &[(3, 11..end, &text), (4, 11..end, &text)]);
        assert_suggested_rewrites(&logger, &input, &expr, &css);
    }
}

#[test]
fn map_division_keeps_grouped_denominator_in_chain() {
    assert_division_rewrite(
        "8/(2/2)/2",
        "4",
        &[
            (12..15, "math.div(2, 2) or calc(2 / 2)"),
            (9..16, "math.div(8, 2 / 2) or calc(8 / (2 / 2))"),
            (
                9..18,
                "math.div(math.div(8, 2 / 2), 2) or calc(8 / (2 / 2) / 2)",
            ),
        ],
    );
}

#[test]
fn map_division_keeps_calc_operand() {
    assert_division_rewrite(
        "8/calc(1 + 3)",
        "2",
        &[(9..22, "math.div(8, calc(1 + 3)) or calc(8 / calc(1 + 3))")],
    );
}

#[test]
fn map_division_includes_grouped_numerator_in_span() {
    assert_division_rewrite(
        "(8/2)/2",
        "2",
        &[
            (10..13, "math.div(8, 2) or calc(8 / 2)"),
            (9..16, "math.div(8 / 2, 2) or calc((8 / 2) / 2)"),
        ],
    );
}
