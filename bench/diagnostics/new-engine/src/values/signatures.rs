//! The parameters of the built-in functions as Dart Sass writes them in its
//! messages, and why arguments do not fit them.

use super::plural;

/// The name of a built-in function, the module that a message shows it in, and
/// how it is declared. Of several declarations, the one that fits best counts.
const SIGNATURES: &[(&str, &str, &[&str])] = &[
    ("if", "", &["if($condition, $if-true, $if-false)"]),
    ("percentage", "sass:math", &["percentage($number)"]),
    ("ceil", "sass:math", &["ceil($number)"]),
    ("floor", "sass:math", &["floor($number)"]),
    ("unit", "sass:math", &["unit($number)"]),
    ("unitless", "sass:math", &["is-unitless($number)"]),
    ("comparable", "sass:math", &["compatible($number1, $number2)"]),
    ("random", "sass:math", &["random($limit: null)"]),
    ("length", "sass:list", &["length($list)"]),
    ("nth", "sass:list", &["nth($list, $n)"]),
    ("set-nth", "sass:list", &["set-nth($list, $n, $value)"]),
    ("append", "sass:list", &["append($list, $val, $separator: auto)"]),
    ("join", "sass:list", &["join($list1, $list2, $separator: auto, $bracketed: auto)"]),
    ("zip", "sass:list", &["zip($lists...)"]),
    ("index", "sass:list", &["index($list, $value)"]),
    ("list-separator", "sass:list", &["separator($list)"]),
    ("is-bracketed", "sass:list", &["is-bracketed($list)"]),
    ("map-get", "sass:map", &["get($map, $key, $keys...)"]),
    ("map-has-key", "sass:map", &["has-key($map, $key, $keys...)"]),
    ("map-keys", "sass:map", &["keys($map)"]),
    ("map-values", "sass:map", &["values($map)"]),
    ("unquote", "sass:string", &["unquote($string)"]),
    ("quote", "sass:string", &["quote($string)"]),
    ("str-length", "sass:string", &["length($string)"]),
    ("str-index", "sass:string", &["index($string, $substring)"]),
    ("str-slice", "sass:string", &["slice($string, $start-at, $end-at: -1)"]),
    ("str-insert", "sass:string", &["insert($string, $insert, $index)"]),
    ("to-upper-case", "sass:string", &["to-upper-case($string)"]),
    ("to-lower-case", "sass:string", &["to-lower-case($string)"]),
    ("unique-id", "sass:string", &["unique-id()"]),
    ("type-of", "sass:meta", &["type-of($value)"]),
    ("inspect", "sass:meta", &["inspect($value)"]),
    ("keywords", "sass:meta", &["keywords($args)"]),
    ("variable-exists", "sass:meta", &["variable-exists($name)"]),
    ("global-variable-exists", "sass:meta", &["global-variable-exists($name, $module: null)"]),
    ("function-exists", "sass:meta", &["function-exists($name, $module: null)"]),
    ("mixin-exists", "sass:meta", &["mixin-exists($name, $module: null)"]),
    ("get-function", "sass:meta", &["get-function($name, $css: false, $module: null)"]),
    ("get-mixin", "sass:meta", &["get-mixin($name, $module: null)"]),
    ("meta.accepts-content", "sass:meta", &["accepts-content($mixin)"]),
    ("call", "sass:meta", &["call($function, $args...)"]),
    ("feature-exists", "sass:meta", &["feature-exists($feature)"]),
    ("content-exists", "sass:meta", &["content-exists()"]),
    ("module-variables", "sass:meta", &["module-variables($module)"]),
    ("module-functions", "sass:meta", &["module-functions($module)"]),
    ("module-mixins", "sass:meta", &["module-mixins($module)"]),
    ("get-module", "sass:meta", &["get-module($module)"]),
    ("load", "sass:meta", &["load($url, $with: null)"]),
    ("meta.calc-name", "sass:meta", &["calc-name($calc)"]),
    ("meta.calc-args", "sass:meta", &["calc-args($calc)"]),
    ("round", "sass:math", &["round($number)"]),
    ("abs", "sass:math", &["abs($number)"]),
    ("red", "sass:color", &["red($color)"]),
    ("green", "sass:color", &["green($color)"]),
    ("blue", "sass:color", &["blue($color)"]),
    ("hue", "sass:color", &["hue($color)"]),
    ("saturation", "sass:color", &["saturation($color)"]),
    ("lightness", "sass:color", &["lightness($color)"]),
    ("color.whiteness", "sass:color", &["whiteness($color)"]),
    ("color.blackness", "sass:color", &["blackness($color)"]),
    ("opacity", "sass:color", &["opacity($color)"]),
    ("mix", "sass:color", &["mix($color1, $color2, $weight: 50%, $method: null)"]),
    ("lighten", "sass:color", &["lighten($color, $amount)"]),
    ("darken", "sass:color", &["darken($color, $amount)"]),
    ("desaturate", "sass:color", &["desaturate($color, $amount)"]),
    ("adjust-hue", "sass:color", &["adjust-hue($color, $degrees)"]),
    ("complement", "sass:color", &["complement($color, $space: null)"]),
    ("grayscale", "sass:color", &["grayscale($color)"]),
    ("invert", "sass:color", &["invert($color, $weight: 100%, $space: null)"]),
    ("opacify", "sass:color", &["opacify($color, $amount)"]),
    ("fade-in", "sass:color", &["fade-in($color, $amount)"]),
    ("transparentize", "sass:color", &["transparentize($color, $amount)"]),
    ("fade-out", "sass:color", &["fade-out($color, $amount)"]),
    ("adjust-color", "sass:color", &["adjust($color, $kwargs...)"]),
    ("scale-color", "sass:color", &["scale($color, $kwargs...)"]),
    ("change-color", "sass:color", &["change($color, $kwargs...)"]),
    ("ie-hex-str", "sass:color", &["ie-hex-str($color)"]),
    ("list.slash", "sass:list", &["slash($elements...)"]),
    ("min", "sass:math", &["min($numbers...)"]),
    ("max", "sass:math", &["max($numbers...)"]),
    ("math.min", "sass:math", &["min($numbers...)"]),
    ("math.max", "sass:math", &["max($numbers...)"]),
    ("string.split", "sass:string", &["split($string, $separator, $limit: null)"]),
    ("math.div", "sass:math", &["div($number1, $number2)"]),
    ("math.sin", "sass:math", &["sin($number)"]),
    ("math.cos", "sass:math", &["cos($number)"]),
    ("math.tan", "sass:math", &["tan($number)"]),
    ("math.asin", "sass:math", &["asin($number)"]),
    ("math.acos", "sass:math", &["acos($number)"]),
    ("math.atan", "sass:math", &["atan($number)"]),
    ("math.sqrt", "sass:math", &["sqrt($number)"]),
    ("math.pow", "sass:math", &["pow($base, $exponent)"]),
    ("math.log", "sass:math", &["log($number, $base: null)"]),
    ("math.atan2", "sass:math", &["atan2($y, $x)"]),
    ("math.clamp", "sass:math", &["clamp($min, $number, $max)"]),
    ("math.hypot", "sass:math", &["hypot($numbers...)"]),
    ("map.deep-merge", "sass:map", &["deep-merge($map1, $map2)"]),
    ("map.deep-remove", "sass:map", &["deep-remove($map, $key, $keys...)"]),
    ("selector-parse", "sass:selector", &["parse($selector)"]),
    ("simple-selectors", "sass:selector", &["simple-selectors($selector)"]),
    ("selector-nest", "sass:selector", &["nest($selectors...)"]),
    ("selector-append", "sass:selector", &["append($selectors...)"]),
    ("is-superselector", "sass:selector", &["is-superselector($super, $sub)"]),
    ("selector-extend", "sass:selector", &["extend($selector, $extendee, $extender)"]),
    ("selector-replace", "sass:selector", &["replace($selector, $original, $replacement)"]),
    ("selector-unify", "sass:selector", &["unify($selector1, $selector2)"]),
    ("math.round", "sass:math", &["round($number)"]),
    ("math.abs", "sass:math", &["abs($number)"]),
    ("color.channel", "sass:color", &["channel($color, $channel, $space: null)"]),
    ("color.saturate", "sass:color", &["saturate($color, $amount)"]),
    ("color.adjust-hue", "sass:color", &["adjust-hue($color, $amount)"]),
    ("color.space", "sass:color", &["space($color)"]),
    ("color.to-space", "sass:color", &["to-space($color, $space)"]),
    ("color.is-legacy", "sass:color", &["is-legacy($color)"]),
    ("color.is-missing", "sass:color", &["is-missing($color, $channel)"]),
    ("color.is-in-gamut", "sass:color", &["is-in-gamut($color, $space: null)"]),
    ("color.to-gamut", "sass:color", &["to-gamut($color, $space: null, $method: null)"]),
    ("color.same", "sass:color", &["same($color1, $color2)"]),
    ("color.is-powerless", "sass:color", &["is-powerless($color, $channel, $space: null)"]),
    ("hwb", "sass:color", &["hwb($channels)"]),
    ("lab", "sass:color", &["lab($channels)"]),
    ("lch", "sass:color", &["lch($channels)"]),
    ("oklab", "sass:color", &["oklab($channels)"]),
    ("oklch", "sass:color", &["oklch($channels)"]),
    ("color", "sass:color", &["color($description)"]),
    ("map-merge", "", &["merge($map1, $map2)", "merge($map1, $args...)"]),
    ("map-remove", "", &["remove($map)", "remove($map, $key, $keys...)"]),
    ("map.set", "", &["set($map, $key, $value)", "set($map, $args...)"]),
    ("saturate", "", &["saturate($amount)", "saturate($color, $amount)"]),
    ("color.hwb", "", &["hwb($hue, $whiteness, $blackness, $alpha: 1)", "hwb($channels)"]),
    ("rgb", "", &["rgb($red, $green, $blue, $alpha)", "rgb($red, $green, $blue)", "rgb($color, $alpha)", "rgb($channels)"]),
    ("rgba", "", &["rgba($red, $green, $blue, $alpha)", "rgba($red, $green, $blue)", "rgba($color, $alpha)", "rgba($channels)"]),
    ("hsl", "", &["hsl($hue, $saturation, $lightness, $alpha)", "hsl($hue, $saturation, $lightness)", "hsl($hue, $saturation)", "hsl($channels)"]),
    ("hsla", "", &["hsla($hue, $saturation, $lightness, $alpha)", "hsla($hue, $saturation, $lightness)", "hsla($hue, $saturation)", "hsla($channels)"]),
];

