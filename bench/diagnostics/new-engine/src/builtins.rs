//! Built-in functions. Every name Sass defines is listed, so an
//! unimplemented one is an error rather than plain CSS.

use crate::ast::Args;
use crate::base::*;
use crate::calc::CalcKind;
use crate::eval::{truthy, ArgList, BUILTIN, PLAIN};
use crate::value::*;
use crate::Engine;

type F = for<'a> fn(&mut Engine<'a>, &[V]) -> R<V>;

pub struct Builtin {
    pub name: &'static str,
    params: &'static [&'static str],
    /// Parameters that must be given.
    min: usize,
    /// Takes any number of further arguments.
    rest: bool,
    pub calc: Option<CalcKind>,
    f: Option<F>,
}

const fn f(name: &'static str, params: &'static [&'static str], min: usize, f: F) -> Builtin {
    Builtin { name, params, min, rest: false, calc: None, f: Some(f) }
}
const fn rest(name: &'static str, params: &'static [&'static str], min: usize, f: F) -> Builtin {
    Builtin { name, params, min, rest: true, calc: None, f: Some(f) }
}
const fn calc(name: &'static str, kind: CalcKind, f: Option<F>) -> Builtin {
    Builtin { name, params: &[], min: 1, rest: true, calc: Some(kind), f }
}
const fn no(name: &'static str) -> Builtin {
    Builtin { name, params: &[], min: 0, rest: true, calc: None, f: None }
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
    calc("abs", CalcKind::Abs, Some(|e, a| rounding(e, a, f64::abs))),
    calc("hypot", CalcKind::Other, None),
    calc("sin", CalcKind::Other, None),
    calc("cos", CalcKind::Other, None),
    calc("tan", CalcKind::Other, None),
    calc("asin", CalcKind::Other, None),
    calc("acos", CalcKind::Other, None),
    calc("atan", CalcKind::Other, None),
    calc("atan2", CalcKind::Other, None),
    calc("sqrt", CalcKind::Other, None),
    calc("exp", CalcKind::Other, None),
    calc("sign", CalcKind::Other, None),
    calc("mod", CalcKind::Other, None),
    calc("rem", CalcKind::Other, None),
    calc("pow", CalcKind::Other, None),
    calc("log", CalcKind::Other, None),
    calc("calc-size", CalcKind::Other, None),
    // Numbers.
    f("percentage", NUMBER, 1, |e, a| {
        let (u, n) = e.number(a[0], "$number: ")?;
        if u != 0 {
            return error(format!("$number: Expected {} to have no units.", e.inspect(a[0])));
        }
        Ok(V::Num(crate::syms::PERCENT, n * 100.0))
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
        let i = list_index(e, a[1], length(e, a[0]))?;
        if let V::Map(m) = a[0] {
            let entry = e.maps[m as usize].entries()[i];
            return Ok(e.list(&[entry.key, entry.value], Sep::Space, false));
        }
        let list = e.as_list(a[0]);
        Ok(list.items()[i])
    }),
    f("set-nth", &["list", "n", "value"], 3, |e, a| {
        let i = list_index(e, a[1], length(e, a[0]))?;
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
        let brackets = match a[3] {
            V::Undef => x.brackets,
            V::Str(_, id) if e.strs.get(id) == "auto" => x.brackets,
            v => truthy(v),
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
        Ok(V::Num(0, e.strs.get(id).chars().count() as f64))
    }),
    f("str-index", &["string", "substring"], 2, |e, a| {
        let s = e.strs.get(string(e, a[0], "string")?.1);
        let sub = e.strs.get(string(e, a[1], "substring")?.1);
        let before = |i: usize| if s.is_ascii() { i } else { s[..i].chars().count() };
        Ok(s.find(sub).map_or(V::Null, |i| V::Num(0, (before(i) + 1) as f64)))
    }),
    f("str-slice", &["string", "start-at", "end-at"], 2, |e, a| {
        let (quoted, id) = string(e, a[0], "string")?;
        let s = e.strs.get(id);
        let ascii = s.is_ascii();
        let len = if ascii { s.len() } else { s.chars().count() } as i64;
        let start = integer(e, a[1], "start-at")?;
        let mut end = if matches!(a[2], V::Undef) { -1 } else { integer(e, a[2], "end-at")? };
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
        let s = e.strs.get(id);
        let len = s.chars().count() as i64;
        let at = match index {
            0 => 0,
            n if n > 0 => (n - 1).min(len),
            n => (len + n + 1).max(0),
        };
        let at = s.char_indices().nth(at as usize).map_or(s.len(), |c| c.0);
        let text = format!("{}{}{}", &s[..at], e.strs.get(insert), &s[at..]);
        Ok(e.str(quoted, &text))
    }),
    f("to-upper-case", STRING, 1, |e, a| {
        let (quoted, id) = string(e, a[0], "string")?;
        let text = e.strs.get(id).to_ascii_uppercase();
        Ok(e.str(quoted, &text))
    }),
    f("to-lower-case", STRING, 1, |e, a| {
        let (quoted, id) = string(e, a[0], "string")?;
        let text = e.strs.get(id).to_ascii_lowercase();
        Ok(e.str(quoted, &text))
    }),
    no("unique-id"),
    // Introspection.
    f("type-of", &["value"], 1, |e, a| {
        Ok(V::Str(false, e.type_ids[type_index(e, a[0])]))
    }),
    f("inspect", &["value"], 1, |e, a| {
        let mut out = Vec::new();
        e.write(&mut out, a[0], true, true)?;
        let text = String::from_utf8(out).unwrap();
        Ok(e.str(false, &text))
    }),
    f("keywords", &["args"], 1, |e, a| match a[0] {
        V::List(l) if e.lists[l as usize].is_args() => {
            let k = e.lists[l as usize].keywords;
            Ok(if k == NO_KEYWORDS { e.map(&[]) } else { V::Map(k) })
        }
        v => error(format!("$args: {} is not an argument list.", e.inspect(v))),
    }),
    f("variable-exists", &["name"], 1, exists_variable),
    f("global-variable-exists", &["name", "module"], 1, |e, a| {
        if !matches!(a[1], V::Undef | V::Null) {
            return unsupported("the $module argument");
        }
        exists_variable(e, a)
    }),
    f("function-exists", &["name", "module"], 1, |e, a| {
        if !matches!(a[1], V::Undef | V::Null) {
            return unsupported("the $module argument");
        }
        e.memo_impure();
        let sym = name_of(e, a[0])?;
        Ok(V::Bool(e.find_function(sym)?.is_some_and(|f| !calc_only(f))))
    }),
    f("mixin-exists", &["name", "module"], 1, |e, a| {
        if !matches!(a[1], V::Undef | V::Null) {
            return unsupported("the $module argument");
        }
        e.memo_impure();
        let sym = name_of(e, a[0])?;
        Ok(V::Bool(e.mixin_exists(sym)?))
    }),
    f("get-function", &["name", "css", "module"], 1, |e, a| {
        if !matches!(a[2], V::Undef | V::Null) {
            return unsupported("the $module argument");
        }
        let (_, id) = string(e, a[0], "name")?;
        if !matches!(a[1], V::Undef) && truthy(a[1]) {
            return Ok(V::Func(PLAIN | id));
        }
        let sym = name_of(e, a[0])?;
        match e.find_function(sym)? {
            Some(f) if calc_only(f) => unsupported("a reference to a calculation function"),
            Some(f) => Ok(V::Func(f)),
            None => error(format!("Function not found: {}", e.strs.get(id))),
        }
    }),
    no("call"),
    no("feature-exists"),
    no("content-exists"),
    // Selectors.
    no("is-superselector"),
    no("simple-selectors"),
    no("selector-parse"),
    no("selector-nest"),
    no("selector-append"),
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
    f("red", COLOR, 1, |e, a| channel(e, a, 0)),
    f("green", COLOR, 1, |e, a| channel(e, a, 1)),
    f("blue", COLOR, 1, |e, a| channel(e, a, 2)),
    f("hue", COLOR, 1, |e, a| {
        let h = color(e, a[0], "color")?.hsl()[0];
        Ok(V::Num(e.strs.intern("deg"), h))
    }),
    f("saturation", COLOR, 1, |e, a| Ok(V::Num(crate::syms::PERCENT, color(e, a[0], "color")?.hsl()[1]))),
    f("lightness", COLOR, 1, |e, a| Ok(V::Num(crate::syms::PERCENT, color(e, a[0], "color")?.hsl()[2]))),
    f("whiteness", COLOR, 1, |e, a| Ok(V::Num(crate::syms::PERCENT, color(e, a[0], "color")?.hwb()[1]))),
    f("blackness", COLOR, 1, |e, a| Ok(V::Num(crate::syms::PERCENT, color(e, a[0], "color")?.hwb()[2]))),
    f("alpha", COLOR, 1, |e, a| {
        if let V::Str(false, id) = a[0] {
            let s = e.strs.get(id);
            let name = s.trim_start_matches(|c: char| c.is_ascii_alphabetic());
            if name.len() < s.len() && name.trim_start().starts_with('=') {
                let text = format!("alpha({s})");
                return Ok(e.str(false, &text));
            }
        }
        Ok(V::Num(0, color(e, a[0], "color")?.alpha))
    }),
    f("opacity", COLOR, 1, |e, a| match a[0] {
        V::Num(..) => css_call(e, "opacity", a),
        v if is_special(e, v) => css_call(e, "opacity", a),
        v => Ok(V::Num(0, color(e, v, "color")?.alpha)),
    }),
    f("mix", &["color1", "color2", "weight", "method"], 2, |e, a| {
        if !matches!(a[3], V::Undef | V::Null) {
            return unsupported("mix() with a $method");
        }
        let (x, y) = (color(e, a[0], "color1")?, color(e, a[1], "color2")?);
        let weight = if matches!(a[2], V::Undef) { 50.0 } else { bounded(e, a[2], "weight", 0.0, 100.0)? };
        let c = mix_colors(&x, &y, weight / 100.0);
        Ok(e.color(c))
    }),
    f("lighten", AMOUNT, 2, |e, a| shift(e, a, 2, 1.0)),
    f("darken", AMOUNT, 2, |e, a| shift(e, a, 2, -1.0)),
    f("saturate", AMOUNT, 1, |e, a| {
        if matches!(a[1], V::Undef) {
            if !is_special(e, a[0]) {
                e.number(a[0], "$amount: ")?;
            }
            return css_call(e, "saturate", &a[..1]);
        }
        shift(e, a, 1, 1.0)
    }),
    f("desaturate", AMOUNT, 2, |e, a| shift(e, a, 1, -1.0)),
    f("adjust-hue", &["color", "degrees"], 2, |e, a| {
        let c = color(e, a[0], "color")?;
        let degrees = angle(e, a[1], "degrees")?;
        let mut hsl = c.to(Space::Hsl);
        hsl.ch[0] = (hsl.ch[0] + degrees).rem_euclid(360.0);
        Ok(e.color(hsl.to(c.space)))
    }),
    f("complement", &["color", "space"], 1, |e, a| {
        if !matches!(a[1], V::Undef | V::Null) {
            return unsupported("complement() with a $space");
        }
        let c = color(e, a[0], "color")?;
        let mut hsl = c.to(Space::Hsl);
        hsl.ch[0] = (hsl.ch[0] + 180.0).rem_euclid(360.0);
        Ok(e.color(hsl.to(c.space)))
    }),
    f("grayscale", COLOR, 1, |e, a| {
        if matches!(a[0], V::Num(..)) || is_special(e, a[0]) {
            return css_call(e, "grayscale", a);
        }
        let c = color(e, a[0], "color")?;
        let mut hsl = c.to(Space::Hsl);
        hsl.ch[1] = 0.0;
        Ok(e.color(hsl.to(c.space)))
    }),
    f("invert", &["color", "weight", "space"], 1, |e, a| {
        if !matches!(a[2], V::Undef | V::Null) {
            return unsupported("invert() with a $space");
        }
        if matches!(a[0], V::Num(..)) || is_special(e, a[0]) {
            if !matches!(a[1], V::Undef) {
                return error("Only one argument may be passed to the plain-CSS invert() function.");
            }
            return css_call(e, "invert", &a[..1]);
        }
        let weight = if matches!(a[1], V::Undef) { 100.0 } else { bounded(e, a[1], "weight", 0.0, 100.0)? };
        let c = color(e, a[0], "color")?;
        if weight == 0.0 {
            return Ok(a[0]);
        }
        if c.space != Space::Rgb {
            return unsupported("invert() of a color that isn't RGB");
        }
        let mut inverse = c;
        inverse.ch = c.ch.map(|v| 255.0 - v);
        inverse.format = NONE;
        let result = if weight == 100.0 { inverse } else { mix_colors(&inverse, &c, weight / 100.0) };
        Ok(e.color(result))
    }),
    f("opacify", AMOUNT, 2, |e, a| fade(e, a, 1.0)),
    f("fade-in", AMOUNT, 2, |e, a| fade(e, a, 1.0)),
    f("transparentize", AMOUNT, 2, |e, a| fade(e, a, -1.0)),
    f("fade-out", AMOUNT, 2, |e, a| fade(e, a, -1.0)),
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
    f("math.div", &["number1", "number2"], 2, |e, a| {
        if !matches!((a[0], a[1]), (V::Num(..), V::Num(..))) {
            return unsupported("math.div() with something other than numbers");
        }
        e.binary(crate::ast::Op::Div, a[0], a[1])
    }),
    f("math.round", NUMBER, 1, |e, a| rounding(e, a, f64::round)),
    f("math.abs", NUMBER, 1, |e, a| rounding(e, a, f64::abs)),
    rest("math.min", &[], 1, |e, a| extreme(e, a, true)),
    rest("math.max", &[], 1, |e, a| extreme(e, a, false)),
    rest("map.set", &["map", "key"], 3, |e, a| {
        let map = the_map(e, a[0], "map")?;
        let entry = e.entry(a[a.len() - 2], a[a.len() - 1]);
        if a.len() == 3 {
            return Ok(e.map_merge(map, &[entry]));
        }
        let V::Map(last) = e.map(&[entry]) else { unreachable!() };
        let last = e.maps[last as usize];
        merge_at(e, map, &a[1..a.len() - 2], last)
    }),
    f("color.channel", &["color", "channel", "space"], 2, |e, a| {
        let c = color(e, a[0], "color")?;
        let V::Str(true, name) = a[1] else {
            return error(format!("$channel: Expected {} to be a quoted string.", e.inspect(a[1])));
        };
        let space = match a[2] {
            V::Undef | V::Null => c.space,
            V::Str(false, id) => match e.strs.get(id).to_ascii_lowercase().as_str() {
                "rgb" => Space::Rgb,
                "hsl" => Space::Hsl,
                "hwb" => Space::Hwb,
                _ => return unsupported("this color space"),
            },
            v => return error(format!("$space: Expected {} to be an unquoted string.", e.inspect(v))),
        };
        let name = e.strs.get(name);
        if name == "alpha" {
            return Ok(V::Num(0, c.alpha));
        }
        let names = match space {
            Space::Rgb => ["red", "green", "blue"],
            Space::Hsl => ["hue", "saturation", "lightness"],
            Space::Hwb => ["hue", "whiteness", "blackness"],
        };
        let Some(i) = names.iter().position(|n| *n == name) else {
            return error(format!("$channel: Color {} doesn't have a channel named \"{name}\".", e.inspect(a[0])));
        };
        let v = if space == c.space { c.ch[i] } else { c.to(space).ch[i] };
        Ok(match (space, i) {
            (Space::Rgb, _) => V::Num(0, v),
            (_, 0) => V::Num(e.strs.intern("deg"), v),
            // In this order, as Dart Sass rounds.
            _ => V::Num(crate::syms::PERCENT, v * 100.0 / 100.0),
        })
    }),
    f("color.alpha", COLOR, 1, |e, a| match a[0] {
        V::Color(c) => Ok(V::Num(0, e.colors[c as usize].alpha)),
        _ => unsupported("color.alpha() without a color"),
    }),
    f("color.grayscale", COLOR, 1, |e, a| match a[0] {
        V::Color(_) => named(e, "grayscale", a),
        _ => unsupported("color.grayscale() without a color"),
    }),
    f("color.invert", &["color", "weight", "space"], 1, |e, a| match a[0] {
        V::Color(_) => named(e, "invert", a),
        _ => unsupported("color.invert() without a color"),
    }),
];

/// Calls the global function of that name.
fn named(e: &mut Engine, name: &str, a: &[V]) -> R<V> {
    BUILTINS.iter().find(|b| b.name == name).and_then(|b| b.f).unwrap()(e, a)
}

const UPDATE: &[&str] = &[
    "color", "red", "green", "blue", "hue", "saturation", "lightness", "whiteness", "blackness", "alpha", "space",
];

/// Defined only as a calculation, so Sass does not count it as a function.
fn calc_only(f: u32) -> bool {
    f & BUILTIN != 0 && BUILTINS[(f & !BUILTIN) as usize].f.is_none() && BUILTINS[(f & !BUILTIN) as usize].calc.is_some()
}

impl<'a> Engine<'a> {
    pub fn memo_impure(&mut self) {
        self.memo.impure += 1;
    }

    pub fn call_builtin(&mut self, index: u32, args: &Args) -> R<V> {
        let b = &BUILTINS[index as usize];
        let count = args.len as usize;
        if args.named_len > 0 && args.rest == NONE && count >= 1 && count >= b.min {
            if let Some(v) = self.call_named(b, args)? {
                return Ok(v);
            }
        }
        if args.named_len > 0 || args.rest != NONE || count > 8 || b.params.len() > 8 || b.f.is_none() {
            let list = self.arg_list_of(args)?;
            return self.call_builtin_list(index, list);
        }
        let mut values = [V::Undef; 8];
        for i in 0..count {
            let v = self.operand(self.ast.extra[args.start as usize + i])?;
            values[i] = self.unslash(v);
        }
        if count > b.params.len() && !b.rest || count < b.min {
            return self.wrong_count(b, count);
        }
        match b.f {
            Some(f) => f(self, &values[..b.params.len().max(count)]),
            None => unsupported(format!("{}()", b.name)),
        }
    }

    /// Every required argument by position and others by name, the usual form
    /// of the color functions. None, before it evaluates anything, if it is not this
    /// simple.
    fn call_named(&mut self, b: &Builtin, args: &Args) -> R<Option<V>> {
        let Some(f) = b.f else { return Ok(None) };
        let named = args.named as usize;
        let count = args.len as usize;
        let mut places = [0; 4];
        if args.named_len > 4 || count > b.params.len() || b.rest || b.params.len() > 12 || matches!(b.name, "rgb" | "rgba" | "hsl" | "hsla" | "saturate") {
            return Ok(None);
        }
        for i in 0..args.named_len as usize {
            let name = self.strs.get(self.ast.extra[named + i * 2]);
            match b.params.iter().position(|p| *p == name) {
                Some(at) if at >= count && !places[..i].contains(&at) => places[i] = at,
                _ => return Ok(None),
            }
        }
        let mut values = [V::Undef; 12];
        for i in 0..count {
            let v = self.operand(self.ast.extra[args.start as usize + i])?;
            values[i] = self.unslash(v);
        }
        for i in 0..args.named_len as usize {
            let v = self.operand(self.ast.extra[named + i * 2 + 1])?;
            values[places[i]] = self.unslash(v);
        }
        if count > 1 && b.params.len() == UPDATE.len() {
            return error("Only one positional argument is allowed. All other arguments must be passed by name.");
        }
        f(self, &values[..b.params.len()]).map(Some)
    }

    fn wrong_count(&self, b: &Builtin, count: usize) -> R<V> {
        if b.f.is_none() {
            return unsupported(format!("{}()", b.name));
        }
        if count < b.min {
            return error(format!("Missing argument in {}().", b.name));
        }
        error(format!("Only {} arguments allowed, but {count} were passed.", b.params.len()))
    }

    pub fn call_builtin_list(&mut self, index: u32, mut list: ArgList) -> R<V> {
        let b = &BUILTINS[index as usize];
        if b.name == "call" {
            if list.pos.is_empty() {
                return unsupported("call() with a named function argument");
            }
            return match list.pos.remove(0) {
                V::Func(f) => self.call_value(f, list),
                v => unsupported(format!("call() with {}", self.inspect(v))),
            };
        }
        let Some(f) = b.f else { return unsupported(format!("{}()", b.name)) };
        let mut values = list.pos;
        let mut given = values.len();
        if given == 1 && list.named.len() == 1 && matches!(b.name, "rgb" | "rgba") && self.strs.get(list.named[0].0) == "alpha" {
            // The form that takes a color.
            values.push(list.named.pop().unwrap().1);
            given = 2;
        }
        if given > b.params.len() && !b.rest {
            return self.wrong_count(b, given);
        }
        if values.len() < b.params.len() {
            values.resize(b.params.len(), V::Undef);
        }
        for (sym, v) in list.named {
            let name = self.strs.get(sym);
            let Some(at) = b.params.iter().position(|p| *p == name) else {
                let color = b.params.first().is_some_and(|p| *p == "color") || matches!(b.name, "rgb" | "rgba" | "hsl" | "hsla");
                if color || b.name == "map-merge" || b.rest {
                    return unsupported(format!("{}() with an argument named ${name}", b.name));
                }
                return error(format!("No parameter named ${name}."));
            };
            if at < given {
                return error(format!("Argument ${name} was passed both by position and by name."));
            }
            values[at] = v;
        }
        if b.params[..b.min.min(b.params.len())].iter().zip(&values).any(|(_, v)| matches!(v, V::Undef))
            || values.len() < b.min
        {
            if b.name == "saturate" {
                return unsupported("saturate() with a named argument");
            }
            return self.wrong_count(b, 0);
        }
        if given > 1 && b.params.len() == UPDATE.len() {
            return error("Only one positional argument is allowed. All other arguments must be passed by name.");
        }
        f(self, &values)
    }
}

// ---- argument helpers ----------------------------------------------------

fn string(e: &Engine, v: V, name: &str) -> R<(bool, u32)> {
    match v {
        V::Str(q, id) => Ok((q, id)),
        v => error(format!("${name}: {} is not a string.", e.inspect(v))),
    }
}

/// A name argument as variables and functions go by it.
fn name_of(e: &mut Engine, v: V) -> R<u32> {
    let (_, id) = string(e, v, "name")?;
    let s = e.strs.get(id);
    Ok(if s.contains('_') { e.strs.intern(&s.replace('_', "-")) } else { id })
}

fn exists_variable(e: &mut Engine, a: &[V]) -> R<V> {
    e.memo_impure();
    let sym = name_of(e, a[0])?;
    Ok(V::Bool(e.global_exists(sym)?))
}

fn color(e: &Engine, v: V, name: &str) -> R<Color> {
    match v {
        V::Color(c) => Ok(e.colors[c as usize]),
        v => error(format!("${name}: {} is not a color.", e.inspect(v))),
    }
}

/// The unit and value of a number argument.
fn number_named(e: &Engine, v: V, name: &str) -> R<(u32, f64)> {
    match v {
        V::Num(u, n) => Ok((u, n)),
        v => e.number(v, &format!("${name}: ")),
    }
}

fn integer(e: &Engine, v: V, name: &str) -> R<i64> {
    let (u, n) = number_named(e, v, name)?;
    if u != 0 {
        return error(format!("${name}: Expected {} to have no units.", e.inspect(v)));
    }
    match fuzzy_int(n) {
        Some(i) => Ok(i),
        None => error(format!("${name}: {} is not an int.", e.inspect(v))),
    }
}

/// A number within bounds, whatever its unit.
fn bounded(e: &Engine, v: V, name: &str, min: f64, max: f64) -> R<f64> {
    let (_, n) = number_named(e, v, name)?;
    if fuzzy_eq(n, min) {
        return Ok(min);
    }
    if fuzzy_eq(n, max) {
        return Ok(max);
    }
    if !(min..=max).contains(&n) {
        return error(format!("${name}: Expected {} to be within {min} and {max}.", e.inspect(v)));
    }
    Ok(n)
}

fn angle(e: &mut Engine, v: V, name: &str) -> R<f64> {
    let (u, n) = number_named(e, v, name)?;
    let deg = e.strs.intern("deg");
    Ok(n * e.unit_factor(u, deg).unwrap_or(1.0))
}

fn length(e: &Engine, v: V) -> u32 {
    match v {
        V::List(l) => e.lists[l as usize].len,
        V::Map(m) => e.maps[m as usize].len,
        _ => 1,
    }
}

fn list_index(e: &Engine, n: V, len: u32) -> R<usize> {
    let (_, value) = e.number(n, "$n: ")?;
    let Some(i) = fuzzy_int(value) else {
        return error(format!("$n: {} is not an int.", e.inspect(n)));
    };
    if i == 0 {
        return error("$n: List index may not be 0.");
    }
    if i.unsigned_abs() > u64::from(len) {
        return error(format!("$n: Invalid index {} for a list with {len} elements.", e.inspect(n)));
    }
    Ok(if i > 0 { i - 1 } else { i + i64::from(len) } as usize)
}

fn separator(e: &Engine, v: V, auto: Sep) -> R<Sep> {
    let V::Str(_, id) = v else {
        return match v {
            V::Undef => Ok(auto),
            v => error(format!("$separator: {} is not a string.", e.inspect(v))),
        };
    };
    match e.strs.get(id) {
        "auto" => Ok(auto),
        "comma" => Ok(Sep::Comma),
        "space" => Ok(Sep::Space),
        "slash" => Ok(Sep::Slash),
        _ => error("$separator: Must be \"space\", \"comma\", \"slash\", or \"auto\"."),
    }
}

pub const TYPES: [&str; 11] =
    ["null", "bool", "number", "string", "color", "arglist", "list", "map", "calculation", "function", "mixin"];

/// Which of `TYPES` a value has.
pub fn type_index(e: &Engine, v: V) -> usize {
    match v {
        V::Undef | V::Null => 0,
        V::Bool(_) => 1,
        V::Num(..) | V::Slash(_) => 2,
        V::Str(..) => 3,
        V::Color(_) => 4,
        V::List(l) if e.lists[l as usize].is_args() => 5,
        V::List(_) => 6,
        V::Map(_) => 7,
        V::Calc(_) | V::CalcOp(_) => 8,
        V::Func(_) => 9,
        V::Mixin(_) => 10,
    }
}

pub fn the_map(e: &Engine, v: V, name: &str) -> R<Map> {
    match e.as_map(v) {
        Some(m) => Ok(m),
        None => error(format!("${name}: {} is not a map.", e.inspect(v))),
    }
}

/// `map-get($map, $keys...)`.
fn map_path(e: &Engine, a: &[V]) -> R<Option<V>> {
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

fn merge_at(e: &mut Engine, map: Map, keys: &[V], other: Map) -> R<V> {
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

fn extreme(e: &mut Engine, a: &[V], min: bool) -> R<V> {
    let mut best = e.number(a[0], "")?;
    for &v in &a[1..] {
        let (u, n) = e.number(v, "")?;
        if !e.unit_compatible(best.0, u) {
            return error(format!("Incompatible units {} and {}.", e.unit_string(u), e.unit_string(best.0)));
        }
        let other = if best.0 == 0 || u == 0 { n } else { n * e.unit_factor(u, best.0).unwrap() };
        if if min { fuzzy_lt(other, best.1) } else { fuzzy_lt(best.1, other) } {
            best = (u, n);
        }
    }
    Ok(V::Num(best.0, best.1))
}

fn rounding(e: &mut Engine, a: &[V], op: fn(f64) -> f64) -> R<V> {
    if a.len() > 1 {
        return error("Only 1 argument allowed.");
    }
    let (u, n) = e.number(a[0], "$number: ")?;
    if !n.is_finite() {
        return unsupported("rounding a number that isn't finite");
    }
    Ok(V::Num(u, op(n)))
}

// ---- colors ---------------------------------------------------------------

fn css_call(e: &mut Engine, name: &str, args: &[V]) -> R<V> {
    let mark = e.scratch.len();
    e.scratch.extend_from_slice(name.as_bytes());
    e.scratch.push(b'(');
    for (i, &v) in args.iter().enumerate() {
        if i > 0 {
            e.scratch.extend_from_slice(b", ");
        }
        e.scratch_write(v, true)?;
    }
    e.scratch.push(b')');
    Ok(V::Str(false, e.scratch_done(mark)))
}

fn is_var(e: &Engine, v: V) -> bool {
    matches!(v, V::Str(false, id) if starts(e.strs.get(id), "var("))
}

fn starts(s: &str, prefix: &str) -> bool {
    s.get(..prefix.len()).is_some_and(|p| p.eq_ignore_ascii_case(prefix))
}

/// Text or a calculation that only the browser can resolve to a number.
fn is_special(e: &Engine, v: V) -> bool {
    match v {
        V::Calc(_) => true,
        V::Str(false, id) => {
            let s = e.strs.get(id);
            ["calc(", "var(", "env(", "min(", "max(", "clamp(", "attr(", "if("].iter().any(|p| starts(s, p))
        }
        _ => false,
    }
}

fn unit_or_percent(e: &Engine, v: V, name: &str, max: f64) -> R<f64> {
    let (u, n) = number_named(e, v, name)?;
    match u {
        0 => Ok(n),
        crate::syms::PERCENT => Ok(n * max / 100.0),
        _ => error(format!("${name}: Expected {} to have unit \"%\" or no units.", e.inspect(v))),
    }
}

fn clamp(n: f64, max: f64) -> f64 {
    if n.is_nan() { 0.0 } else { n.clamp(0.0, max) }
}

/// Splits `rgb(1 2 3 / 4)` into arguments, or finds that it stays CSS.
fn channels(e: &mut Engine, v: V, name: &str) -> R<Result<Vec<V>, V>> {
    let css = |e: &mut Engine| Ok(Err(css_call(e, name, &[v])?));
    if is_var(e, v) {
        return css(e);
    }
    let mut list = e.as_list(v);
    let mut alpha = None;
    if list.sep == Sep::Slash {
        if list.len != 2 {
            return error("Only 2 slash-separated elements allowed.");
        }
        alpha = Some(list.items()[1]);
        if is_var(e, list.items()[0]) {
            return css(e);
        }
        list = e.as_list(list.items()[0]);
    }
    if list.sep == Sep::Comma || list.brackets {
        return error("$channels must be an unbracketed, space-separated list.");
    }
    let mut out = list.items().to_vec();
    if out.iter().any(|&v| matches!(v, V::Str(false, id) if e.strs.get(id).contains('/') || ["none", "from"].iter().any(|w| e.strs.get(id).eq_ignore_ascii_case(w)))) {
        return unsupported(format!("this form of {name}()"));
    }
    if out.len() > 3 {
        return error("Only 3 elements allowed.");
    }
    if out.len() < 3 {
        if out.iter().any(|&v| is_special(e, v)) {
            return css(e);
        }
        return error("Missing channel.");
    }
    if let V::Slash(s) = out[2] {
        let (left, right) = (e.slashes[s as usize].left, e.slashes[s as usize].right);
        out[2] = left;
        out.push(right);
    } else {
        out.extend(alpha);
    }
    Ok(Ok(out.into_iter().map(|v| e.unslash(v)).collect()))
}

fn given(a: &[V]) -> usize {
    a.iter().position(|v| matches!(v, V::Undef)).unwrap_or(a.len())
}

fn rgb(e: &mut Engine, a: &[V], name: &str) -> R<V> {
    let count = given(a);
    if a[count..].iter().any(|v| !matches!(v, V::Undef)) {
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
        if is_var(e, a[0]) || is_var(e, a[1]) && !matches!(a[0], V::Color(_)) {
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
    let mut ch = [0.0; 3];
    for (i, n) in ["red", "green", "blue"].into_iter().enumerate() {
        ch[i] = clamp(unit_or_percent(e, a[i], n, 255.0)?, 255.0);
    }
    let alpha = if a.len() > 3 { clamp(unit_or_percent(e, a[3], "alpha", 1.0)?, 1.0) } else { 1.0 };
    Ok(e.color(Color { space: Space::Rgb, ch, alpha, format: FORMAT_FN }))
}

fn hsl(e: &mut Engine, a: &[V], name: &str) -> R<V> {
    let count = given(a);
    if a[count..].iter().any(|v| !matches!(v, V::Undef)) {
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
    let hue = angle(e, a[0], "hue")?.rem_euclid(360.0);
    let (_, s) = e.number(a[1], "$saturation: ")?;
    let (_, l) = e.number(a[2], "$lightness: ")?;
    let alpha = if a.len() > 3 { clamp(unit_or_percent(e, a[3], "alpha", 1.0)?, 1.0) } else { 1.0 };
    let s = if s.is_nan() { 0.0 } else { s.max(0.0) };
    Ok(e.color(Color { space: Space::Hsl, ch: [hue, s, l], alpha, format: FORMAT_FN }))
}

fn with_alpha(e: &mut Engine, c: &Color, alpha: f64) -> V {
    let [r, g, b] = c.rgb().map(|v| v.clamp(0.0, 255.0));
    e.color(Color::from_rgb(r, g, b, clamp(alpha, 1.0)))
}

fn channel(e: &mut Engine, a: &[V], i: usize) -> R<V> {
    let v = color(e, a[0], "color")?.rgb()[i];
    Ok(V::Num(0, fuzzy_round(v).clamp(0.0, 255.0)))
}

fn mix_colors(a: &Color, b: &Color, weight: f64) -> Color {
    let w = weight * 2.0 - 1.0;
    let distance = a.alpha - b.alpha;
    let combined = if fuzzy_eq(w * distance, -1.0) { w } else { (w + distance) / (1.0 + w * distance) };
    let w1 = (combined + 1.0) / 2.0;
    let w2 = 1.0 - w1;
    let (x, y) = (a.rgb(), b.rgb());
    let ch = |i: usize| (x[i] * w1 + y[i] * w2).clamp(0.0, 255.0);
    Color::from_rgb(ch(0), ch(1), ch(2), (a.alpha * weight + b.alpha * (1.0 - weight)).clamp(0.0, 1.0))
}

/// Adds to saturation (1) or lightness (2). The result is an HSL color.
fn shift(e: &mut Engine, a: &[V], i: usize, sign: f64) -> R<V> {
    let c = color(e, a[0], "color")?;
    let amount = bounded(e, a[1], "amount", 0.0, 100.0)?;
    let mut hsl = c.to(Space::Hsl);
    hsl.ch[i] = (hsl.ch[i] + amount * sign).clamp(0.0, 100.0);
    Ok(e.color(hsl.to(c.space)))
}

fn fade(e: &mut Engine, a: &[V], sign: f64) -> R<V> {
    let c = color(e, a[0], "color")?;
    let amount = bounded(e, a[1], "amount", 0.0, 1.0)?;
    Ok(with_alpha(e, &c, (c.alpha + amount * sign).clamp(0.0, 1.0)))
}

#[derive(Clone, Copy, PartialEq)]
enum Update {
    Adjust,
    Scale,
    Change,
}

fn update(e: &mut Engine, a: &[V], how: Update) -> R<V> {
    let c = color(e, a[0], "color")?;
    let set = |i: usize| !matches!(a[i], V::Undef);
    let (rgb, mut hsl, hwb) = (set(1) || set(2) || set(3), set(5) || set(6), set(7) || set(8));
    if !matches!(a[10], V::Undef | V::Null) {
        // Only where it names the space that the channels imply anyway.
        match a[10] {
            V::Str(false, id) if e.strs.get(id).eq_ignore_ascii_case("rgb") && rgb && !hsl && !hwb && !set(4) => {}
            V::Str(false, id) if e.strs.get(id).eq_ignore_ascii_case("hsl") && (hsl || set(4)) && !rgb && !hwb => {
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
        if matches!(a[i], V::Str(false, _)) {
            return unsupported("a missing color channel");
        }
        p[i] = Some(if how == Update::Scale {
            let (u, _) = e.number(a[i], &format!("${name}: "))?;
            if u != crate::syms::PERCENT {
                return error(format!("${name}: Expected {} to have unit \"%\".", e.inspect(a[i])));
            }
            bounded(e, a[i], name, -100.0, 100.0)? / 100.0
        } else if i == 4 {
            angle(e, a[i], name)?
        } else if i == 9 && how == Update::Change {
            let (u, _) = e.number(a[i], "$alpha: ")?;
            if u == crate::syms::PERCENT {
                bounded(e, a[i], name, 0.0, 100.0)? / 100.0
            } else {
                bounded(e, a[i], name, 0.0, 1.0)?
            }
        } else {
            e.number(a[i], &format!("${name}: "))?.1
        });
    }
    let apply = |now: f64, p: Option<f64>, max: f64| match (p, how) {
        (None, _) => now,
        (Some(p), Update::Change) => p,
        (Some(p), Update::Adjust) => now + p,
        (Some(p), Update::Scale) => now + if p > 0.0 { (max - now) * p } else { now * p },
    };
    let alpha = apply(c.alpha, p[9], 1.0).clamp(0.0, 1.0);
    let result = if rgb {
        let ch = c.rgb();
        let mut out = [0.0; 3];
        for i in 0..3 {
            out[i] = apply(ch[i], p[i + 1], 255.0);
            if how == Update::Adjust {
                out[i] = out[i].clamp(0.0, 255.0);
            }
        }
        Color::from_rgb(out[0], out[1], out[2], alpha)
    } else if hsl || set(4) {
        let now = c.hsl();
        let mut hue = match (p[4], how) {
            (None, _) => now[0],
            (Some(h), Update::Change) => h,
            (Some(h), _) => now[0] + h,
        };
        let mut s = apply(now[1], p[5], 100.0);
        if s < 0.0 {
            if how == Update::Adjust {
                s = 0.0;
            } else {
                s = -s;
                hue += 180.0;
            }
        }
        let l = apply(now[2], p[6], 100.0);
        let hsl = Color { space: Space::Hsl, ch: [hue, s, l], alpha, format: NONE };
        if c.space == Space::Hsl { hsl } else { hsl.to(c.space) }
    } else if set(9) {
        Color { alpha, format: if c.format == FORMAT_FN { FORMAT_FN } else { NONE }, ..c }
    } else {
        return Ok(a[0]);
    };
    Ok(e.color(result))
}
