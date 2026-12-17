#[macro_use]
mod macros;

test!(
    basic_keywords,
    "@function foo($args...) {
        @return inspect(keywords($args));
    }
    a {
        color: foo($a: 1, $b: 2, $c: 3);
    }",
    "a {\n  color: (a: 1, b: 2, c: 3);\n}\n"
);
test!(
    access_keywords_in_variable,
    "@function foo($args...) {
        $a: keywords($args);
        @return 2;
    }
    a {
        color: foo($a: 1, $b: 2, $c: 3);
    }",
    "a {\n  color: 2;\n}\n"
);
error!(
    keywords_not_accessed,
    "@function foo($args...) {
        @return 2;
    }
    a {
        color: foo($a: 1, $b: 2, $c: 3);
    }",
    "Error: No parameters named $a, $b or $c."
);
test!(
    keywords_in_meta_module,
    r#"
    @use "sass:meta";
    @function foo($args...) {
        @return inspect(meta.keywords($args));
    }

    a {
        color: foo($a: 1, $b: 2, $c: 3);
    }"#,
    "a {\n  color: (a: 1, b: 2, c: 3);\n}\n"
);
test!(
    keyword_order_with_and_without_a_spread,
    r#"
    @use "sass:meta";
    @function capture($args...) {
        @return meta.inspect(meta.keywords($args));
    }
    a {
        explicit: capture($z: 1, $a: 2, $m: 3);
        spread: capture($z: 1, (a: 2, m: 3)...);
    }"#,
    "a {\n  explicit: (z: 1, a: 2, m: 3);\n  spread: (z: 1, a: 2, m: 3);\n}\n"
);
