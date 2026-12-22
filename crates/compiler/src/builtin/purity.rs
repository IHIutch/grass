//! Checks that every builtin is known to work with the function cache.
//!
//! The result of a user's function is reused unless something it depends on
//! was reported to have changed (see [`crate::evaluate::function_cache`]). So
//! a builtin that reads anything but its arguments, or does anything but
//! return a value, has to report that. Nothing in its type says whether it
//! does, so each one is listed here by someone who has read it.

use std::{collections::BTreeSet, fs, path::Path};

use super::{
    modules::{
        declare_module_color, declare_module_list, declare_module_map, declare_module_math,
        declare_module_meta, declare_module_selector, declare_module_string, Module,
    },
    GLOBAL_FUNCTIONS,
};

/// Builtins whose result and errors follow from their arguments, the compile's
/// options and whether the file is plain CSS, which is part of the cache key.
///
/// They may warn through `Visitor::emit_deprecation` or
/// `Visitor::emit_warning`, which report that themselves. `keywords` also marks
/// an argument list as used. That needs no report: a reused result was computed
/// from the very same list, which is still marked.
const PURE: &[(&str, &[&str])] = &[
    (
        "global functions",
        &[
            "abs",
            "adjust-color",
            "adjust-hue",
            "alpha",
            "append",
            "blackness",
            "blue",
            "ceil",
            "change-color",
            "color",
            "comparable",
            "complement",
            "darken",
            "desaturate",
            "fade-in",
            "fade-out",
            "feature-exists",
            "floor",
            "grayscale",
            "green",
            "hsl",
            "hsla",
            "hue",
            "hwb",
            "ie-hex-str",
            "if",
            "index",
            "inspect",
            "invert",
            "is-bracketed",
            "is-superselector",
            "join",
            "keywords",
            "lab",
            "lch",
            "length",
            "lighten",
            "lightness",
            "list-separator",
            "map-get",
            "map-has-key",
            "map-keys",
            "map-merge",
            "map-remove",
            "map-values",
            "max",
            "min",
            "mix",
            "nth",
            "oklab",
            "oklch",
            "opacify",
            "opacity",
            "percentage",
            "quote",
            "red",
            "rgb",
            "rgba",
            "round",
            "saturate",
            "saturation",
            "scale-color",
            "selector-append",
            "selector-extend",
            "selector-nest",
            "selector-parse",
            "selector-replace",
            "selector-unify",
            "set-nth",
            "simple-selectors",
            "str-index",
            "str-insert",
            "str-length",
            "str-slice",
            "to-lower-case",
            "to-upper-case",
            "transparentize",
            "type-of",
            "unit",
            "unitless",
            "unquote",
            "whiteness",
            "zip",
        ],
    ),
    (
        "sass:color functions",
        &[
            "adjust",
            "alpha",
            "blackness",
            "blue",
            "change",
            "channel",
            "color",
            "complement",
            "grayscale",
            "green",
            "hue",
            "hwb",
            "ie-hex-str",
            "invert",
            "is-in-gamut",
            "is-legacy",
            "is-missing",
            "is-powerless",
            "lab",
            "lch",
            "lightness",
            "mix",
            "oklab",
            "oklch",
            "opacity",
            "red",
            "same",
            "saturation",
            "scale",
            "space",
            "to-gamut",
            "to-space",
            "whiteness",
        ],
    ),
    (
        "sass:list functions",
        &[
            "append",
            "index",
            "is-bracketed",
            "join",
            "length",
            "nth",
            "separator",
            "set-nth",
            "slash",
            "zip",
        ],
    ),
    (
        "sass:map functions",
        &[
            "deep-merge",
            "deep-remove",
            "get",
            "has-key",
            "keys",
            "merge",
            "remove",
            "set",
            "values",
        ],
    ),
    (
        "sass:math functions",
        &[
            "abs",
            "acos",
            "asin",
            "atan",
            "atan2",
            "ceil",
            "clamp",
            "compatible",
            "cos",
            "div",
            "floor",
            "hypot",
            "is-unitless",
            "log",
            "max",
            "min",
            "percentage",
            "pow",
            "round",
            "sin",
            "sqrt",
            "tan",
            "unit",
        ],
    ),
    (
        "sass:meta functions",
        &[
            "accepts-content",
            "calc-args",
            "calc-name",
            "feature-exists",
            "inspect",
            "keywords",
            "type-of",
        ],
    ),
    (
        "sass:selector functions",
        &[
            "append",
            "extend",
            "is-superselector",
            "nest",
            "parse",
            "replace",
            "simple-selectors",
            "unify",
        ],
    ),
    (
        "sass:string functions",
        &[
            "index",
            "insert",
            "length",
            "quote",
            "slice",
            "split",
            "to-lower-case",
            "to-upper-case",
            "unquote",
        ],
    ),
];

