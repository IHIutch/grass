//! Downstream-shaped checks for public `sass_ast` constructors whose
//! internals moved to insertion-ordered maps and sets. Keeps the existing
//! `FxHashMap`/`FxHashSet` call shapes compiling and behaving as before.

use grass_compiler::{
    codemap::{CodeMap, Span},
    sass_ast::{AstForwardRule, Configuration, ConfiguredValue},
    sass_value::Value,
};
use rustc_hash::{FxHashMap, FxHashSet};

fn span() -> Span {
    let mut map = CodeMap::new();
    map.add_file("a.scss".into(), "a".into()).span
}

#[test]
fn configuration_and_forward_constructors_accept_hash_collections() {
    let span = span();

    assert!(Configuration::implicit(FxHashMap::default()).is_empty());
    assert!(Configuration::explicit(FxHashMap::default(), span).is_empty());

    let rule = AstForwardRule::show(
        std::path::Path::new("x"),
        FxHashSet::default(),
        FxHashSet::default(),
        None,
        &[],
        span,
    );
    assert!(rule.shown_variables.is_some_and(|set| set.is_empty()));
}

/// `show` takes concrete sets, so `Default::default()` arguments infer (#55).
#[test]
fn forward_show_infers_default_sets() {
    let rule = AstForwardRule::show(
        std::path::Path::new("x"),
        Default::default(),
        Default::default(),
        None,
        &[],
        span(),
    );
    assert!(rule
        .shown_mixins_and_functions
        .is_some_and(|set| set.is_empty()));
}

/// `show` keeps a typed hash set's iteration order, as before the shown sets
/// became ordered.
#[test]
fn forward_show_keeps_hash_set_iteration_order() {
    let names: FxHashSet<_> = ["first", "second", "third", "fourth", "fifth"]
        .into_iter()
        .map(Into::into)
        .collect();
    let expected: Vec<_> = names.iter().copied().collect();

    let rule = AstForwardRule::show(
        std::path::Path::new("x"),
        FxHashSet::default(),
        names,
        None,
        &[],
        span(),
    );
    let shown: Vec<_> = rule.shown_variables.unwrap().into_iter().collect();
    assert_eq!(shown, expected);
}

/// A hash map has no source order, so both public constructors order entries
/// by identifier (interning order), which is what `first()` reported before
/// #54 (#56). The names are interned in non-alphabetical order so alphabetical
/// sorting would fail.
#[test]
fn configuration_first_uses_identifier_order() {
    let span = span();
    // Intern in this order before anything else can.
    let names: Vec<_> = [
        "api-order-zebra",
        "api-order-apple",
        "api-order-mango",
        "api-order-kiwi",
        "api-order-banana",
    ]
    .into_iter()
    .map(Into::into)
    .collect();
    let values = || -> FxHashMap<_, _> {
        names
            .iter()
            .map(|&name| (name, ConfiguredValue::explicit(Value::Null, span, None)))
            .collect()
    };

    let explicit = Configuration::explicit(values(), span).first().unwrap();
    assert_eq!(explicit.node, names[0]);

    let implicit = Configuration::implicit(values()).first().unwrap();
    assert_eq!(implicit.node, names[0]);
}

#[test]
fn interpolation_builder_accepts_and_returns_vec() {
    use grass_compiler::sass_ast::{InterpolationBuilder, InterpolationPartBuilder};
    let mut builder = InterpolationBuilder {
        contents: vec![InterpolationPartBuilder::String("a".into())],
    };
    builder.add_char('b');
    assert_eq!(builder.as_plain(), Some("ab"));
    let _: Vec<_> = builder.contents;
}

#[test]
fn interpolation_accessors_accept_any_receiver_lifetime() {
    use grass_compiler::sass_ast::InterpolationBuilder;
    type Builder = InterpolationBuilder<'static>;
    let _: for<'b> fn(&'b Builder) -> Option<&'b str> = Builder::as_plain;
    let _: for<'b> fn(&'b Builder) -> &'b str = Builder::initial_plain;
    let _: for<'b> fn(&'b Builder) -> &'b str = Builder::trailing_string;
    let _: for<'b> fn(&'b mut Builder) -> &'b mut String = Builder::trailing_string_mut;
}

#[test]
fn interpolation_storage_does_not_leak_into_glob_imports() {
    mod downstream {
        pub struct PartsBuilder;
    }
    use downstream::*;
    use grass_compiler::sass_ast::*;

    let _ = PartsBuilder;
    let _ = InterpolationBuilder::new();
}