/// Why the arguments of a call do not fit.
pub struct Misfit {
    pub message: String,
    /// The declaration with the module it is in, if the message shows it.
    pub declaration: Option<(&'static str, &'static str)>,
}

struct Param {
    name: &'static str,
    optional: bool,
}

/// The parameters of a declaration, and whether it takes any number more.
fn params(declaration: &'static str) -> (Vec<Param>, bool) {
    let list = &declaration[declaration.find('(').unwrap() + 1..declaration.len() - 1];
    let mut params = Vec::new();
    for param in list.split(", ").filter(|p| !p.is_empty()) {
        if param.ends_with("...") {
            return (params, true);
        }
        let name = param.split(':').next().unwrap();
        params.push(Param { name: &name[1..], optional: name != param });
    }
    (params, false)
}

/// The parameters of the form of a built-in function that takes `count`
/// arguments and others called `names`.
pub fn form(function: &str, count: usize, names: &[&str]) -> Option<Vec<&'static str>> {
    let &(_, _, declarations) = SIGNATURES.iter().find(|s| s.0 == function)?;
    declarations.iter().find_map(|declaration| {
        let (params, rest) = params(declaration);
        let fits = check(&params, rest, count, names, ("", "")).is_none();
        fits.then(|| params.iter().map(|p| p.name).collect())
    })
}

