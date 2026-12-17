use macros::TestLogger;

#[macro_use]
mod macros;

#[test]
fn warn_debug() {
    let input = "@warn 2";
    let logger = TestLogger::default();
    let options = grass::Options::default().logger(&logger);
    let output = grass::from_string(input.to_string(), &options).expect(input);
    assert_eq!(&output, "");
    assert_eq!(&[] as &[String], logger.debug_messages().as_slice());
    assert_eq!(&[String::from("2")], logger.warning_messages().as_slice());
}

#[test]
fn simple_warn_with_semicolon() {
    let input = "@warn 2;";
    let logger = TestLogger::default();
    let options = grass::Options::default().logger(&logger);
    let output = grass::from_string(input.to_string(), &options).expect(input);
    assert_eq!(&output, "");
    assert_eq!(&[] as &[String], logger.debug_messages().as_slice());
    assert_eq!(&[String::from("2")], logger.warning_messages().as_slice());
}

#[test]
fn warn_logs_standalone_string_contents_in_both_output_styles() {
    let input = r#"
        @warn "quoted";
        @warn 'single';
        $message: "from variable";
        @warn $message;
        @warn 'say "hi"';
    "#;
    for style in [grass::OutputStyle::Expanded, grass::OutputStyle::Compressed] {
        let logger = TestLogger::default();
        let options = grass::Options::default().logger(&logger).style(style);
        assert_eq!(grass::from_string(input, &options).unwrap(), "");
        assert_eq!(
            logger.warning_messages(),
            ["quoted", "single", "from variable", r#"say "hi""#]
        );
    }
}

#[test]
fn warn_preserves_sass_text_in_both_output_styles() {
    let input = r#"@warn transparent; @warn ("abc", transparent, .5, #ff0000);"#;
    for style in [grass::OutputStyle::Expanded, grass::OutputStyle::Compressed] {
        let logger = TestLogger::default();
        let options = grass::Options::default().logger(&logger).style(style);
        grass::from_string(input, &options).unwrap();
        assert_eq!(
            logger.warning_messages(),
            ["transparent", r#""abc", transparent, 0.5, #ff0000"#]
        );
    }
}

#[test]
fn warn_while_quiet() {
    let input = "@warn 2;";
    let logger = TestLogger::default();
    let options = grass::Options::default().logger(&logger).quiet(true);
    let output = grass::from_string(input.to_string(), &options).expect(input);
    assert_eq!(&output, "");
    assert_eq!(&[] as &[String], logger.debug_messages().as_slice());
    assert_eq!(&[] as &[String], logger.warning_messages().as_slice());
}

#[test]
fn interpolation_warns_for_named_colors_in_selectors() {
    for style in [grass::OutputStyle::Expanded, grass::OutputStyle::Compressed] {
        let logger = TestLogger::default();
        let options = grass::Options::default().logger(&logger).style(style);
        grass::from_string("$c: transparent; .a-#{$c} {b:c}", &options).unwrap();
        let warnings = logger.warning_messages();
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("color value transparent in interpolation"));
        assert!(warnings[0].contains(r#"use '"" + $c'"#));
    }
}

#[test]
fn interpolation_warns_only_for_color_names_in_identifier_contexts() {
    let input =
        r#"a { b-#{#ff0000}: #{red}; c-#{#123456}: ok; d-#{"red"}: ok; e-#{rgb(254.9,0,0)}: ok; }"#;
    for quiet in [false, true] {
        let logger = TestLogger::default();
        let options = grass::Options::default().logger(&logger).quiet(quiet);
        grass::from_string(input, &options).unwrap();
        let warnings = logger.warning_messages();
        if quiet {
            assert!(warnings.is_empty());
        } else {
            assert_eq!(warnings.len(), 1);
            assert!(warnings[0].contains("color value red in interpolation"));
            assert!(warnings[0].contains("represented as #ff0000"));
        }
    }
}

#[test]
fn color_interpolation_warns_once_per_message_and_span() {
    let input = "@each $v in red, red, blue, #ff0000 { .a-#{$v} {x:y} } a { b-#{red}: ok }";
    let logger = TestLogger::default();
    let options = grass::Options::default().logger(&logger);
    grass::from_string(input, &options).unwrap();
    let warnings = logger.warning_messages();
    assert_eq!(warnings.len(), 4);
    for (warning, text) in warnings.iter().zip(["red", "blue", "#ff0000", "red"]) {
        assert!(warning.contains(&format!("represented as {text},")));
    }
}

#[test]
fn color_warning_preserves_precedence_in_suggested_concatenation() {
    let input = "$c: red; .a-#{$c or blue}-#{true and $c}-#{($c or blue)} {x:y}";
    let logger = TestLogger::default();
    let options = grass::Options::default().logger(&logger);
    grass::from_string(input, &options).unwrap();
    let warnings = logger.warning_messages();
    assert_eq!(warnings.len(), 3);
    assert!(warnings[0].contains(r#"use '"" + ($c or blue)'"#));
    assert!(warnings[1].contains(r#"use '"" + (true and $c)'"#));
    assert!(warnings[2].contains(r#"use '"" + ($c or blue)'"#));
}

#[test]
fn color_warning_excludes_trailing_comments_from_suggestions() {
    let input = r#"$c: transparent;
        .a-#{$c // note
        }{b:c}
        .b-#{$c or red // note
        }{b:c}
        .c-#{if(sass(true): red; else: "//") // note
        }{b:c}"#;
    for style in [grass::OutputStyle::Expanded, grass::OutputStyle::Compressed] {
        let logger = TestLogger::default();
        let options = grass::Options::default().logger(&logger).style(style);
        grass::from_string(input, &options).unwrap();
        let warnings = logger.warning_messages();
        assert_eq!(warnings.len(), 3);
        assert!(warnings[0].contains(r#"use '"" + $c'"#));
        assert!(warnings[1].contains(r#"use '"" + ($c or red)'"#));
        assert!(warnings[2].contains(r#"use '"" + if(sass(true): red; else: "//")'"#));
    }
}

#[test]
fn query_color_suggestions_exclude_comments_and_compile() {
    for style in [grass::OutputStyle::Expanded, grass::OutputStyle::Compressed] {
        for query in [
            "@at-root (without: EXPR)",
            "@media (color: EXPR)",
            "@media (EXPR)",
            "@media (width > EXPR)",
        ] {
            let logger = TestLogger::default();
            let options = grass::Options::default().logger(&logger).style(style);
            let source = format!("$c: red; {query} {{a {{x:y}}}}");
            let input = source.replace("EXPR", "$c or blue // note\n");
            let css = grass::from_string(input, &options).unwrap();
            let warnings = logger.warning_messages();
            assert_eq!(warnings.len(), 1, "{query}");
            let suggestion = warnings[0]
                .split_once("here, use '")
                .unwrap()
                .1
                .strip_suffix("'.")
                .unwrap();
            assert_eq!(suggestion, r#""" + ($c or blue)"#, "{query}");
            let fixed = source.replace("EXPR", suggestion);
            assert_eq!(grass::from_string(fixed, &options).unwrap(), css);
            assert_eq!(logger.warning_messages().len(), 1);
        }
    }
}

#[test]
fn color_warning_distinguishes_values_with_identical_css() {
    let input = "@each $v in red, hwb(0 0% 0%), red { .a-#{$v} {x:y} }";
    let logger = TestLogger::default();
    let options = grass::Options::default().logger(&logger);
    let css = grass::from_string(input, &options).unwrap();
    assert_eq!(css.matches(".a-red").count(), 3);
    let warnings = logger.warning_messages();
    assert_eq!(warnings.len(), 2);
    assert!(warnings[0].contains("represented as red,"));
    assert!(warnings[1].contains("represented as hwb(0 0% 0%),"));
}

#[test]
fn color_interpolation_checks_missing_channels_in_rgb() {
    let input =
        "a { b-#{hsl(none 100% 50%)}:ok; c-#{hwb(none 0% 100%)}:ok; d-#{rgb(none 0 0)}:ok }";
    let logger = TestLogger::default();
    let options = grass::Options::default().logger(&logger);
    grass::from_string(input, &options).unwrap();
    let warnings = logger.warning_messages();
    assert_eq!(warnings.len(), 2);
    assert!(warnings[0].contains("color value red in interpolation"));
    assert!(warnings[1].contains("color value black in interpolation"));
}

#[test]
fn at_root_query_warns_for_unquoted_color_interpolation() {
    let input = r##"$c: transparent;
        @at-root (without: #{$c}) {a{x:y}}
        @at-root (without: prefix-#{$c}) {a{x:y}}
        @at-root (without: "#{$c}") {a{x:y}}"##;
    for style in [grass::OutputStyle::Expanded, grass::OutputStyle::Compressed] {
        let logger = TestLogger::default();
        let options = grass::Options::default().logger(&logger).style(style);
        grass::from_string(input, &options).unwrap();
        let warnings = logger.warning_messages();
        assert_eq!(warnings.len(), 2);
        for warning in warnings {
            assert!(warning.contains("color value transparent in interpolation"));
            assert!(warning.contains(r#"use '"" + $c'"#));
        }
    }
}
