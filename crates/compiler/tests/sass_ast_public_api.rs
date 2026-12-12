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

/// A hash map has no source order, so the public constructors order entries
/// by identifier, which is what `first()` reported before #54 (#56).
#[test]
fn configuration_first_uses_identifier_order() {
    let span = span();
    let names = ["first", "second", "third", "fourth", "fifth"];
    let values: FxHashMap<_, _> = names
        .into_iter()
        .map(|name| {
            (
                name.into(),
                ConfiguredValue::explicit(Value::Null, span, None),
            )
        })
        .collect();

    let first = Configuration::explicit(values, span)
        .first()
        .unwrap()
        .node
        .to_string();
    assert_eq!(first, "first");
}
