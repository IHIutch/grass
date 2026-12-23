//! Built-in functions. Every name Sass defines is listed, so an
//! unimplemented one is an error rather than plain CSS.

use std::hash::{BuildHasher, Hasher, RandomState};

use super::base::*;
use super::calc::CalcKind;
use super::color::*;
use super::number::*;
use super::ops::*;
use super::value::*;
use colors::Update;
use legacy_colors::filter;

mod colors;
mod legacy_colors;

pub type F = for<'a> fn(&mut Values<'a>, &[V]) -> R<V>;

/// Questions about the program, which these functions cannot answer.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Ask {
    /// A global one.
    Variable,
    LocalVariable,
    Function,
    Mixin,
    GetFunction,
    GetMixin,
    /// Whether a mixin has `@content`.
    AcceptsContent,
    ContentExists,
    /// The members of a module.
    Variables,
    Functions,
    Mixins,
    GetModule,
    Load,
    /// Something about selectors.
    Selectors(OfSelectors),
}

/// A function of `sass:selector`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum OfSelectors {
    Parse,
    Simple,
    Nest,
    Append,
    IsSuper,
    Extend,
    Replace,
    Unify,
}

/// How a built-in function gets its result.
#[derive(Clone, Copy)]
pub enum Does {
    /// Not implemented.
    Nothing,
    Compute(F),
    /// The same, with another result each time.
    Vary(F),
    Ask(Ask),
}

pub struct Builtin {
    pub name: &'static str,
    pub params: &'static [&'static str],
    /// Parameters that must be given.
    pub min: usize,
    /// Takes any number of further arguments.
    pub rest: bool,
    /// Takes any arguments after its parameters by name. It gets the name of
    /// each before its value.
    pub keywords: bool,
    pub calc: Option<CalcKind>,
    pub does: Does,
}