/// The message about `count` arguments where `most` are allowed.
pub fn too_many(most: usize, count: usize, by_name: bool) -> String {
    let positional = if by_name { "positional " } else { "" };
    let were = if count == 1 { "was" } else { "were" };
    format!("Only {most} {positional}{} allowed, but {count} {were} passed.", plural("argument", most))
}

/// The message about arguments that no parameter takes.
pub fn unknown_names(names: &[&str]) -> String {
    let (last, others) = names.split_last().unwrap();
    let others = others.iter().map(|n| format!("${n}")).collect::<Vec<_>>().join(", ");
    let or = if others.is_empty() { "" } else { " or " };
    format!("No {} named {others}{or}${last}.", plural("parameter", names.len()))
}

/// Why `count` arguments and others called `names` do not fit the built-in
/// function `function`. None if they do.
#[cold]
pub fn misfit(function: &str, count: usize, names: &[&str]) -> Option<Misfit> {
    if (function, count) == ("map-merge", 2) && !names.is_empty() && !names.contains(&"map1") && !names.contains(&"map2") {
        // The function itself cannot tell that there were names.
        return Some(Misfit { message: "Expected $args to contain a map.".to_owned(), declaration: None });
    }
    let &(_, module, declarations) = SIGNATURES.iter().find(|s| s.0 == function)?;
    let mut best: Option<(isize, Misfit)> = None;
    for declaration in declarations {
        let (params, rest) = params(declaration);
        let misfit = check(&params, rest, count, names, (module, declaration))?;
        let off = params.len() as isize - count as isize;
        let better = best.as_ref().is_none_or(|(least, _)| {
            off.abs() < least.abs() || off.abs() == least.abs() && off >= 0
        });
        if better {
            best = Some((off, misfit));
        }
    }
    best.map(|b| b.1)
}

