//! Downstream-shaped compile check for public `sass_ast` constructors whose
//! internals moved to insertion-ordered maps and sets. Keeps the existing
//! `FxHashMap`/`FxHashSet` call shapes compiling.

use grass_compiler::sass_ast::{AstForwardRule, Configuration};
use rustc_hash::{FxHashMap, FxHashSet};

#[test]
fn configuration_and_forward_constructors_accept_hash_collections() {
    let mut map = grass_compiler::codemap::CodeMap::new();
    let span = map.add_file("a.scss".into(), "a".into()).span;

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
