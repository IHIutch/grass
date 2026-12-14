//! Characterization tests for `CssTree::has_following_sibling`'s behavior
//! around invisible nested rules (empty rulesets, `@media`, `@supports`),
//! load-css template reuse, and `@extend`-driven visibility changes.
//!
//! Expectations are taken from `npx sass@1.101.0` (pinned ground truth),
//! never derived from grass's own output.

use std::io::Write;

#[macro_use]
mod macros;

// Many empty nested rulesets followed by many declarations in the same
// style rule -- the O(N*M) pattern this plan's cache targets. Every empty
// rule must still be dropped, and the declarations must land in a single,
// unsplit `.a` block.
test!(
    many_empty_nested_rules_then_declarations,
    "
    .a {
        .x0 {}
        .x1 {}
        .x2 {}
        color: red;
        background: blue;
        font-weight: bold;
    }
    ",
    ".a {\n  color: red;\n  background: blue;\n  font-weight: bold;\n}\n"
);
test!(
    many_empty_nested_rules_then_declarations_compressed,
    "
    .a {
        .x0 {}
        .x1 {}
        .x2 {}
        color: red;
        background: blue;
        font-weight: bold;
    }
    ",
    ".a{color:red;background:blue;font-weight:bold}",
    grass::Options::default().style(grass::OutputStyle::Compressed)
);

// Empty `@media`/`@supports` (not just empty rulesets) must not force a
// split either.
test!(
    empty_media_and_supports_then_declarations,
    "
    .a {
        @media (min-width: 1px) {}
        @supports (display: grid) {}
        color: red;
        background: blue;
    }
    ",
    ".a {\n  color: red;\n  background: blue;\n}\n"
);
test!(
    empty_media_and_supports_then_declarations_compressed,
    "
    .a {
        @media (min-width: 1px) {}
        @supports (display: grid) {}
        color: red;
        background: blue;
    }
    ",
    ".a{color:red;background:blue}",
    grass::Options::default().style(grass::OutputStyle::Compressed)
);

// A mix of invisible AND visible nested rules: the visible one must still
// force the trailing declarations into a fresh copy of `.a`, in source
// order, alongside the invisible ones being dropped entirely.
test!(
    invisible_then_visible_nested_rule_then_declarations,
    "
    .a {
        .empty1 {}
        .empty2 {}
        .visible {
            color: green;
        }
        color: red;
        background: blue;
    }
    ",
    ".a .visible {\n  color: green;\n}\n.a {\n  color: red;\n  background: blue;\n}\n"
);
test!(
    invisible_then_visible_nested_rule_then_declarations_compressed,
    "
    .a {
        .empty1 {}
        .empty2 {}
        .visible {
            color: green;
        }
        color: red;
        background: blue;
    }
    ",
    ".a .visible{color:green}.a{color:red;background:blue}",
    grass::Options::default().style(grass::OutputStyle::Compressed)
);

// A declaration both BEFORE and AFTER a nested rule in the same style
// rule. Uses a VISIBLE nested rule: an all-invisible variant of this shape
// (declaration, empty ruleset, declaration) is a separately-documented
// pre-existing mismatch versus dart-sass (grass merges the two
// declarations into one `.a` block; dart-sass keeps two), which this plan
// does not fix (out of scope -- see the executor report's NOTES). A
// visible nested rule sidesteps that gap: both sides already agree a real
// split is required, so this exercises the cache surviving a
// query-then-insert-before, mutation, query-then-insert-after sequence
// without touching the unrelated bug.
test!(
    declaration_before_and_after_a_visible_nested_rule,
    "
    .a {
        color: red;
        .visible {
            color: green;
        }
        background: blue;
    }
    ",
    ".a {\n  color: red;\n}\n.a .visible {\n  color: green;\n}\n.a {\n  background: blue;\n}\n"
);
test!(
    declaration_before_and_after_a_visible_nested_rule_compressed,
    "
    .a {
        color: red;
        .visible {
            color: green;
        }
        background: blue;
    }
    ",
    ".a{color:red}.a .visible{color:green}.a{background:blue}",
    grass::Options::default().style(grass::OutputStyle::Compressed)
);

// `@at-root` bubbles a rule all the way out; the empty siblings before it
// must still be invisible, and the at-root rule counts as a following
// sibling of `.a` for splitting purposes.
test!(
    at_root_after_empty_nested_rules,
    "
    .a {
        .empty1 {}
        .empty2 {}
        @at-root .b {
            color: green;
        }
        color: red;
    }
    ",
    ".b {\n  color: green;\n}\n\n.a {\n  color: red;\n}\n"
);
test!(
    at_root_after_empty_nested_rules_compressed,
    "
    .a {
        .empty1 {}
        .empty2 {}
        @at-root .b {
            color: green;
        }
        color: red;
    }
    ",
    ".b{color:green}.a{color:red}",
    grass::Options::default().style(grass::OutputStyle::Compressed)
);

