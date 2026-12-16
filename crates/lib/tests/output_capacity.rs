//! The returned CSS string's spare capacity stays proportional to its length.
//! A fixed 256 KiB reservation used to stay attached to every result,
//! including an empty one (#18).

fn compile(input: &str, style: grass::OutputStyle) -> String {
    grass::from_string(input, &grass::Options::default().style(style)).unwrap()
}

#[test]
fn small_results_do_not_retain_a_large_buffer() {
    for style in [grass::OutputStyle::Expanded, grass::OutputStyle::Compressed] {
        for input in [
            "",
            "a { color: red; }",
            "@media print { a { b { color: red; } } }",
        ] {
            let css = compile(input, style);
            assert!(
                css.capacity() <= 4 * 1024,
                "{input:?} ({style:?}) kept {} bytes for {} bytes of CSS",
                css.capacity(),
                css.len()
            );
        }
    }
}

#[test]
fn statements_that_emit_nothing_do_not_keep_a_buffer() {
    // Each tree holds thousands of statements, but the serializer drops all
    // of them, so the result is empty.
    let cases = [
        // Compressed output strips ordinary comments.
        (
            "@for $i from 1 through 5000 { /* c #{$i} */ }",
            grass::OutputStyle::Compressed,
        ),
        // Unextended placeholder rules and their declarations.
        (
            "@for $i from 1 through 2000 { %p-#{$i} { color: red; } }",
            grass::OutputStyle::Expanded,
        ),
        (
            "@for $i from 1 through 2000 { %p-#{$i} { color: red; } }",
            grass::OutputStyle::Compressed,
        ),
    ];
    for (input, style) in cases {
        let css = compile(input, style);
        assert_eq!(css, "", "{input:?} ({style:?})");
        assert!(
            css.capacity() <= 4 * 1024,
            "{input:?} ({style:?}) kept {} bytes for empty CSS",
            css.capacity()
        );
    }
}

#[test]
fn output_longer_than_the_estimate_is_complete() {
    // Two statements with a long selector exceed the minimum reservation.
    let selector = (0..2_000)
        .map(|i| format!(".s{i}"))
        .collect::<Vec<_>>()
        .join(", ");
    let css = compile(
        &format!("{selector} {{ color: red; }}"),
        grass::OutputStyle::Compressed,
    );
    assert_eq!(css, format!("{}{{color:red}}", selector.replace(", ", ",")));
}
