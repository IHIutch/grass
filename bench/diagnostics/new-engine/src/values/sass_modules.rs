//! What the built-in `sass:` modules hold.

use super::{unsupported, R};

/// The built-in modules with the names of their functions, each with that of
/// the built-in function it behaves as. No name: not implemented.
const MODULES: [(&str, &[(&str, &str)]); 7] = [
    (
        "color",
        &[
            ("red", "red"),
            ("green", "green"),
            ("blue", "blue"),
            ("mix", "mix"),
            ("invert", "invert"),
            ("hue", "hue"),
            ("saturation", "saturation"),
            ("lightness", "lightness"),
            ("adjust-hue", "color.adjust-hue"),
            ("lighten", "lighten"),
            ("darken", "darken"),
            ("saturate", "color.saturate"),
            ("desaturate", "desaturate"),
            ("grayscale", "grayscale"),
            ("hwb", "color.hwb"),
            ("whiteness", "color.whiteness"),
            ("blackness", "color.blackness"),
            ("opacify", "opacify"),
            ("fade-in", "fade-in"),
            ("transparentize", "transparentize"),
            ("fade-out", "fade-out"),
            ("alpha", "alpha"),
            ("opacity", "opacity"),
            ("space", "color.space"),
            ("to-space", "color.to-space"),
            ("is-legacy", "color.is-legacy"),
            ("is-missing", "color.is-missing"),
            ("is-in-gamut", "color.is-in-gamut"),
            ("to-gamut", "color.to-gamut"),
            ("channel", "color.channel"),
            ("same", "color.same"),
            ("is-powerless", "color.is-powerless"),
            ("complement", "complement"),
            ("adjust", "adjust-color"),
            ("scale", "scale-color"),
            ("change", "change-color"),
            ("ie-hex-str", "ie-hex-str"),
        ],
    ),
    (
        "list",
        &[
            ("length", "length"),
            ("nth", "nth"),
            ("set-nth", "set-nth"),
            ("join", "join"),
            ("append", "append"),
            ("zip", "zip"),
            ("index", "index"),
            ("is-bracketed", "is-bracketed"),
            ("separator", "list-separator"),
            ("slash", "list.slash"),
        ],
    ),
    (
        "map",
        &[
            ("get", "map-get"),
            ("set", "map.set"),
            ("merge", "map-merge"),
            ("remove", "map-remove"),
            ("keys", "map-keys"),
            ("values", "map-values"),
            ("has-key", "map-has-key"),
            ("deep-merge", "map.deep-merge"),
            ("deep-remove", "map.deep-remove"),
        ],
    ),
    (
        "math",
        &[
            ("abs", "math.abs"),
            ("acos", "math.acos"),
            ("asin", "math.asin"),
            ("atan", "math.atan"),
            ("atan2", "math.atan2"),
            ("ceil", "ceil"),
            ("clamp", "math.clamp"),
            ("cos", "math.cos"),
            ("compatible", "comparable"),
            ("floor", "floor"),
            ("hypot", "math.hypot"),
            ("is-unitless", "unitless"),
            ("log", "math.log"),
            ("max", "math.max"),
            ("min", "math.min"),
            ("percentage", "percentage"),
            ("pow", "math.pow"),
            ("random", "random"),
            ("round", "math.round"),
            ("sin", "math.sin"),
            ("sqrt", "math.sqrt"),
            ("tan", "math.tan"),
            ("unit", "unit"),
            ("div", "math.div"),
        ],
    ),
    (
        "meta",
        &[
            ("feature-exists", "feature-exists"),
            ("inspect", "inspect"),
            ("type-of", "type-of"),
            ("keywords", "keywords"),
            ("calc-name", "meta.calc-name"),
            ("calc-args", "meta.calc-args"),
            ("accepts-content", "meta.accepts-content"),
            ("global-variable-exists", "global-variable-exists"),
            ("variable-exists", "variable-exists"),
            ("function-exists", "function-exists"),
            ("mixin-exists", "mixin-exists"),
            ("content-exists", "content-exists"),
            ("module-variables", "module-variables"),
            ("module-functions", "module-functions"),
            ("module-mixins", "module-mixins"),
            ("get-function", "get-function"),
            ("get-mixin", "get-mixin"),
            ("get-module", "get-module"),
            ("load", "load"),
            ("call", "call"),
        ],
    ),
    (
        "selector",
        &[
            ("is-superselector", "is-superselector"),
            ("simple-selectors", "simple-selectors"),
            ("parse", "selector-parse"),
            ("nest", "selector-nest"),
            ("append", "selector-append"),
            ("extend", "selector-extend"),
            ("replace", "selector-replace"),
            ("unify", "selector-unify"),
        ],
    ),
    (
        "string",
        &[
            ("unquote", "unquote"),
            ("quote", "quote"),
            ("to-upper-case", "to-upper-case"),
            ("to-lower-case", "to-lower-case"),
            ("length", "str-length"),
            ("insert", "str-insert"),
            ("index", "str-index"),
            ("slice", "str-slice"),
            ("unique-id", "unique-id"),
            ("split", "string.split"),
        ],
    ),
];