// A placeholder ruleset with real children is conservatively treated as a
// visible following sibling from the moment it's built (it may be extended
// later), independent of when `@extend` actually runs. This must keep
// holding once `has_following_sibling` memoizes its answer.
test!(
    placeholder_with_children_forces_a_split_before_its_extend_is_seen,
    "
    .a {
        %ph {
            color: green;
        }
        color: red;
    }
    .b {
        @extend %ph;
    }
    ",
    ".a .b {\n  color: green;\n}\n.a {\n  color: red;\n}\n"
);
test!(
    placeholder_with_children_forces_a_split_before_its_extend_is_seen_compressed,
    "
    .a {
        %ph {
            color: green;
        }
        color: red;
    }
    .b {
        @extend %ph;
    }
    ",
    ".a .b{color:green}.a{color:red}",
    grass::Options::default().style(grass::OutputStyle::Compressed)
);

// `load-css` clones a template's tree into the call site; the clone must be
// treated as an ordinary tree node for following-sibling purposes, splitting
// the caller's later declaration exactly as a literal nested rule would.
#[test]
fn load_css_clone_then_declaration() {
    tempfile!(
        "performance_visibility_load_css_template.scss",
        ".tpl {\n  .empty1 {}\n  .empty2 {}\n  color: red;\n}\n"
    );
    let input = "@use \"sass:meta\";\n.a {\n  @include meta.load-css(\"performance_visibility_load_css_template\");\n  color: green;\n}\n";
    assert_eq!(
        ".a .tpl {\n  color: red;\n}\n.a {\n  color: green;\n}\n",
        &grass::from_string(input.to_string(), &grass::Options::default()).expect(input)
    );
}
#[test]
fn load_css_clone_then_declaration_compressed() {
    tempfile!(
        "performance_visibility_load_css_template_compressed.scss",
        ".tpl {\n  .empty1 {}\n  .empty2 {}\n  color: red;\n}\n"
    );
    let input = "@use \"sass:meta\";\n.a {\n  @include meta.load-css(\"performance_visibility_load_css_template_compressed\");\n  color: green;\n}\n";
    assert_eq!(
        ".a .tpl{color:red}.a{color:green}",
        &grass::from_string(
            input.to_string(),
            &grass::Options::default().style(grass::OutputStyle::Compressed)
        )
        .expect(input)
    );
}

// The SAME template loaded/cloned twice (`load-css` reuse, the actual
// module-reuse scenario this plan's scope names) from within one style
// rule, followed by a declaration. Two calls to the same template from two
// DIFFERENT top-level rules hits a separately-documented pre-existing
// blank-line mismatch versus dart-sass (grass omits a blank line dart-sass
// inserts between them) unrelated to this plan; calling it twice from
// within the SAME rule sidesteps that gap entirely -- both sides agree.
#[test]
fn load_css_same_template_reused_twice_then_declaration() {
    tempfile!(
        "performance_visibility_load_css_reused_template.scss",
        ".tpl {\n  .empty1 {}\n  .empty2 {}\n  color: red;\n}\n"
    );
    let input = "@use \"sass:meta\";\n.a {\n  @include meta.load-css(\"performance_visibility_load_css_reused_template\");\n  @include meta.load-css(\"performance_visibility_load_css_reused_template\");\n  color: green;\n}\n";
    assert_eq!(
        ".a .tpl {\n  color: red;\n}\n.a .tpl {\n  color: red;\n}\n.a {\n  color: green;\n}\n",
        &grass::from_string(input.to_string(), &grass::Options::default()).expect(input)
    );
}
#[test]
fn load_css_same_template_reused_twice_then_declaration_compressed() {
    tempfile!(
        "performance_visibility_load_css_reused_template_compressed.scss",
        ".tpl {\n  .empty1 {}\n  .empty2 {}\n  color: red;\n}\n"
    );
    let input = "@use \"sass:meta\";\n.a {\n  @include meta.load-css(\"performance_visibility_load_css_reused_template_compressed\");\n  @include meta.load-css(\"performance_visibility_load_css_reused_template_compressed\");\n  color: green;\n}\n";
    assert_eq!(
        ".a .tpl{color:red}.a .tpl{color:red}.a{color:green}",
        &grass::from_string(
            input.to_string(),
            &grass::Options::default().style(grass::OutputStyle::Compressed)
        )
        .expect(input)
    );
}
