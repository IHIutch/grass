#![cfg(feature = "custom-builtin-fns")]

use grass_compiler::{from_string, sass_value::Value, Options};
use std::cell::RefCell;

thread_local! {
    static SAVED: RefCell<Option<Value>> = const { RefCell::new(None) };
}

fn capture() -> Options<'static> {
    Options::default()
        .add_custom_fn_with_signature("save($value)", |mut args, _| {
            SAVED.set(Some(args.get_err(0, "value")?));
            Ok(Value::True)
        })
        .unwrap()
}

#[test]
fn retained_mixin_debug() {
    let options = Options::default().add_custom_fn(
        "save",
        grass_compiler::Builtin::new(|mut args, _| {
            SAVED.set(Some(args.get_err(0, "value")?));
            Ok(Value::True)
        }),
    );
    from_string(
        r#"@use "sass:meta"; @mixin paint { color: red; } $x: save(meta.get-mixin("paint"));"#,
        &options,
    )
    .unwrap();
    let value = SAVED.take().unwrap();
    assert!(format!("{value:?}").contains("paint"));
}

fn replay() -> Options<'static> {
    Options::default()
        .add_custom_fn_with_signature("saved()", |_, _| Ok(SAVED.take().unwrap()))
        .unwrap()
}

#[test]
fn callable_from_a_previous_compile_cannot_run() {
    for (declaration, lookup, call) in [
        (
            "@function f() { @return 42; }",
            "meta.get-function('f')",
            "$x: meta.call(saved());",
        ),
        (
            "@mixin m { color: red; }",
            "meta.get-mixin('m')",
            "a { @include meta.apply(saved()); }",
        ),
    ] {
        from_string(
            format!("@use 'sass:meta'; {declaration} $x: save({lookup});"),
            &capture(),
        )
        .unwrap();
        let err = from_string(format!("@use 'sass:meta'; {call}"), &replay()).unwrap_err();
        assert!(
            err.to_string().contains("from another compilation"),
            "{err}"
        );
    }
}

#[test]
fn reentrant_compile_cannot_invoke_outer_function() {
    let options = Options::default()
        .add_custom_fn_with_signature("check($f)", |mut args, _| {
            let f = args.get_err(0, "f")?;
            SAVED.set(Some(f.clone()));
            let err =
                from_string("@use 'sass:meta'; $x: meta.call(saved());", &replay()).unwrap_err();
            assert!(
                err.to_string().contains("from another compilation"),
                "{err}"
            );
            Ok(f)
        })
        .unwrap();
    let css = from_string(
        "@use 'sass:meta'; @function f() { @return 42; }
         a { b: meta.call(check(meta.get-function('f'))); }",
        &options,
    )
    .unwrap();
    assert!(css.contains("b: 42"));
}

#[derive(Debug)]
struct Module;

impl grass_compiler::Importer for Module {
    fn canonicalize(
        &self,
        url: &str,
        _: bool,
        _: Option<&str>,
        _: codemap::Span,
    ) -> grass_compiler::Result<grass_compiler::ImportResolution> {
        Ok(grass_compiler::ImportResolution::Resolved {
            canonical_url: url.to_owned(),
            contents: "@mixin paint($x: red) { color: $x; }".into(),
            syntax: grass_compiler::InputSyntax::Scss,
        })
    }
}

#[test]
fn nested_imported_mixin_survives_error_and_options_reuse() {
    let options = capture().add_importer(std::rc::Rc::new(Module));
    for tail in ["@error 'stop';", ""] {
        let result = from_string(
            format!(
                "@use 'sass:meta'; @use 'theme';
                     $x: save((nested: (meta.get-mixin('paint', 'theme'),))); {tail}"
            ),
            &options,
        );
        assert_eq!(result.is_ok(), tail.is_empty(), "{result:?}");
        let value = SAVED.take().unwrap();
        assert!(format!("{:?}", value.clone()).contains("paint"));
    }
}

#[cfg(panic = "unwind")]
#[test]
fn retained_mixin_survives_callback_unwind() {
    let result = std::panic::catch_unwind(|| {
        let options = capture()
            .add_custom_fn_with_signature("fail()", |_, _| panic!("stop"))
            .unwrap();
        from_string(
            "@use 'sass:meta'; @mixin paint { color: red; }
             $x: save(meta.get-mixin('paint')); $y: fail();",
            &options,
        )
    });
    assert!(result.is_err());
    assert!(format!("{:?}", SAVED.take().unwrap()).contains("paint"));
}

#[test]
fn signature_defaults_are_evaluated_in_each_compilation() {
    let options = Options::default()
        .add_custom_fn_with_signature("echo($value: $current)", |mut args, _| {
            args.get_err(0, "value")
        })
        .unwrap();
    for color in ["red", "blue"] {
        let css = from_string(
            format!("$current: {color}; a {{ color: echo(); background: echo(); }}"),
            &options,
        )
        .unwrap();
        assert_eq!(css.matches(color).count(), 2);
    }
}