const fn f(name: &'static str, params: &'static [&'static str], min: usize, f: F) -> Builtin {
    Builtin { name, params, min, rest: false, keywords: false, calc: None, does: Does::Compute(f) }
}
const fn rest(name: &'static str, params: &'static [&'static str], min: usize, f: F) -> Builtin {
    Builtin { name, params, min, rest: true, keywords: false, calc: None, does: Does::Compute(f) }
}
const fn keywords(name: &'static str, params: &'static [&'static str], f: F) -> Builtin {
    Builtin { keywords: true, ..self::f(name, params, params.len(), f) }
}
const fn calc(name: &'static str, kind: CalcKind, f: Option<F>) -> Builtin {
    let does = match f {
        Some(f) => Does::Compute(f),
        None => Does::Nothing,
    };
    Builtin { name, params: &[], min: 1, rest: true, keywords: false, calc: Some(kind), does }
}
const fn ask(name: &'static str, params: &'static [&'static str], ask: Ask) -> Builtin {
    Builtin { name, params, min: 1, rest: false, keywords: false, calc: None, does: Does::Ask(ask) }
}
/// Without parameters, it takes any number of arguments.
const fn selectors(name: &'static str, params: &'static [&'static str], of: OfSelectors) -> Builtin {
    Builtin { min: params.len(), rest: params.is_empty(), ..ask(name, params, Ask::Selectors(of)) }
}
const fn no(name: &'static str) -> Builtin {
    Builtin { name, params: &[], min: 0, rest: true, keywords: false, calc: None, does: Does::Nothing }
}

const COLOR: &[&str] = &["color"];
const CHANNELS: &[&str] = &["channels"];
const AMOUNT: &[&str] = &["color", "amount"];
const NUMBER: &[&str] = &["number"];
const MAP_KEY: &[&str] = &["map", "key"];
const STRING: &[&str] = &["string"];
const MODULE: &[&str] = &["module"];

pub static BUILTINS: &[Builtin] = &[
    // Calculations.
    calc("calc", CalcKind::Calc, None),
    calc("clamp", CalcKind::Clamp, None),
    calc("min", CalcKind::Min, Some(|e, a| extreme(e, a, true))),
    calc("max", CalcKind::Max, Some(|e, a| extreme(e, a, false))),
    calc("round", CalcKind::Round, Some(|e, a| rounding(e, a, |n| whole_number(n, "round", f64::round)))),
    calc(
        "abs",
        CalcKind::Abs,
        Some(|e, a| {
            match a[0].k() {
                K::Num(PERCENT, _) if a.len() == 1 => e.say_abs_percent(a[0]),
                K::Num(..) if a.len() == 1 => e.say_global("math", "abs"),
                _ => {}
            }
            rounding(e, a, |n| Ok(n.abs()))
        }),
    ),
    calc("hypot", CalcKind::Hypot, None),
    calc("sin", CalcKind::Sin, None),
    calc("cos", CalcKind::Cos, None),
    calc("tan", CalcKind::Tan, None),
    calc("asin", CalcKind::Asin, None),
    calc("acos", CalcKind::Acos, None),
    calc("atan", CalcKind::Atan, None),
    calc("atan2", CalcKind::Atan2, None),
    calc("sqrt", CalcKind::Sqrt, None),
    calc("exp", CalcKind::Exp, None),
    calc("sign", CalcKind::Sign, None),
    calc("mod", CalcKind::Mod, None),
    calc("rem", CalcKind::Rem, None),
    calc("pow", CalcKind::Pow, None),
    calc("log", CalcKind::Log, None),
    calc("calc-size", CalcKind::CalcSize, None),
    // Numbers.
    f("percentage", NUMBER, 1, |e, a| {
        let (u, n) = e.number(a[0], "$number: ")?;
        if u != 0 {
            return error(format!("$number: Expected {} to have no units.", e.show(a[0])));
        }
        Ok(V::Num(PERCENT, n * 100.0))
    }),
    f("ceil", NUMBER, 1, |e, a| rounding(e, a, |n| whole_number(n, "ceil", f64::ceil))),
    f("floor", NUMBER, 1, |e, a| rounding(e, a, |n| whole_number(n, "floor", f64::floor))),
    f("unit", NUMBER, 1, |e, a| {
        let (u, _) = e.number(a[0], "$number: ")?;
        let text = e.unit_string(u);
        Ok(e.str(true, &text))
    }),
    f("unitless", NUMBER, 1, |e, a| Ok(V::Bool(e.number(a[0], "$number: ")?.0 == 0))),
    f("comparable", &["number1", "number2"], 2, |e, a| {
        let (u, _) = e.number(a[0], "$number1: ")?;
        let (w, _) = e.number(a[1], "$number2: ")?;
        Ok(V::Bool(e.unit_compatible(u, w)))
    }),
    Builtin { does: Does::Vary(random), ..f("random", &["limit"], 0, random) },
    // Lists.
    f("length", &["list"], 1, |e, a| Ok(V::Num(0, f64::from(length(e, a[0]))))),
    f("nth", &["list", "n"], 2, |e, a| {
        let len = length(e, a[0]);
        let i = list_index(e, a[1], len)?;
        if let K::Map(m) = a[0].k() {
            let entry = e.map_at(m).entries()[i];
            return Ok(e.list(&[entry.key, entry.value], Sep::Space, false));
        }
        let list = e.as_list(a[0]);
        Ok(list.items()[i])
    }),
    f("set-nth", &["list", "n", "value"], 3, |e, a| {
        let len = length(e, a[0]);
        let i = list_index(e, a[1], len)?;
        let list = e.as_list(a[0]);
        let mut items = list.items().to_vec();
        items[i] = a[2];
        Ok(e.list(&items, list.sep, list.brackets))
    }),
    f("append", &["list", "val", "separator"], 2, |e, a| {
        let list = e.as_list(a[0]);
        let auto = if list.sep == Sep::Undecided { Sep::Space } else { list.sep };
        let sep = separator(e, a[2], auto)?;
        Ok(e.list_push(list, a[1], sep))
    }),
    f("join", &["list1", "list2", "separator", "bracketed"], 2, |e, a| {
        let (x, y) = (e.as_list(a[0]), e.as_list(a[1]));
        let auto = match (x.sep, y.sep) {
            (Sep::Undecided, Sep::Undecided) => Sep::Space,
            (Sep::Undecided, s) | (s, _) => s,
        };
        let sep = separator(e, a[2], auto)?;
        let brackets = match a[3].k() {
            K::Undef => x.brackets,
            K::Str(_, id) if e.text(id) == "auto" => x.brackets,
            _ => truthy(a[3]),
        };
        let items = [x.items(), y.items()].concat();
        Ok(e.list(&items, sep, brackets))
    }),
    rest("zip", &[], 0, |e, a| {
        let lists: Vec<List> = a.iter().map(|&v| e.as_list(v)).collect();
        let n = lists.iter().map(|l| l.len).min().unwrap_or(0);
        let mut rows = Vec::with_capacity(n as usize);
        for i in 0..n as usize {
            let row: Vec<V> = lists.iter().map(|l| l.items()[i]).collect();
            rows.push(e.list(&row, Sep::Space, false));
        }
        Ok(e.list(&rows, Sep::Comma, false))
    }),
    f("index", &["list", "value"], 2, |e, a| {
        let list = e.as_list(a[0]);
        let at = list.items().iter().position(|&v| e.eq(v, a[1]));
        Ok(at.map_or(V::Null, |i| V::Num(0, (i + 1) as f64)))
    }),
    f("list-separator", &["list"], 1, |e, a| {
        let name = match e.as_list(a[0]).sep {
            Sep::Comma => "comma",
            Sep::Slash => "slash",
            _ => "space",
        };
        Ok(e.str(false, name))
    }),
    f("is-bracketed", &["list"], 1, |e, a| Ok(V::Bool(e.as_list(a[0]).brackets))),
    // Maps.
    rest("map-get", MAP_KEY, 2, |e, a| Ok(map_path(e, a)?.unwrap_or(V::Null))),
    rest("map-has-key", MAP_KEY, 2, |e, a| Ok(V::Bool(map_path(e, a)?.is_some()))),
    f("map-keys", &["map"], 1, |e, a| {
        let keys: Vec<V> = the_map(e, a[0], "map")?.entries().iter().map(|e| e.key).collect();
        Ok(e.list(&keys, Sep::Comma, false))
    }),
    f("map-values", &["map"], 1, |e, a| {
        let values: Vec<V> = the_map(e, a[0], "map")?.entries().iter().map(|e| e.value).collect();
        Ok(e.list(&values, Sep::Comma, false))
    }),
    rest("map-merge", &["map1"], 1, |e, a| {
        let first = the_map(e, a[0], "map1")?;
        if a.len() == 1 {
            return error("Expected $args to contain a key.");
        }
        let last = the_map(e, a[a.len() - 1], "map2")?;
        if a.len() == 2 {
            return Ok(e.map_merge(first, last.entries()));
        }
        merge_at(e, first, &a[1..a.len() - 1], last)
    }),
    f("map.deep-merge", &["map1", "map2"], 2, |e, a| {
        let first = the_map(e, a[0], "map1")?;
        let last = the_map(e, a[1], "map2")?;
        Ok(deep_merge(e, first, last))
    }),
    rest("map.deep-remove", &["map", "key"], 2, |e, a| {
        let map = the_map(e, a[0], "map")?;
        Ok(deep_remove(e, map, &a[1..]))
    }),
    rest("map-remove", &["map"], 1, |e, a| {
        let map = the_map(e, a[0], "map")?;
        let kept: Vec<MapEntry> =
            map.entries().iter().filter(|m| !a[1..].iter().any(|&k| e.eq(m.key, k))).copied().collect();
        Ok(e.map(&kept))
    }),
    // Strings.
    f("unquote", STRING, 1, |e, a| Ok(V::Str(false, string(e, a[0], "string")?.1))),
    f("quote", STRING, 1, |e, a| Ok(V::Str(true, string(e, a[0], "string")?.1))),
    f("str-length", STRING, 1, |e, a| {
        let (_, id) = string(e, a[0], "string")?;
        Ok(V::Num(0, e.text(id).chars().count() as f64))
    }),
    f("str-index", &["string", "substring"], 2, |e, a| {
        let s = e.text(string(e, a[0], "string")?.1);
        let sub = e.text(string(e, a[1], "substring")?.1);
        let before = |i: usize| if s.is_ascii() { i } else { s[..i].chars().count() };
        Ok(s.find(sub).map_or(V::Null, |i| V::Num(0, (before(i) + 1) as f64)))
    }),
    f("string.split", &["string", "separator", "limit"], 2, |e, a| {
        let (quoted, id) = string(e, a[0], "string")?;
        let separator = e.text(string(e, a[1], "separator")?.1);
        let limit = if a[2].is_unset() { i64::MAX } else { any_integer(e, a[2], "limit")? };
        if limit < 1 {
            return error(format!("$limit: Must be 1 or greater, was {limit}."));
        }
        let text = e.text(id);
        let parts: Vec<V> = if separator.is_empty() {
            text.char_indices().map(|(i, c)| e.str(quoted, &text[i..i + c.len_utf8()])).collect()
        } else if text.is_empty() {
            Vec::new()
        } else {
            text.splitn(limit as usize + 1, separator).map(|part| e.str(quoted, part)).collect()
        };
        Ok(e.list(&parts, Sep::Comma, true))
    }),
    f("str-slice", &["string", "start-at", "end-at"], 2, |e, a| {
        let (quoted, id) = string(e, a[0], "string")?;
        let s = e.text(id);
        let ascii = s.is_ascii();
        let len = if ascii { s.len() } else { s.chars().count() } as i64;
        let start = integer(e, a[1], "start-at")?;
        let mut end = if a[2].is_undef() { -1 } else { integer(e, a[2], "end-at")? };
        let start = match start {
            0 => 1,
            n if n > 0 => n.min(len + 1),
            n => (n + len + 1).max(1),
        };
        if end < 0 {
            end += len + 1;
        }
        let end = end.max(0).min(len + 1);
        if start > end || start > len {
            return Ok(V::Str(quoted, 0));
        }
        if ascii {
            return Ok(e.str(quoted, &s[start as usize - 1..(end as usize).min(s.len())]));
        }
        let at = |n: i64| s.char_indices().nth(n as usize).map_or(s.len(), |c| c.0);
        Ok(e.str(quoted, &s[at(start - 1)..at(end)]))
    }),
    f("str-insert", &["string", "insert", "index"], 3, |e, a| {
        let (quoted, id) = string(e, a[0], "string")?;
        let (_, insert) = string(e, a[1], "insert")?;
        let index = integer(e, a[2], "index")?;
        let s = e.text(id);
        let len = s.chars().count() as i64;
        let at = match index {
            0 => 0,
            n if n > 0 => (n - 1).min(len),
            n => (len + n + 1).max(0),
        };
        let at = s.char_indices().nth(at as usize).map_or(s.len(), |c| c.0);
        let text = format!("{}{}{}", &s[..at], e.text(insert), &s[at..]);
        Ok(e.str(quoted, &text))
    }),
    f("to-upper-case", STRING, 1, |e, a| {
        let (quoted, id) = string(e, a[0], "string")?;
        let text = e.text(id).to_ascii_uppercase();
        Ok(e.str(quoted, &text))
    }),
    f("to-lower-case", STRING, 1, |e, a| {
        let (quoted, id) = string(e, a[0], "string")?;
        let text = e.text(id).to_ascii_lowercase();
        Ok(e.str(quoted, &text))
    }),
    Builtin { does: Does::Vary(unique_id), ..f("unique-id", &[], 0, unique_id) },
    // Introspection.
    f("type-of", &["value"], 1, |e, a| Ok(V::Str(false, e.type_name(a[0])))),
    f("inspect", &["value"], 1, |e, a| {
        let mut out = Vec::new();
        e.write(&mut out, a[0], Form::Inspect, true)?;
        let text = String::from_utf8(out).unwrap();
        Ok(e.str(false, &text))
    }),
    f("keywords", &["args"], 1, |e, a| match a[0].k() {
        K::List(l) if e.list_at(l).is_args() => {
            let k = e.list_at(l).keywords;
            e.keywords_read.push(k);
            Ok(if k == NO_KEYWORDS { e.map(&[]) } else { V::Map(k) })
        }
        _ => error(format!("$args: {} is not an argument list.", e.show(a[0]))),
    }),
    ask("variable-exists", &["name"], Ask::LocalVariable),
    ask("global-variable-exists", &["name", "module"], Ask::Variable),
    ask("function-exists", &["name", "module"], Ask::Function),
    ask("mixin-exists", &["name", "module"], Ask::Mixin),
    ask("get-function", &["name", "css", "module"], Ask::GetFunction),
    // The engine calls the other one.
    no("call"),
    f("feature-exists", &["feature"], 1, |e, a| {
        e.say_feature_exists();
        let feature = e.text(string(e, a[0], "feature")?.1);
        Ok(V::Bool(matches!(
            feature,
            "global-variable-shadowing"
                | "extend-selector-pseudoclass"
                | "units-level-3"
                | "at-error"
                | "custom-property"
        )))
    }),
    Builtin { min: 0, ..ask("content-exists", &[], Ask::ContentExists) },
    ask("module-variables", MODULE, Ask::Variables),
    ask("module-functions", MODULE, Ask::Functions),
    ask("module-mixins", MODULE, Ask::Mixins),
    ask("get-module", MODULE, Ask::GetModule),
    ask("load", &["url", "with"], Ask::Load),
    ask("get-mixin", &["name", "module"], Ask::GetMixin),
    // The parser handles its calls. This is for `call()`.
    f("if", &["condition", "if-true", "if-false"], 3, |_, a| Ok(a[if truthy(a[0]) { 1 } else { 2 }])),
    // Selectors.
    selectors("is-superselector", &["super", "sub"], OfSelectors::IsSuper),
    selectors("simple-selectors", &["selector"], OfSelectors::Simple),
    selectors("selector-parse", &["selector"], OfSelectors::Parse),
    selectors("selector-nest", &[], OfSelectors::Nest),
    selectors("selector-append", &[], OfSelectors::Append),
    selectors("selector-extend", &["selector", "extendee", "extender"], OfSelectors::Extend),
    selectors("selector-replace", &["selector", "original", "replacement"], OfSelectors::Replace),
    selectors("selector-unify", &["selector1", "selector2"], OfSelectors::Unify),
    // Colors.
    f("rgb", &["red", "green", "blue", "alpha"], 1, |e, a| colors::legacy(e, a, "rgb", Space::Rgb)),
    f("rgba", &["red", "green", "blue", "alpha"], 1, |e, a| colors::legacy(e, a, "rgba", Space::Rgb)),
    f("hsl", &["hue", "saturation", "lightness", "alpha"], 1, |e, a| colors::legacy(e, a, "hsl", Space::Hsl)),
    f("hsla", &["hue", "saturation", "lightness", "alpha"], 1, |e, a| colors::legacy(e, a, "hsla", Space::Hsl)),
    f("hwb", CHANNELS, 1, |e, a| colors::parse(e, "hwb", a[0], Some(Space::Hwb), "channels")),
    f("lab", CHANNELS, 1, |e, a| colors::parse(e, "lab", a[0], Some(Space::Lab), "channels")),
    f("lch", CHANNELS, 1, |e, a| colors::parse(e, "lch", a[0], Some(Space::Lch), "channels")),
    f("oklab", CHANNELS, 1, |e, a| colors::parse(e, "oklab", a[0], Some(Space::Oklab), "channels")),
    f("oklch", CHANNELS, 1, |e, a| colors::parse(e, "oklch", a[0], Some(Space::Oklch), "channels")),
    f("color", &["description"], 1, |e, a| colors::parse(e, "color", a[0], None, "description")),
    f("mix", &["color1", "color2", "weight", "method"], 2, colors::mix),
    f("complement", &["color", "space"], 1, colors::complement),
    f("grayscale", COLOR, 1, colors::grayscale),
    f("invert", &["color", "weight", "space"], 1, colors::invert),
    keywords("adjust-color", COLOR, |e, a| colors::update(e, a, Update::Adjust)),
    keywords("scale-color", COLOR, |e, a| colors::update(e, a, Update::Scale)),
    keywords("change-color", COLOR, |e, a| colors::update(e, a, Update::Change)),
    f("ie-hex-str", COLOR, 1, colors::ie_hex_str),
    // Colors, the old way.
    f("red", COLOR, 1, |e, a| legacy_colors::channel(e, a, Space::Rgb, 0)),
    f("green", COLOR, 1, |e, a| legacy_colors::channel(e, a, Space::Rgb, 1)),
    f("blue", COLOR, 1, |e, a| legacy_colors::channel(e, a, Space::Rgb, 2)),
    f("hue", COLOR, 1, |e, a| legacy_colors::channel(e, a, Space::Hsl, 0)),
    f("saturation", COLOR, 1, |e, a| legacy_colors::channel(e, a, Space::Hsl, 1)),
    f("lightness", COLOR, 1, |e, a| legacy_colors::channel(e, a, Space::Hsl, 2)),
    f("color.whiteness", COLOR, 1, |e, a| legacy_colors::channel(e, a, Space::Hwb, 1)),
    f("color.blackness", COLOR, 1, |e, a| legacy_colors::channel(e, a, Space::Hwb, 2)),
    rest("alpha", COLOR, 0, legacy_colors::alpha),
    f("opacity", COLOR, 1, legacy_colors::opacity),
    f("lighten", AMOUNT, 2, |e, a| legacy_colors::shift(e, a, 2, 1.0, "lighten")),
    f("darken", AMOUNT, 2, |e, a| legacy_colors::shift(e, a, 2, -1.0, "darken")),
    f("saturate", AMOUNT, 1, legacy_colors::saturate),
    f("desaturate", AMOUNT, 2, |e, a| legacy_colors::shift(e, a, 1, -1.0, "desaturate")),
    f("adjust-hue", &["color", "degrees"], 2, legacy_colors::adjust_hue),
    f("opacify", AMOUNT, 2, |e, a| legacy_colors::fade(e, a, 1.0, "opacify")),
    f("fade-in", AMOUNT, 2, |e, a| legacy_colors::fade(e, a, 1.0, "fade-in")),
    f("transparentize", AMOUNT, 2, |e, a| legacy_colors::fade(e, a, -1.0, "transparentize")),
    f("fade-out", AMOUNT, 2, |e, a| legacy_colors::fade(e, a, -1.0, "fade-out")),
    // Members of `sass:` modules that differ from the global function. The dot
    // keeps their names apart from anything a stylesheet can define.
    f("meta.calc-name", &["calc"], 1, |e, a| the_calculation(e, a[0]).map(|c| e.str(true, c.0))),
    f("meta.calc-args", &["calc"], 1, |e, a| {
        let mut args = the_calculation(e, a[0])?.1.to_vec();
        for arg in &mut args {
            if matches!(arg.k(), K::CalcOp(_)) {
                *arg = e.str(false, &e.show(*arg));
            }
        }
        Ok(e.list(&args, Sep::Comma, false))
    }),
    ask("meta.accepts-content", &["mixin"], Ask::AcceptsContent),
    f("math.div", &["number1", "number2"], 2, |e, a| {
        if !matches!((a[0].k(), a[1].k()), (K::Num(..), K::Num(..))) {
            e.say_no_numbers();
        }
        e.binary(Op::Div, a[0], a[1])
    }),
    f("math.sin", NUMBER, 1, |e, a| of_angle(e, a, CalcKind::Sin)),
    f("math.cos", NUMBER, 1, |e, a| of_angle(e, a, CalcKind::Cos)),
    f("math.tan", NUMBER, 1, |e, a| of_angle(e, a, CalcKind::Tan)),
    f("math.asin", NUMBER, 1, |e, a| of_plain(e, a, CalcKind::Asin, NUMBER)),
    f("math.acos", NUMBER, 1, |e, a| of_plain(e, a, CalcKind::Acos, NUMBER)),
    f("math.atan", NUMBER, 1, |e, a| of_plain(e, a, CalcKind::Atan, NUMBER)),
    f("math.sqrt", NUMBER, 1, |e, a| of_plain(e, a, CalcKind::Sqrt, NUMBER)),
    f("math.pow", &["base", "exponent"], 2, |e, a| of_plain(e, a, CalcKind::Pow, &["base", "exponent"])),
    f("math.log", &["number", "base"], 1, |e, a| {
        let given = if matches!(a[1].k(), K::Undef | K::Null) { 1 } else { 2 };
        of_plain(e, &a[..given], CalcKind::Log, &["number", "base"])
    }),
    f("math.atan2", &["y", "x"], 2, |e, a| {
        let (_, y) = number_named(e, a[0], "y")?;
        number_named(e, a[1], "x")?;
        let x = converted(e, a[1], "x", a[0], "y")?;
        Ok(e.degrees(y.atan2(x)))
    }),
    rest("math.hypot", &[], 0, |e, a| {
        if a.is_empty() {
            return error("At least one argument must be passed.");
        }
        let mut sum = 0.0;
        for &v in a {
            e.number(v, "")?;
        }
        for (i, &v) in a.iter().enumerate() {
            let n = converted(e, v, &format!("numbers[{}]", i + 1), a[0], "numbers[1]")?;
            sum += n * n;
        }
        Ok(V::Num(e.number(a[0], "")?.0, sum.sqrt()))
    }),
    f("math.clamp", &["min", "number", "max"], 3, |e, a| {
        for (&v, name) in a.iter().zip(["min", "number", "max"]) {
            number_named(e, v, name)?;
        }
        converted(e, a[1], "number", a[0], "min")?;
        converted(e, a[2], "max", a[0], "min")?;
        let reaches = |a: V, b: V| -> R<bool> { Ok(!fuzzy_lt(e.number(a, "")?.1, converted(e, b, "", a, "")?)) };
        let [min, number, max] = [a[0], a[1], a[2]];
        Ok(if reaches(min, max)? || reaches(min, number)? {
            min
        } else if reaches(number, max)? {
            max
        } else {
            number
        })
    }),
    f("math.round", NUMBER, 1, |e, a| rounding(e, a, |n| whole_number(n, "round", f64::round))),
    f("math.abs", NUMBER, 1, |e, a| rounding(e, a, |n| Ok(n.abs()))),
    rest("math.min", &[], 0, |e, a| extreme(e, a, true)),
    rest("math.max", &[], 0, |e, a| extreme(e, a, false)),
    rest("list.slash", &[], 0, |e, a| {
        if a.len() < 2 {
            return error("At least two elements are required.");
        }
        Ok(e.list(a, Sep::Slash, false))
    }),
    rest("map.set", &["map"], 1, |e, a| {
        let map = the_map(e, a[0], "map")?;
        if a.len() < 3 {
            let missing = if a.len() == 1 { "key" } else { "value" };
            return error(format!("Expected $args to contain a {missing}."));
        }
        let entry = e.entry(a[a.len() - 2], a[a.len() - 1]);
        if a.len() == 3 {
            return Ok(e.map_merge(map, &[entry]));
        }
        let K::Map(last) = e.map(&[entry]).k() else { unreachable!() };
        let last = e.map_at(last);
        merge_at(e, map, &a[1..a.len() - 2], last)
    }),
    f("color.saturate", AMOUNT, 2, legacy_colors::saturate),
    f("color.adjust-hue", AMOUNT, 2, legacy_colors::adjust_hue),
    f("color.hwb", &["hue", "whiteness", "blackness", "alpha"], 1, colors::hwb),
    f("color.space", COLOR, 1, colors::space_of),
    f("color.to-space", &["color", "space"], 2, colors::to_space),
    f("color.is-legacy", COLOR, 1, colors::is_legacy),
    f("color.is-missing", &["color", "channel"], 2, colors::is_missing),
    f("color.is-in-gamut", &["color", "space"], 1, colors::is_in_gamut),
    f("color.to-gamut", &["color", "space", "method"], 1, colors::to_gamut),
    f("color.channel", &["color", "channel", "space"], 2, colors::channel),
    f("color.same", &["color1", "color2"], 2, colors::same),
    f("color.is-powerless", &["color", "channel", "space"], 2, colors::is_powerless),
];

/// Defined only as a calculation, so Sass does not count it as a function.
pub fn calc_only(f: u32) -> bool {
    f & BUILTIN != 0 && {
        let b = &BUILTINS[(f & !BUILTIN) as usize];
        matches!(b.does, Does::Nothing) && b.calc.is_some()
    }
}

// ---- randomness ----------------------------------------------------------

/// Different each time, because the standard library makes a new key for each
/// hash map.
fn random_bits() -> u64 {
    RandomState::new().build_hasher().finish()
}

fn random(e: &mut Values, a: &[V]) -> R<V> {
    if a[0].is_unset() {
        return Ok(V::Num(0, (random_bits() >> 11) as f64 / (1u64 << 53) as f64));
    }
    let (unit, _) = number_named(e, a[0], "limit")?;
    if unit != 0 {
        e.say_random_unit(a[0], unit);
    }
    let limit = any_integer(e, a[0], "limit")?;
    if limit < 1 {
        return error(format!("$limit: Must be greater than 0, was {}.", e.show(a[0])));
    }
    Ok(V::Num(0, (random_bits() % limit as u64 + 1) as f64))
}

/// `u` and six digits in base 36, which grow by a random step so that nobody
/// counts on the next one.
fn unique_id(e: &mut Values, _: &[V]) -> R<V> {
    const ALL: u64 = 36u64.pow(6);
    let step = if e.last_id == 0 { ALL } else { 36 };
    e.last_id = (e.last_id + random_bits() % step + 1) % ALL;
    let digit = |i: u32| char::from_digit((e.last_id / 36u64.pow(5 - i) % 36) as u32, 36).unwrap();
    let id: String = std::iter::once('u').chain((0..6).map(digit)).collect();
    Ok(e.str(false, &id))
}

// ---- argument helpers ----------------------------------------------------

pub fn string(e: &Values, v: V, name: &str) -> R<(bool, u32)> {
    match v.k() {
        K::Str(q, id) => Ok((q, id)),
        _ => error(format!("${name}: {} is not a string.", e.show(v))),
    }
}

/// The unit and value of a number argument.
fn number_named(e: &Values, v: V, name: &str) -> R<(u32, f64)> {
    match v.k() {
        K::Num(u, n) => Ok((u, n)),
        _ => e.number(v, &format!("${name}: ")),
    }
}

fn integer(e: &Values, v: V, name: &str) -> R<i64> {
    if number_named(e, v, name)?.0 != 0 {
        return error(format!("${name}: Expected {} to have no units.", e.show(v)));
    }
    any_integer(e, v, name)
}

/// The same, whatever its unit.
fn any_integer(e: &Values, v: V, name: &str) -> R<i64> {
    match fuzzy_int(number_named(e, v, name)?.1) {
        Some(i) => Ok(i),
        // Dart Sass forgets which argument these are.
        None if matches!(name, "start-at" | "end-at") => error(format!("{} is not an int.", e.show(v))),
        None => error(format!("${name}: {} is not an int.", e.show(v))),
    }
}

/// A number within bounds, whatever its unit. A message gives the bounds in
/// `unit`, or in that of the number.
fn bounded(e: &Values, v: V, name: &str, min: f64, max: f64, unit: Option<&str>) -> R<f64> {
    let (u, n) = number_named(e, v, name)?;
    if fuzzy_eq(n, min) {
        return Ok(min);
    }
    if fuzzy_eq(n, max) {
        return Ok(max);
    }
    if !(min..=max).contains(&n) {
        let own = e.unit_string(u);
        let unit = unit.unwrap_or(&own);
        return error(format!("${name}: Expected {} to be within {min}{unit} and {max}{unit}.", e.show(v)));
    }
    Ok(n)
}

fn angle(e: &mut Values, v: V, name: &str) -> R<f64> {
    let (u, n) = number_named(e, v, name)?;
    if u == 0 {
        return Ok(n);
    }
    let deg = e.intern("deg");
    let factor = e.unit_factor(u, deg);
    if factor.is_none() {
        e.say_unit(v, name, "deg");
    }
    Ok(n * factor.unwrap_or(1.0))
}

fn length(e: &Values, v: V) -> u32 {
    match v.k() {
        K::List(l) => e.list_at(l).len,
        K::Map(m) => e.map_at(m).len,
        _ => 1,
    }
}

fn list_index(e: &mut Values, n: V, len: u32) -> R<usize> {
    let (_, value) = e.number(n, "$n: ")?;
    e.say_unitless(n, "n");
    let Some(i) = fuzzy_int(value) else {
        return error(format!("$n: {} is not an int.", e.show(n)));
    };
    if i == 0 {
        return error("$n: List index may not be 0.");
    }
    if i.unsigned_abs() > u64::from(len) {
        return error(format!("$n: Invalid index {} for a list with {len} elements.", e.show(n)));
    }
    Ok(if i > 0 { i - 1 } else { i + i64::from(len) } as usize)
}

fn separator(e: &Values, v: V, auto: Sep) -> R<Sep> {
    let K::Str(_, id) = v.k() else {
        return match v.k() {
            K::Undef => Ok(auto),
            _ => error(format!("$separator: {} is not a string.", e.show(v))),
        };
    };
    match e.text(id) {
        "auto" => Ok(auto),
        "comma" => Ok(Sep::Comma),
        "space" => Ok(Sep::Space),
        "slash" => Ok(Sep::Slash),
        _ => error("$separator: Must be \"space\", \"comma\", \"slash\", or \"auto\"."),
    }
}

fn the_calculation<'v>(e: &Values<'v>, v: V) -> R<(&'v str, &'v [V])> {
    match v.k() {
        K::Calc(id) => Ok(e.calc_at(id)),
        _ => error(format!("$calc: {} is not a calculation.", e.show(v))),
    }
}

pub fn the_map(e: &Values, v: V, name: &str) -> R<Map> {
    match e.as_map(v) {
        Some(m) => Ok(m),
        None => error(format!("${name}: {} is not a map.", e.show(v))),
    }
}

/// `map-get($map, $keys...)`.
fn map_path(e: &Values, a: &[V]) -> R<Option<V>> {
    let mut map = the_map(e, a[0], "map")?;
    let last = a.len() - 1;
    for (i, &key) in a.iter().enumerate().skip(1) {
        let Some(at) = e.map_find(map, key) else { return Ok(None) };
        let v = map.entries()[at].value;
        if i == last {
            return Ok(Some(v));
        }
        match e.as_map(v) {
            Some(m) => map = m,
            None => return Ok(None),
        }
    }
    Ok(None)
}

fn merge_at(e: &mut Values, map: Map, keys: &[V], other: Map) -> R<V> {
    let inner = e.map_find(map, keys[0]).and_then(|at| e.as_map(map.entries()[at].value));
    let inner = match inner {
        Some(m) => m,
        None => {
            let empty = e.map(&[]);
            e.as_map(empty).unwrap()
        }
    };
    let merged =
        if keys.len() == 1 { e.map_merge(inner, other.entries()) } else { merge_at(e, inner, &keys[1..], other)? };
    let entry = e.entry(keys[0], merged);
    Ok(e.map_merge(map, &[entry]))
}

/// Merges `other` into `map`, and the maps under the same key in turn.
fn deep_merge(e: &mut Values, map: Map, other: Map) -> V {
    if map.entries().is_empty() || other.entries().is_empty() {
        return e.map(if map.entries().is_empty() { other.entries() } else { map.entries() });
    }
    let mut merged = other.entries().to_vec();
    for entry in &mut merged {
        let Some(at) = e.map_find(map, entry.key) else { continue };
        let own = map.entries()[at].value;
        let (Some(first), Some(last)) = (e.as_map(own), e.as_map(entry.value)) else { continue };
        let keep = last.entries().is_empty() && (matches!(own.k(), K::Map(_)) || matches!(entry.value.k(), K::List(_)));
        entry.value = if keep { own } else { deep_merge(e, first, last) };
    }
    e.map_merge(map, &merged)
}

/// Removes what `keys` lead to. As in Dart Sass, a map that lacks the last key
/// but one gets it, with null.
fn deep_remove(e: &mut Values, map: Map, keys: &[V]) -> V {
    let mut entries = map.entries().to_vec();
    let at = e.map_find(map, keys[0]);
    if let (Some(at), 1) = (at, keys.len()) {
        entries.remove(at);
    }
    if keys.len() > 1 {
        let own = at.map_or(V::Null, |at| entries[at].value);
        let changed = match e.as_map(own) {
            Some(inner) if keys.len() > 2 || e.map_find(inner, keys[1]).is_some() => deep_remove(e, inner, &keys[1..]),
            _ => own,
        };
        match at {
            Some(at) => entries[at].value = changed,
            None if keys.len() == 2 => entries.push(e.entry(keys[0], changed)),
            None => {}
        }
    }
    e.map(&entries)
}

/// The number `v` in the unit of the number `other`. Both are arguments.
fn converted(e: &Values, v: V, name: &str, other: V, other_name: &str) -> R<f64> {
    let ((u, n), (wanted, _)) = (e.number(v, "")?, e.number(other, "")?);
    if u == wanted {
        return Ok(n);
    }
    let one = u == 0 || wanted == 0;
    match e.unit_factor(u, wanted).filter(|_| !one) {
        Some(factor) => Ok(n * factor),
        None => {
            let why = if one { " (one has units and the other doesn't)" } else { "" };
            let (v, other) = (e.show(v), e.show(other));
            error(format!("${name}: {v} and ${other_name}: {other} have incompatible units{why}."))
        }
    }
}

fn of_angle(e: &mut Values, a: &[V], kind: CalcKind) -> R<V> {
    number_named(e, a[0], "number")?;
    e.calculate(kind, 0, a)
}

/// A function of numbers without units.
fn of_plain(e: &mut Values, a: &[V], kind: CalcKind, names: &[&str]) -> R<V> {
    let numbers = a.iter().zip(names).map(|(&v, name)| Ok((number_named(e, v, name)?.0, v, name)));
    for (unit, v, name) in numbers.collect::<R<Vec<_>>>()? {
        if unit != 0 {
            return error(format!("${name}: Expected {} to have no units.", e.show(v)));
        }
    }
    e.calculate(kind, 0, a)
}

fn extreme(e: &mut Values, a: &[V], min: bool) -> R<V> {
    if a.is_empty() {
        return error("At least one argument must be passed.");
    }
    let mut best = e.number(a[0], "")?;
    for &v in &a[1..] {
        let (u, n) = e.number(v, "")?;
        if !e.unit_compatible(best.0, u) {
            return e.incompatible(V::Num(best.0, best.1), v);
        }
        let other = if best.0 == 0 || u == 0 { n } else { n * e.unit_factor(u, best.0).unwrap() };
        if if min { fuzzy_lt(other, best.1) } else { fuzzy_lt(best.1, other) } {
            best = (u, n);
        }
    }
    Ok(V::Num(best.0, best.1))
}

fn rounding(e: &mut Values, a: &[V], op: fn(f64) -> R<f64>) -> R<V> {
    if a.len() > 1 {
        return error("Only 1 argument allowed.");
    }
    let (u, n) = e.number(a[0], "$number: ")?;
    // Never -0.
    Ok(V::Num(u, op(n)? + 0.0))
}

/// The number that `op`, which Dart calls `name`, makes of `n`.
pub fn whole_number(n: f64, name: &str, op: fn(f64) -> f64) -> R<f64> {
    if n.is_finite() {
        return Ok(op(n));
    }
    let n = if n.is_nan() {
        "NaN"
    } else if n > 0.0 {
        "Infinity"
    } else {
        "-Infinity"
    };
    error(format!("Unsupported operation: {n}.{name}()"))
}

// ---- colors ---------------------------------------------------------------

fn css_call(e: &mut Values, name: &str, args: &[V]) -> R<V> {
    let mark = e.draft();
    e.draft_bytes(name.as_bytes());
    e.draft_bytes(b"(");
    for (i, &v) in args.iter().enumerate() {
        if i > 0 {
            e.draft_bytes(b", ");
        }
        e.draft_value(v, Form::Css, true)?;
    }
    e.draft_bytes(b")");
    Ok(V::Str(false, e.intern_draft(mark)))
}

/// Text that the browser replaces, maybe by several values.
fn is_var(e: &Values, v: V) -> bool {
    matches!(v.k(), K::Str(false, id) if ["var(", "attr(", "if("].iter().any(|p| starts(e.text(id), p)))
}

fn starts(s: &str, prefix: &str) -> bool {
    s.get(..prefix.len()).is_some_and(|p| p.eq_ignore_ascii_case(prefix))
}

/// Text or a calculation that only the browser can resolve to a number.
fn is_special(e: &Values, v: V) -> bool {
    match v.k() {
        K::Calc(_) => true,
        K::Str(false, id) => {
            let s = e.text(id);
            ["calc(", "var(", "env(", "min(", "max(", "clamp(", "attr(", "if("].iter().any(|p| starts(s, p))
        }
        _ => false,
    }
}