/// The same after `function` ran, for names that it had no use for.
#[cold]
pub fn leftover(function: &str, count: usize, names: &[&str]) -> Option<Misfit> {
    let &(_, module, declarations) = SIGNATURES.iter().find(|s| s.0 == function)?;
    declarations.iter().find_map(|declaration| {
        let (params, rest) = params(declaration);
        check(&params, rest, count, names, ("", "")).is_none().then(|| (unknown(&params, names), declaration))
    })
    .filter(|(names, _)| !names.is_empty())
    .map(|(names, declaration)| Misfit { message: unknown_names(&names), declaration: Some((module, declaration)) })
}

/// How a mixin of `sass:meta` is declared, and why arguments do not fit it.
pub fn mixin_misfit(name: &str, count: usize, names: &[&str]) -> (&'static str, Option<Misfit>) {
    let whole = match name {
        "apply" => "apply($mixin, $args...)",
        "css" => "css($module)",
        _ => "load-css($url, $with: null)",
    };
    let (params, rest) = params(whole);
    (whole, check(&params, rest, count, names, ("sass:meta", whole)))
}

fn check(
    params: &[Param],
    rest: bool,
    count: usize,
    names: &[&str],
    declaration: (&'static str, &'static str),
) -> Option<Misfit> {
    let with = |message| Some(Misfit { message, declaration: Some(declaration) });
    for (i, param) in params.iter().enumerate() {
        let named = names.contains(&param.name);
        if i < count && named {
            let message = format!("Argument ${} was passed both by position and by name.", param.name);
            return Some(Misfit { message, declaration: None });
        }
        if i >= count && !named && !param.optional {
            return with(format!("Missing argument ${}.", param.name));
        }
    }
    if rest {
        return None;
    }
    if count > params.len() {
        return with(too_many(params.len(), count, !names.is_empty()));
    }
    let unknown = unknown(params, names);
    if unknown.is_empty() { None } else { with(unknown_names(&unknown)) }
}

/// Those of `names` that no parameter has.
fn unknown<'n>(params: &[Param], names: &[&'n str]) -> Vec<&'n str> {
    names.iter().copied().filter(|n| !params.iter().any(|p| p.name == *n)).collect()
}
