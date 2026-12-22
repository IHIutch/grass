//! What the built-in `sass:` modules hold.

/// Members of a built-in module that behave as the built-in function of the
/// given name. Names left out are unsupported or do not exist.
pub fn builtin_function(module: &str, name: &str) -> Option<&'static str> {
    let table: &[(&str, &'static str)] = match module {
        "math" => &[
            ("div", "math.div"),
            ("round", "math.round"),
            ("abs", "math.abs"),
            ("min", "math.min"),
            ("max", "math.max"),
            ("percentage", "percentage"),
            ("ceil", "ceil"),
            ("floor", "floor"),
            ("unit", "unit"),
            ("is-unitless", "unitless"),
            ("compatible", "comparable"),
            ("random", "random"),
        ],
        "list" => &[
            ("length", "length"),
            ("nth", "nth"),
            ("set-nth", "set-nth"),
            ("append", "append"),
            ("join", "join"),
            ("zip", "zip"),
            ("index", "index"),
            ("separator", "list-separator"),
            ("is-bracketed", "is-bracketed"),
            ("slash", "list.slash"),
        ],
        "map" => &[
            ("get", "map-get"),
            ("has-key", "map-has-key"),
            ("keys", "map-keys"),
            ("values", "map-values"),
            ("merge", "map-merge"),
            ("remove", "map-remove"),
            ("set", "map.set"),
        ],
        "string" => &[
            ("unquote", "unquote"),
            ("quote", "quote"),
            ("length", "str-length"),
            ("index", "str-index"),
            ("slice", "str-slice"),
            ("insert", "str-insert"),
            ("to-upper-case", "to-upper-case"),
            ("to-lower-case", "to-lower-case"),
            ("unique-id", "unique-id"),
        ],
        "meta" => &[
            ("type-of", "type-of"),
            ("inspect", "inspect"),
            ("keywords", "keywords"),
            ("variable-exists", "variable-exists"),
            ("global-variable-exists", "global-variable-exists"),
            ("function-exists", "function-exists"),
            ("mixin-exists", "mixin-exists"),
            ("get-function", "get-function"),
            ("call", "call"),
        ],
        "color" => &[
            ("channel", "color.channel"),
            ("red", "red"),
            ("green", "green"),
            ("blue", "blue"),
            ("hue", "hue"),
            ("saturation", "saturation"),
            ("lightness", "lightness"),
            ("whiteness", "whiteness"),
            ("blackness", "blackness"),
            ("alpha", "color.alpha"),
            ("opacity", "color.alpha"),
            ("mix", "mix"),
            ("complement", "complement"),
            ("grayscale", "color.grayscale"),
            ("invert", "color.invert"),
            ("adjust", "adjust-color"),
            ("scale", "scale-color"),
            ("change", "change-color"),
            ("ie-hex-str", "ie-hex-str"),
        ],
        _ => &[],
    };
    table.iter().find(|m| m.0 == name).map(|m| m.1)
}

pub fn builtin_module(name: &str) -> Option<&'static str> {
    ["color", "list", "map", "math", "meta", "selector", "string"].into_iter().find(|m| *m == name)
}

pub fn builtin_variable(module: &str, name: &str) -> Option<f64> {
    if module != "math" {
        return None;
    }
    Some(match name {
        "pi" => std::f64::consts::PI,
        "e" => std::f64::consts::E,
        "epsilon" => f64::EPSILON,
        "max-safe-integer" => 9007199254740991.0,
        "min-safe-integer" => -9007199254740991.0,
        "max-number" => f64::MAX,
        "min-number" => 5e-324,
        _ => return None,
    })
}
