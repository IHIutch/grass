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
