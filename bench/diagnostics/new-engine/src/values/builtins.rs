//! Built-in functions. Every name Sass defines is listed, so an
//! unimplemented one is an error rather than plain CSS.

use super::base::*;
use super::calc::CalcKind;
use super::color::*;
use super::number::*;
use super::ops::*;
use super::value::*;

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
}

/// How a built-in function gets its result.
#[derive(Clone, Copy)]
pub enum Does {
    /// Not implemented.
    Nothing,
    Compute(F),
    Ask(Ask),
}

pub struct Builtin {
    pub name: &'static str,
    pub params: &'static [&'static str],
    /// Parameters that must be given.
    pub min: usize,
    /// Takes any number of further arguments.
    pub rest: bool,
    pub calc: Option<CalcKind>,
    pub does: Does,
}

const fn f(name: &'static str, params: &'static [&'static str], min: usize, f: F) -> Builtin {
    Builtin { name, params, min, rest: false, calc: None, does: Does::Compute(f) }
}
const fn rest(name: &'static str, params: &'static [&'static str], min: usize, f: F) -> Builtin {
    Builtin { name, params, min, rest: true, calc: None, does: Does::Compute(f) }
}
const fn calc(name: &'static str, kind: CalcKind, f: Option<F>) -> Builtin {
    let does = match f {
        Some(f) => Does::Compute(f),
        None => Does::Nothing,
    };
    Builtin { name, params: &[], min: 1, rest: true, calc: Some(kind), does }
}
const fn ask(name: &'static str, params: &'static [&'static str], ask: Ask) -> Builtin {
    Builtin { name, params, min: 1, rest: false, calc: None, does: Does::Ask(ask) }
}
const fn selectors(name: &'static str, of: OfSelectors) -> Builtin {
    Builtin { name, params: &[], min: 0, rest: true, calc: None, does: Does::Ask(Ask::Selectors(of)) }
}
const fn no(name: &'static str) -> Builtin {
    Builtin { name, params: &[], min: 0, rest: true, calc: None, does: Does::Nothing }
}

const COLOR: &[&str] = &["color"];
const AMOUNT: &[&str] = &["color", "amount"];
const NUMBER: &[&str] = &["number"];
const MAP_KEY: &[&str] = &["map", "key"];
const STRING: &[&str] = &["string"];

pub static BUILTINS: &[Builtin] = &[
    // Calculations.
    calc("calc", CalcKind::Calc, None),
    calc("clamp", CalcKind::Clamp, None),
    calc("min", CalcKind::Min, Some(|e, a| extreme(e, a, true))),
    calc("max", CalcKind::Max, Some(|e, a| extreme(e, a, false))),
    calc("round", CalcKind::Round, Some(|e, a| rounding(e, a, f64::round))),
    calc("abs", CalcKind::Abs, Some(|e, a| {
        match a[0].k() {
            K::Num(PERCENT, _) if a.len() == 1 => e.say_abs_percent(a[0]),
            K::Num(..) if a.len() == 1 => e.say_global("math", "abs"),
            _ => {}
        }
        rounding(e, a, f64::abs)
    })),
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
    f("ceil", NUMBER, 1, |e, a| rounding(e, a, f64::ceil)),
    f("floor", NUMBER, 1, |e, a| rounding(e, a, f64::floor)),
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
    no("random"),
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
    rest("map-get", MAP_KEY, 2, |e, a| {
        Ok(map_path(e, a)?.unwrap_or(V::Null))
    }),
    rest("map-has-key", MAP_KEY, 2, |e, a| Ok(V::Bool(map_path(e, a)?.is_some()))),
    f("map-keys", &["map"], 1, |e, a| {
        let keys: Vec<V> = the_map(e, a[0], "map")?.entries().iter().map(|e| e.key).collect();
        Ok(e.list(&keys, Sep::Comma, false))
    }),
    f("map-values", &["map"], 1, |e, a| {
        let values: Vec<V> = the_map(e, a[0], "map")?.entries().iter().map(|e| e.value).collect();
        Ok(e.list(&values, Sep::Comma, false))
    }),
    rest("map-merge", &["map1", "map2"], 2, |e, a| {
        let first = the_map(e, a[0], "map1")?;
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
    no("unique-id"),
    // Introspection.
    f("type-of", &["value"], 1, |e, a| {
        Ok(V::Str(false, e.type_name(a[0])))
    }),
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
    no("call"),
    no("feature-exists"),
    no("content-exists"),
    no("module-variables"),
    no("module-functions"),
    no("module-mixins"),
    ask("get-mixin", &["name", "module"], Ask::GetMixin),
    // The parser handles its calls.
    no("if"),
    // Selectors.
    no("is-superselector"),
    ask("simple-selectors", &["selector"], Ask::Selectors(OfSelectors::Simple)),
    ask("selector-parse", &["selector"], Ask::Selectors(OfSelectors::Parse)),
    selectors("selector-nest", OfSelectors::Nest),
    selectors("selector-append", OfSelectors::Append),
    no("selector-extend"),
    no("selector-replace"),
    no("selector-unify"),
    // Colors.
    f("rgb", &["red", "green", "blue", "alpha"], 1, |e, a| rgb(e, a, "rgb")),
    f("rgba", &["red", "green", "blue", "alpha"], 1, |e, a| rgb(e, a, "rgba")),
    f("hsl", &["hue", "saturation", "lightness", "alpha"], 1, |e, a| hsl(e, a, "hsl")),
    f("hsla", &["hue", "saturation", "lightness", "alpha"], 1, |e, a| hsl(e, a, "hsla")),
    no("hwb"),
    no("lab"),
    no("lch"),
    no("oklab"),
    no("oklch"),
    no("color"),
    f("red", COLOR, 1, |e, a| channel(e, a, 0, "red")),
    f("green", COLOR, 1, |e, a| channel(e, a, 1, "green")),
    f("blue", COLOR, 1, |e, a| channel(e, a, 2, "blue")),
    f("hue", COLOR, 1, |e, a| {
        let h = color(e, a[0], "color")?.hsl()[0];
        e.say_channel("hue", "hsl");
        Ok(V::Num(e.intern("deg"), h))
    }),
    f("saturation", COLOR, 1, |e, a| {
        let n = color(e, a[0], "color")?.hsl()[1];
        percentage(e, n, "saturation", "hsl")
    }),
    f("lightness", COLOR, 1, |e, a| {
        let n = color(e, a[0], "color")?.hsl()[2];
        percentage(e, n, "lightness", "hsl")
    }),
    f("color.whiteness", COLOR, 1, |e, a| {
        let n = color(e, a[0], "color")?.hwb()[1];
        percentage(e, n, "whiteness", "hwb")
    }),
    f("color.blackness", COLOR, 1, |e, a| {
        let n = color(e, a[0], "color")?.hwb()[2];
        percentage(e, n, "blackness", "hwb")
    }),
    rest("alpha", COLOR, 0, alpha),
    f("opacity", COLOR, 1, |e, a| {
        if matches!(a[0].k(), K::Num(..)) || e.global && is_special(e, a[0]) {
            return filter(e, "opacity", a);
        }
        if e.global {
            e.say_global("color", "opacity");
        } else {
            e.say_opacity("color.opacity");
        }
        Ok(V::Num(0, color(e, a[0], "color")?.alpha))
    }),
    f("mix", &["color1", "color2", "weight", "method"], 2, |e, a| {
        if !a[3].is_unset() {
            return unsupported("mix() with a $method");
        }
        let (x, y) = (color(e, a[0], "color1")?, color(e, a[1], "color2")?);
        let weight = weight(e, a[2], 50.0)?;
        let c = mix_colors(&x, &y, weight / 100.0);
        Ok(e.color(c))
    }),
    f("lighten", AMOUNT, 2, |e, a| shift(e, a, 2, 1.0, "lighten")),
    f("darken", AMOUNT, 2, |e, a| shift(e, a, 2, -1.0, "darken")),
    f("saturate", AMOUNT, 1, |e, a| {
        if a[1].is_undef() {
            if !is_special(e, a[0]) {
                e.number(a[0], "$amount: ")?;
            }
            return css_call(e, "saturate", &a[..1]);
        }
        e.say_global("color", "adjust");
        shift(e, a, 1, 1.0, "saturate")
    }),
    f("desaturate", AMOUNT, 2, |e, a| shift(e, a, 1, -1.0, "desaturate")),
    f("adjust-hue", &["color", "degrees"], 2, |e, a| {
        let c = color(e, a[0], "color")?;
        let degrees = angle(e, a[1], "degrees")?;
        e.say_adjust_hue(degrees);
        let [h, s, l] = c.hsl();
        Ok(e.color(Color::from_hsl([h + degrees, s, l], c.alpha, NONE).to(c.space)))
    }),
    f("complement", &["color", "space"], 1, |e, a| {
        if !a[1].is_unset() {
            return unsupported("complement() with a $space");
        }
        let c = color(e, a[0], "color")?;
        let [h, s, l] = c.hsl();
        Ok(e.color(Color::from_hsl([h + 180.0, s, l], c.alpha, NONE).to(c.space)))
    }),
    f("grayscale", COLOR, 1, |e, a| {
        if matches!(a[0].k(), K::Num(..)) || is_special(e, a[0]) {
            return css_call(e, "grayscale", a);
        }
        e.say_global("color", "grayscale");
        let c = color(e, a[0], "color")?;
        let mut hsl = c.to(Space::Hsl);
        hsl.ch[1] = 0.0;
        Ok(e.color(hsl.to(c.space)))
    }),
    f("invert", &["color", "weight", "space"], 1, |e, a| {
        if !a[2].is_unset() {
            return unsupported("invert() with a $space");
        }
        if matches!(a[0].k(), K::Num(..)) || is_special(e, a[0]) {
            if !a[1].is_undef() {
                return error("Only one argument may be passed to the plain-CSS invert() function.");
            }
            return css_call(e, "invert", &a[..1]);
        }
        e.say_global("color", "invert");
        if !a[1].is_undef() {
            number_named(e, a[1], "weight")?;
        }
        let c = color(e, a[0], "color")?;
        let weight = weight(e, a[1], 100.0)?;
        let [red, green, blue] = c.rgb().map(|v| 255.0 - v);
        let inverse = Color::from_rgb(red, green, blue, c.alpha);
        Ok(e.color(mix_colors(&inverse, &c, weight / 100.0).to(c.space)))
    }),
    f("opacify", AMOUNT, 2, |e, a| fade(e, a, 1.0, "opacify")),
    f("fade-in", AMOUNT, 2, |e, a| fade(e, a, 1.0, "fade-in")),
    f("transparentize", AMOUNT, 2, |e, a| fade(e, a, -1.0, "transparentize")),
    f("fade-out", AMOUNT, 2, |e, a| fade(e, a, -1.0, "fade-out")),
    f("adjust-color", UPDATE, 1, |e, a| update(e, a, Update::Adjust)),
    f("scale-color", UPDATE, 1, |e, a| update(e, a, Update::Scale)),
    f("change-color", UPDATE, 1, |e, a| update(e, a, Update::Change)),
    f("ie-hex-str", COLOR, 1, |e, a| {
        let c = color(e, a[0], "color")?;
        let rgb = c.rgb().map(|v| fuzzy_round(v).clamp(0.0, 255.0) as u8);
        let alpha = fuzzy_round(c.alpha * 255.0) as u8;
        let text = format!("#{alpha:02X}{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2]);
        Ok(e.str(false, &text))
    }),
    // Members of `sass:` modules that differ from the global function. The dot
    // keeps their names apart from anything a stylesheet can define.
    ask("meta.accepts-content", &["mixin"], Ask::AcceptsContent),
    f("math.div", &["number1", "number2"], 2, |e, a| {
        if !matches!((a[0].k(), a[1].k()), (K::Num(..), K::Num(..))) {
            return unsupported("math.div() with something other than numbers");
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
    rest("math.hypot", &[], 1, |e, a| {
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
    f("math.round", NUMBER, 1, |e, a| rounding(e, a, f64::round)),
    f("math.abs", NUMBER, 1, |e, a| rounding(e, a, f64::abs)),
    rest("math.min", &[], 1, |e, a| extreme(e, a, true)),
    rest("math.max", &[], 1, |e, a| extreme(e, a, false)),
    rest("list.slash", &[], 0, |e, a| {
        if a.len() < 2 {
            return error("At least two elements are required.");
        }
        Ok(e.list(a, Sep::Slash, false))
    }),
    rest("map.set", &["map", "key"], 3, |e, a| {
        let map = the_map(e, a[0], "map")?;
        let entry = e.entry(a[a.len() - 2], a[a.len() - 1]);
        if a.len() == 3 {
            return Ok(e.map_merge(map, &[entry]));
        }
        let K::Map(last) = e.map(&[entry]).k() else { unreachable!() };
        let last = e.map_at(last);
        merge_at(e, map, &a[1..a.len() - 2], last)
    }),
    f("color.channel", &["color", "channel", "space"], 2, |e, a| {
        let c = color(e, a[0], "color")?;
        let (true, name) = string(e, a[1], "channel")? else {
            return error(format!("$channel: Expected {} to be a quoted string.", e.show(a[1])));
        };
        let space = match a[2].k() {
            K::Undef | K::Null => c.space,
            K::Str(false, id) => match e.text(id).to_ascii_lowercase().as_str() {
                "rgb" => Space::Rgb,
                "hsl" => Space::Hsl,
                "hwb" => Space::Hwb,
                _ => return unsupported("this color space"),
            },
            _ => {
                string(e, a[2], "space")?;
                return error(format!("$space: Expected {} to be an unquoted string.", e.show(a[2])));
            }
        };
        let name = e.text(name);
        if name == "alpha" {
            return Ok(V::Num(0, c.alpha));
        }
        let names = match space {
            Space::Rgb => ["red", "green", "blue"],
            Space::Hsl => ["hue", "saturation", "lightness"],
            Space::Hwb => ["hue", "whiteness", "blackness"],
        };
        let Some(i) = names.iter().position(|n| *n == name) else {
            let mut color = Vec::new();
            if space == c.space {
                c.write(&mut color, Form::Inspect);
            } else {
                c.to(space).write_converted(&mut color);
            }
            let color = String::from_utf8_lossy(&color);
            return error(format!("$channel: Color {color} has no channel named {name}."));
        };
        let v = if space == c.space { c.ch[i] } else { c.to(space).ch[i] };
        Ok(match (space, i) {
            (Space::Rgb, _) => V::Num(0, v),
            (_, 0) => V::Num(e.intern("deg"), v),
            // In this order, as Dart Sass rounds.
            _ => V::Num(PERCENT, v * 100.0 / 100.0),
        })
    }),
    f("color.grayscale", COLOR, 1, |e, a| match a[0].k() {
        K::Color(_) => named(e, "grayscale", a),
        _ => unsupported("color.grayscale() without a color"),
    }),
    f("color.invert", &["color", "weight", "space"], 1, |e, a| match a[0].k() {
        K::Color(_) => named(e, "invert", a),
        _ => unsupported("color.invert() without a color"),
    }),
];

/// Calls the global function of that name.
fn named(e: &mut Values, name: &str, a: &[V]) -> R<V> {
    match BUILTINS.iter().find(|b| b.name == name).unwrap().does {
        Does::Compute(f) => f(e, a),
        _ => unreachable!(),
    }
}

pub const UPDATE: &[&str] = &[
    "color", "red", "green", "blue", "hue", "saturation", "lightness", "whiteness", "blackness", "alpha", "space",
];

/// Defined only as a calculation, so Sass does not count it as a function.
pub fn calc_only(f: u32) -> bool {
    f & BUILTIN != 0 && {
        let b = &BUILTINS[(f & !BUILTIN) as usize];
        matches!(b.does, Does::Nothing) && b.calc.is_some()
    }
}


// ---- argument helpers ----------------------------------------------------

pub fn string(e: &Values, v: V, name: &str) -> R<(bool, u32)> {
    match v.k() {
        K::Str(q, id) => Ok((q, id)),
        _ => error(format!("${name}: {} is not a string.", e.show(v))),
    }
}

fn color(e: &Values, v: V, name: &str) -> R<Color> {
    match v.k() {
        K::Color(c) => Ok(e.color_at(c)),
        _ => error(format!("${name}: {} is not a color.", e.show(v))),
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
    let (u, n) = number_named(e, v, name)?;
    if u != 0 {
        return error(format!("${name}: Expected {} to have no units.", e.show(v)));
    }
    match fuzzy_int(n) {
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
    check_angle(e, v, name);
    let deg = e.intern("deg");
    Ok(n * e.unit_factor(u, deg).unwrap_or(1.0))
}

/// Warns if the unit of an angle is not one of angles.
fn check_angle(e: &mut Values, v: V, name: &str) {
    let deg = e.intern("deg");
    if matches!(e.unslash(v).k(), K::Num(u @ 1.., _) if e.unit_factor(u, deg).is_none()) {
        e.say_unit(v, name, "deg");
    }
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
    let merged = if keys.len() == 1 {
        e.map_merge(inner, other.entries())
    } else {
        merge_at(e, inner, &keys[1..], other)?
    };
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

fn rounding(e: &mut Values, a: &[V], op: fn(f64) -> f64) -> R<V> {
    if a.len() > 1 {
        return error("Only 1 argument allowed.");
    }
    let (u, n) = e.number(a[0], "$number: ")?;
    if !n.is_finite() {
        return unsupported("rounding a number that isn't finite");
    }
    // Never -0.
    Ok(V::Num(u, op(n) + 0.0))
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

fn is_var(e: &Values, v: V) -> bool {
    matches!(v.k(), K::Str(false, id) if starts(e.text(id), "var("))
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

fn unit_or_percent(e: &Values, v: V, name: &str, max: f64) -> R<f64> {
    let (u, n) = number_named(e, v, name)?;
    match u {
        0 => Ok(n),
        PERCENT => Ok(n * max / 100.0),
        _ => error(format!("${name}: Expected {} to have unit \"%\" or no units.", e.show(v))),
    }
}

fn clamp(n: f64, max: f64) -> f64 {
    // Neither NaN nor -0.
    if n > 0.0 { n.min(max) } else { 0.0 }
}

/// Fails unless a list separates its items as CSS functions do.
fn css_list(e: &mut Values, v: V, slash: bool) -> R<()> {
    let l = e.as_list(v);
    let separator = l.sep == Sep::Comma || !slash && l.sep == Sep::Slash;
    if !separator && !l.brackets {
        return Ok(());
    }
    let or_slash = if slash { " or slash-" } else { "" };
    error(match (separator, l.brackets) {
        (true, true) => format!("$channels: Expected an unbracketed, space-{or_slash}separated list, was {}", e.show(v)),
        (true, _) => format!("$channels: Expected a space-{or_slash}separated list, was {}", e.show(v)),
        _ => format!("$channels: Expected an unbracketed list, was {}", e.show(v)),
    })
}

/// Splits `rgb(1 2 3 / 4)` into arguments, or finds that it stays CSS.
fn channels(e: &mut Values, v: V, name: &str) -> R<Result<Vec<V>, V>> {
    let css = |e: &mut Values| Ok(Err(css_call(e, name, &[v])?));
    if is_var(e, v) {
        return css(e);
    }
    let mut list = e.as_list(v);
    let mut alpha = None;
    css_list(e, v, true)?;
    if list.sep == Sep::Slash {
        if list.len != 2 {
            let were = if list.len == 1 { "was" } else { "were" };
            return error(format!("$channels: Only 2 slash-separated elements allowed, but {} {were} passed.", list.len));
        }
        alpha = Some(list.items()[1]);
        if is_var(e, list.items()[0]) {
            return css(e);
        }
        css_list(e, list.items()[0], false)?;
        list = e.as_list(list.items()[0]);
    }
    if list.len == 0 {
        return error("$channels: Color component list may not be empty.");
    }
    let mut out = list.items().to_vec();
    if let (None, K::Str(false, id)) = (alpha, out[out.len() - 1].k()) {
        // `3/var(--x)` is text by now.
        let mut texts = e.text(id).split('/');
        if let (Some(third), Some(last)) = (texts.next(), texts.next()) {
            if texts.next().is_some() {
                return css(e);
            }
            let third = number_or_text(e, third);
            alpha = Some(number_or_text(e, last));
            *out.last_mut().unwrap() = third;
        }
    }
    let is_word = |e: &Values, v: V, word: &str| matches!(v.k(), K::Str(false, id) if e.text(id).eq_ignore_ascii_case(word));
    if is_word(e, out[0], "from") {
        return css(e);
    }
    if out.iter().chain(&alpha).any(|&v| is_word(e, v, "none")) {
        return unsupported(format!("a color with a missing channel in {name}()"));
    }
    let hsl = name.starts_with("hsl");
    for (i, &item) in out.iter().enumerate() {
        if !is_special(e, item) && !matches!(e.unslash(item).k(), K::Num(..)) {
            let names = if hsl { ["hue", "saturation", "lightness"] } else { ["red", "green", "blue"] };
            let which = names.get(i).map_or(format!("channel {}", i + 1), |n| format!("{n} channel"));
            return error(format!("$channels: Expected {which} to be a number, was {}.", e.show(item)));
        }
    }
    if out.len() != 3 {
        if out.iter().chain(&alpha).any(|&v| is_special(e, v)) {
            return css(e);
        }
        let space = if hsl { "hsl" } else { "rgb" };
        return error(format!(
            "$channels: The {space} color space has 3 channels but {} has {}.",
            e.show(v),
            out.len()
        ));
    }
    if let K::Slash(s) = out[2].k() {
        let (left, right) = e.slash_parts(s);
        out[2] = left;
        out.push(right);
    } else {
        out.extend(alpha);
    }
    Ok(Ok(out))
}

/// The number that is all of `text`, or `text` itself.
fn number_or_text<'a>(e: &mut Values<'a>, text: &'a str) -> V {
    let b = text.as_bytes();
    let digits = |from: usize| b[from..].iter().take_while(|c| c.is_ascii_digit()).count();
    let whole = usize::from(matches!(b.first(), Some(b'+' | b'-')));
    let mut end = whole + digits(whole);
    let mut found = end > whole;
    if b.get(end) == Some(&b'.') && digits(end + 1) > 0 {
        end += 1 + digits(end + 1);
        found = true;
    }
    if matches!(b.get(end), Some(b'e' | b'E')) {
        let sign = end + 1 + usize::from(matches!(b.get(end + 1), Some(b'+' | b'-')));
        if digits(sign.min(b.len())) > 0 {
            end = sign + digits(sign);
        }
    }
    let unit = &text[end..];
    let name = unit.trim_start_matches('-');
    let is_unit = unit.is_empty()
        || unit == "%"
        || unit.bytes().all(is_name) && unit.len() - name.len() < 2 && name.bytes().next().is_some_and(is_name_start);
    match text[..end].trim_start_matches('+').parse() {
        Ok(n) if found && is_unit => V::Num(if unit.is_empty() { 0 } else { e.intern(unit) }, n),
        _ => V::Str(false, e.intern(text)),
    }
}

fn given(a: &[V]) -> usize {
    a.iter().position(|v| v.is_undef()).unwrap_or(a.len())
}

fn rgb(e: &mut Values, a: &[V], name: &str) -> R<V> {
    let count = given(a);
    if a[count..].iter().any(|v| !v.is_undef()) {
        return error(format!("Missing argument in {name}()."));
    }
    let list;
    let a = match count {
        1 => match channels(e, a[0], name)? {
            Ok(l) => {
                list = l;
                &list[..]
            }
            Err(css) => return Ok(css),
        },
        _ => &a[..count],
    };
    if a.len() == 2 {
        if is_var(e, a[0]) || is_var(e, a[1]) && !matches!(a[0].k(), K::Color(_)) {
            return css_call(e, name, a);
        }
        let c = color(e, a[0], "color")?;
        if is_special(e, a[1]) {
            let ch = c.rgb().map(|n| V::Num(0, n));
            return css_call(e, name, &[ch[0], ch[1], ch[2], a[1]]);
        }
        let alpha = unit_or_percent(e, a[1], "alpha", 1.0)?;
        return Ok(with_alpha(e, &c, alpha));
    }
    if a.iter().any(|&v| is_special(e, v)) {
        return css_call(e, name, a);
    }
    // In the order that Dart Sass checks them.
    for (&v, name) in a.iter().zip(["red", "green", "blue"]) {
        number_named(e, v, name)?;
    }
    let alpha = if a.len() > 3 { clamp(unit_or_percent(e, a[3], "alpha", 1.0)?, 1.0) } else { 1.0 };
    let mut ch = [0.0; 3];
    for (i, n) in ["red", "green", "blue"].into_iter().enumerate() {
        ch[i] = clamp(unit_or_percent(e, a[i], n, 255.0)?, 255.0);
    }
    Ok(e.color(Color { space: Space::Rgb, ch, alpha, format: FORMAT_FN }))
}

fn hsl(e: &mut Values, a: &[V], name: &str) -> R<V> {
    let count = given(a);
    if a[count..].iter().any(|v| !v.is_undef()) {
        return error(format!("Missing argument in {name}()."));
    }
    let list;
    let a = match count {
        1 => match channels(e, a[0], name)? {
            Ok(l) => {
                list = l;
                &list[..]
            }
            Err(css) => return Ok(css),
        },
        2 if is_var(e, a[0]) || is_var(e, a[1]) => return css_call(e, name, &a[..2]),
        2 => return error("Missing argument $lightness."),
        _ => &a[..count],
    };
    if a.iter().any(|&v| is_special(e, v)) {
        return css_call(e, name, a);
    }
    number_named(e, a[0], "hue")?;
    let (_, s) = e.number(a[1], "$saturation: ")?;
    let (_, l) = e.number(a[2], "$lightness: ")?;
    let alpha = if a.len() > 3 { clamp(unit_or_percent(e, a[3], "alpha", 1.0)?, 1.0) } else { 1.0 };
    e.say_percent(a[1], "saturation");
    e.say_percent(a[2], "lightness");
    let hue = angle(e, a[0], "hue")?;
    let s = if s.is_nan() { 0.0 } else { s.max(0.0) };
    Ok(e.color(Color::from_hsl([hue, of_hundred(s), of_hundred(l)], alpha, FORMAT_FN)))
}

/// The saturation or lightness that `n` percent stand for. Dart Sass computes
/// this, which can change the last digit.
fn of_hundred(n: f64) -> f64 {
    n * 100.0 / 100.0
}

/// A filter of CSS that has the name of a function for colors.
fn filter(e: &mut Values, name: &str, args: &[V]) -> R<V> {
    let result = css_call(e, name, args)?;
    if !e.global {
        let passing = match args[0].k() {
            K::Num(..) => format!("Passing a number ({}) to color.{name}()", e.show(args[0])),
            _ => format!("Using color.{name}() for a Microsoft filter"),
        };
        e.say_filter(&passing, result);
    }
    Ok(result)
}

fn alpha(e: &mut Values, a: &[V]) -> R<V> {
    let a = &a[..given(a)];
    // Such as `opacity=50`.
    let microsoft = |e: &Values, v: V| {
        let K::Str(false, id) = v.k() else { return false };
        let text = e.text(id);
        let after = text.trim_start_matches(|c: char| c.is_ascii_alphabetic());
        after.len() < text.len() && after.trim_start().starts_with('=')
    };
    if !a.is_empty() && a.iter().all(|&v| microsoft(e, v)) {
        return filter(e, "alpha", a);
    }
    match a {
        [v] => {
            e.say_opacity(if e.global { "alpha" } else { "color.alpha" });
            Ok(V::Num(0, color(e, *v, "color")?.alpha))
        }
        [] if e.global => error("Missing argument $color."),
        [] => error("() isn't a valid CSS value."),
        // The message of the module counts them as one list.
        _ => error(format!("Only 1 argument allowed, but {} were passed.", if e.global { a.len() } else { 1 })),
    }
}

fn with_alpha(e: &mut Values, c: &Color, alpha: f64) -> V {
    let [r, g, b] = c.rgb();
    e.color(Color::from_rgb(r, g, b, clamp(alpha, 1.0)))
}

fn channel(e: &mut Values, a: &[V], i: usize, name: &str) -> R<V> {
    let v = color(e, a[0], "color")?.rgb()[i];
    e.say_channel(name, "rgb");
    Ok(V::Num(0, v.round()))
}

/// The result of a function that returns the channel `name`.
fn percentage(e: &mut Values, n: f64, name: &str, space: &str) -> R<V> {
    e.say_channel(name, space);
    Ok(V::Num(PERCENT, n))
}

/// The `$weight` of a mix, or `default` if it is not given.
fn weight(e: &mut Values, v: V, default: f64) -> R<f64> {
    if v.is_undef() {
        return Ok(default);
    }
    number_named(e, v, "weight")?;
    e.say_percent(v, "weight");
    bounded(e, v, "weight", 0.0, 100.0, Some("%"))
}

fn mix_colors(a: &Color, b: &Color, weight: f64) -> Color {
    let w = weight * 2.0 - 1.0;
    let distance = a.alpha - b.alpha;
    let combined = if fuzzy_eq(w * distance, -1.0) { w } else { (w + distance) / (1.0 + w * distance) };
    let w1 = (combined + 1.0) / 2.0;
    let w2 = 1.0 - w1;
    let (x, y) = (a.rgb(), b.rgb());
    let ch = |i: usize| x[i] * w1 + y[i] * w2;
    Color::from_rgb(ch(0), ch(1), ch(2), clamp(a.alpha * weight + b.alpha * (1.0 - weight), 1.0))
}

/// Adds to saturation (1) or lightness (2). The result is an HSL color.
fn shift(e: &mut Values, a: &[V], i: usize, sign: f64, function: &str) -> R<V> {
    let c = color(e, a[0], "color")?;
    let amount = bounded(e, a[1], "amount", 0.0, 100.0, None)?;
    let mut hsl = c.to(Space::Hsl);
    e.say_adjusts(function, UPDATE[4 + i], hsl.ch[i], amount * sign, 100.0);
    hsl.ch[i] = clamp(hsl.ch[i] + amount * sign, 100.0);
    Ok(e.color(hsl.to(c.space)))
}

fn fade(e: &mut Values, a: &[V], sign: f64, function: &str) -> R<V> {
    let c = color(e, a[0], "color")?;
    let amount = bounded(e, a[1], "amount", 0.0, 1.0, Some(""))?;
    e.say_adjusts(function, "alpha", c.alpha, amount * sign, 1.0);
    Ok(e.color(Color { alpha: clamp(c.alpha + amount * sign, 1.0), format: NONE, ..c }))
}

#[derive(Clone, Copy, PartialEq)]
enum Update {
    Adjust,
    Scale,
    Change,
}

fn update(e: &mut Values, a: &[V], how: Update) -> R<V> {
    let c = color(e, a[0], "color")?;
    let set = |i: usize| !a[i].is_undef();
    let (rgb, mut hsl, hwb) = (set(1) || set(2) || set(3), set(5) || set(6), set(7) || set(8));
    if !a[10].is_unset() {
        // Only where it names the space that the channels imply anyway.
        match a[10].k() {
            K::Str(false, id) if e.text(id).eq_ignore_ascii_case("rgb") && rgb && !hsl && !hwb && !set(4) => {}
            K::Str(false, id) if e.text(id).eq_ignore_ascii_case("hsl") && (hsl || set(4)) && !rgb && !hwb => {
                if set(4) && c.hsl()[1] < 1e-9 {
                    return unsupported("changing the hue of a gray with $space");
                }
                hsl = true;
            }
            _ => return unsupported("this use of $space in a color function"),
        }
    }
    if u8::from(rgb) + u8::from(hsl) + u8::from(hwb) > 1 || rgb && set(4) || how == Update::Scale && set(4) {
        return error("Parameters of different color spaces may not be passed together.");
    }
    if hwb {
        return unsupported("changing the whiteness or blackness of a color");
    }
    let mut p = [None; 11];
    for i in (1..10).filter(|&i| set(i)) {
        let name = UPDATE[i];
        if matches!(a[i].k(), K::Str(false, _)) {
            return unsupported("a missing color channel");
        }
        if how == Update::Change && !matches!(a[i].k(), K::Num(..)) {
            return error(format!("${name}: {} is not a number or unquoted \"none\".", e.show(a[i])));
        }
        p[i] = Some(if how == Update::Scale {
            let (u, _) = e.number(a[i], &format!("${name}: "))?;
            if u != PERCENT {
                return error(format!("${name}: Expected {} to have unit \"%\".", e.show(a[i])));
            }
            bounded(e, a[i], name, -100.0, 100.0, Some("%"))? / 100.0
        } else if i == 4 {
            let (u, n) = number_named(e, a[i], name)?;
            let deg = e.intern("deg");
            n * e.unit_factor(u, deg).unwrap_or(1.0)
        } else if i == 9 && how == Update::Change {
            let (u, _) = e.number(a[i], "$alpha: ")?;
            if u == PERCENT {
                bounded(e, a[i], name, 0.0, 100.0, Some("%"))? / 100.0
            } else {
                if u != 0 {
                    e.say_unit(a[i], "alpha", "%");
                }
                bounded(e, a[i], name, 0.0, 1.0, None)?
            }
        } else if i <= 3 && how == Update::Adjust {
            unit_or_percent(e, a[i], name, 255.0)?
        } else {
            let (_, n) = e.number(a[i], &format!("${name}: "))?;
            if i < 7 { of_hundred(n) } else { n }
        });
    }
    if how == Update::Change {
        for i in (1..4).filter(|&i| set(i)) {
            p[i] = Some(unit_or_percent(e, a[i], UPDATE[i], 255.0)?);
        }
    }
    // In the order in which Dart Sass looks at them.
    let order: &[usize] = match how {
        Update::Adjust => &[4, 5, 6, 9],
        Update::Change => &[5, 6, 4],
        Update::Scale => &[],
    };
    for &i in order.iter().filter(|&&i| set(i)) {
        match i {
            4 => check_angle(e, a[i], "hue"),
            9 => e.say_unitless(a[i], "alpha"),
            _ => e.say_percent(a[i], UPDATE[i]),
        }
    }
    // A channel that is already out of range may not move further out.
    let apply = |now: f64, p: Option<f64>, max: f64, clamp: (bool, bool)| match (p, how) {
        (None, _) => now,
        (Some(p), Update::Change) => p,
        (Some(p), Update::Adjust) if clamp.0 && now + p < 0.0 => (now + p).max(now.min(0.0)),
        (Some(p), Update::Adjust) if clamp.1 && now + p > max => (now + p).min(now.max(max)),
        (Some(p), Update::Adjust) => now + p,
        (Some(p), Update::Scale) if p > 0.0 => if now >= max { now } else { now + (max - now) * p },
        (Some(p), Update::Scale) => if now <= 0.0 { now } else { now + now * p },
    };
    let alpha = clamp(apply(c.alpha, p[9], 1.0, (true, true)), 1.0);
    let result = if rgb {
        let now = c.rgb();
        let [red, green, blue] = [0, 1, 2].map(|i| apply(now[i], p[i + 1], 255.0, (true, true)));
        Color::from_rgb(red, green, blue, alpha).to(c.space)
    } else if hsl || set(4) {
        let mut now = c.hsl();
        if how == Update::Change {
            now = [now[0], of_hundred(now[1]), of_hundred(now[2])];
        }
        let hue = match (p[4], how) {
            (None, _) => now[0],
            (Some(h), Update::Change) => h,
            (Some(h), _) => now[0] + h,
        };
        let s = apply(now[1], p[5], 100.0, (true, false));
        let l = apply(now[2], p[6], 100.0, (false, false));
        Color::from_hsl([hue, s, l], alpha, NONE).to(c.space)
    } else {
        Color { alpha, format: NONE, ..c }
    };
    Ok(e.color(result))
}