/// Builtins that depend on or change something else, all of which is reported
/// to `visitor.env.tracker()`, and where that happens.
const REPORTS: &[(&str, &[&str], &str)] = &[
    (
        "global functions",
        &["random", "unique-id", "content-exists"],
        "an effect, as they start",
    ),
    (
        "sass:math functions",
        &["random"],
        "an effect, as it starts",
    ),
    (
        "sass:string functions",
        &["unique-id"],
        "an effect, as it starts",
    ),
    (
        "sass:meta functions",
        &[
            "content-exists",
            "get-mixin",
            "module-functions",
            "module-mixins",
            "module-variables",
        ],
        "an effect, as they start",
    ),
    ("sass:meta mixins", &["load-css"], "an effect, as it starts"),
    (
        "global functions",
        &[
            "function-exists",
            "global-variable-exists",
            "mixin-exists",
            "variable-exists",
        ],
        "a read, by the function or by the `Environment` method it calls",
    ),
    (
        "sass:meta functions",
        &[
            "function-exists",
            "global-variable-exists",
            "mixin-exists",
            "variable-exists",
        ],
        "a read, by the function or by the `Environment` method it calls",
    ),
    (
        "global functions",
        &["call", "get-function"],
        "a read, by `Environment::get_fn`; a function passed to `call` reports \
         for itself, and `call` reports host functions",
    ),
    (
        "sass:meta functions",
        &["call", "get-function"],
        "a read, by `Environment::get_fn`; a function passed to `call` reports \
         for itself, and `call` reports host functions",
    ),
    (
        "sass:meta mixins",
        &["apply"],
        "whatever the mixin does, by its own statements; it need not report \
         the content block, as no function can include a mixin",
    ),
];

const RULE: &str = "\
The compiler reuses the result of a user's function unless something it depends
on was reported to have changed. A builtin that reads evaluator state (a
variable, function or mixin, `&`, the content block, ...), returns something
else on every call or has a side effect must report that through
`visitor.env.tracker()`, or the functions that call it return outdated results.

Read the implementation. Then list the builtin in this file, under `REPORTS` if
it does any of this and reports it, or under `PURE` if it does none of it. The
module docs of crates/compiler/src/evaluate/function_cache.rs say what to report
and how. If it reports something, also add a test for that to
crates/lib/tests/function_cache.rs.";

type Builtins = BTreeSet<(String, String)>;

fn modules() -> [(&'static str, Module); 7] {
    [
        ("color", declare_module_color()),
        ("list", declare_module_list()),
        ("map", declare_module_map()),
        ("math", declare_module_math()),
        ("meta", declare_module_meta()),
        ("selector", declare_module_selector()),
        ("string", declare_module_string()),
    ]
}

fn registered() -> Builtins {
    let mut builtins: Builtins = GLOBAL_FUNCTIONS
        .keys()
        .map(|name| ("global functions".to_owned(), (*name).to_owned()))
        .collect();
    for (module, declared) in modules() {
        let scope = declared.scope();
        for (kind, names) in [
            ("functions", scope.functions.keys()),
            ("mixins", scope.mixins.keys()),
        ] {
            builtins.extend(
                names
                    .iter()
                    .map(|name| (format!("sass:{module} {kind}"), name.to_string())),
            );
        }
    }
    builtins
}

fn classified() -> Builtins {
    let lists = PURE
        .iter()
        .copied()
        .chain(REPORTS.iter().map(|(group, names, _)| (*group, *names)));
    let mut builtins = Builtins::new();
    for (group, names) in lists {
        for name in names {
            if cfg!(not(feature = "random")) && matches!(*name, "random" | "unique-id") {
                continue;
            }
            assert!(
                builtins.insert((group.to_owned(), (*name).to_owned())),
                "`{name}` ({group}) is listed twice in {}",
                file!()
            );
        }
    }
    builtins
}

fn format_names<'a>(builtins: impl Iterator<Item = &'a (String, String)>) -> String {
    builtins
        .map(|(group, name)| format!("\n  {name} ({group})"))
        .collect()
}

#[test]
fn every_builtin_is_classified() {
    let registered = registered();
    let classified = classified();

    let new = format_names(registered.difference(&classified));
    assert!(
        new.is_empty(),
        "{} doesn't list these builtins:{new}\n\n{RULE}",
        file!()
    );

    let gone = format_names(classified.difference(&registered));
    assert!(
        gone.is_empty(),
        "{} lists builtins that no longer exist:{gone}\n\n\
         Remove them from the list. If one was renamed, classify it again.\n\n{RULE}",
        file!()
    );
}

/// The other test only sees the modules it knows of.
#[test]
fn every_module_is_checked() {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/builtin/modules");
    let files: BTreeSet<String> = fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.is_dir() || path.extension().is_some_and(|extension| extension == "rs"))
        .map(|path| path.file_stem().unwrap().to_str().unwrap().to_owned())
        .filter(|name| name != "mod")
        .collect();
    let checked: BTreeSet<String> = modules()
        .iter()
        .map(|(name, _)| (*name).to_owned())
        .collect();
    assert_eq!(
        files,
        checked,
        "`modules()` in {} must return every builtin module.\n\n{RULE}",
        file!()
    );
}