/// A function of a built-in module: its place in `MODULES`.
pub fn builtin_function(module: &str, name: &str) -> Option<u32> {
    let m = MODULES.iter().position(|m| m.0 == module)?;
    let at = MODULES[m].1.iter().position(|f| f.0 == name)?;
    Some((m << 8 | at) as u32)
}

/// The function of a built-in module that is the same as this global one: the
/// module and its name there.
pub fn member_like(global: &str) -> Option<(&'static str, &'static str)> {
    let name = |m: &&(&'static str, &'static [(&'static str, &'static str)])| m.1.iter().find(|f| f.1 == global);
    let module = MODULES.iter().find(|m| name(m).is_some())?;
    name(&module).map(|f| (module.0, f.0))
}

/// Its name in the module.
pub fn member_name(function: u32) -> &'static str {
    MODULES[function as usize >> 8].1[function as usize & 0xff].0
}

/// The built-in function it behaves as, unless that is not implemented.
pub fn behaves_as(function: u32) -> R<&'static str> {
    let (module, functions) = MODULES[function as usize >> 8];
    match functions[function as usize & 0xff] {
        (name, "") => unsupported(format!("{module}.{name}()")),
        (_, target) => Ok(target),
    }
}

const MIXINS: [&str; 3] = ["css", "load-css", "apply"];

/// The number of a mixin of a built-in module.
pub fn builtin_mixin(module: &str, name: &str) -> Option<u32> {
    MIXINS.iter().position(|m| module == "meta" && *m == name).map(|i| i as u32)
}

pub fn builtin_mixin_name(mixin: u32) -> &'static str {
    MIXINS[mixin as usize]
}

pub fn builtin_module(name: &str) -> Option<&'static str> {
    MODULES.iter().map(|m| m.0).find(|m| *m == name)
}

/// The number of a built-in module, and the module of a number.
pub fn module_number(name: &str) -> u32 {
    MODULES.iter().position(|m| m.0 == name).expect("it is built in") as u32
}

pub fn module_called(number: u32) -> &'static str {
    MODULES[number as usize].0
}

/// Everything in a built-in module with its number.
pub fn builtin_functions(module: &'static str) -> impl Iterator<Item = (&'static str, u32)> {
    let m = module_number(module);
    MODULES[m as usize].1.iter().enumerate().map(move |(i, f)| (f.0, m << 8 | i as u32))
}

pub fn builtin_mixins(module: &'static str) -> impl Iterator<Item = (&'static str, u32)> {
    MIXINS.iter().zip(0..).filter(move |_| module == "meta").map(|(name, i)| (*name, i))
}

/// The variables of `sass:math`. No other module has any.
const VARIABLES: [(&str, f64); 7] = [
    ("pi", std::f64::consts::PI),
    ("e", std::f64::consts::E),
    ("epsilon", f64::EPSILON),
    ("max-safe-integer", 9007199254740991.0),
    ("min-safe-integer", -9007199254740991.0),
    ("max-number", f64::MAX),
    ("min-number", 5e-324),
];

pub fn builtin_variables(module: &str) -> impl Iterator<Item = &'static str> {
    let all: &[(&str, f64)] = if module == "math" { &VARIABLES } else { &[] };
    all.iter().map(|v| v.0)
}

pub fn builtin_variable(module: &str, name: &str) -> Option<f64> {
    VARIABLES.iter().find(|v| module == "math" && v.0 == name).map(|v| v.1)
}
