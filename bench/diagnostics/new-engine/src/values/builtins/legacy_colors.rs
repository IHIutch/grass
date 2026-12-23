//! Functions for RGB, HSL and HWB colors that Dart Sass deprecates in favor of
//! `color.channel()`, `color.adjust()` and `color.scale()`, and filters of CSS
//! that share a name with a function of Sass. Nothing else uses these.

use super::colors::{color, with_unit};
use super::*;

/// Fails for a color of another space. The function is called `function`, and
/// `instead` does the same.
fn check_legacy(c: &Color, function: &str, instead: &str) -> R<()> {
    if c.space.is_legacy() {
        return Ok(());
    }
    error(format!("{function}() is only supported for legacy colors. Please use color.{instead}."))
}

const WITH_SPACE: &str = "() instead with an explicit $space argument";

/// Channel `i` of a color in `space`.
pub fn channel(e: &mut Values, a: &[V], space: Space, i: usize) -> R<V> {
    let c = color(e, a[0], "color")?;
    let channel = &space.channels()[i];
    check_legacy(&c, &format!("color.{}", channel.name), &format!("channel{WITH_SPACE}"))?;
    let n = c.to(space).ch[i];
    e.say_channel(channel.name, space.name());
    Ok(with_unit(e, if space == Space::Rgb { n.round() } else { n }, channel))
}

/// Text or a number that `alpha()`, `opacity()`, `invert()`, `grayscale()` or
/// `saturate()` leaves to CSS.
pub fn filter(e: &mut Values, name: &str, args: &[V]) -> R<V> {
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

pub fn alpha(e: &mut Values, a: &[V]) -> R<V> {
    let given = a.iter().position(|v| v.is_undef()).unwrap_or(a.len());
    // Such as `opacity=50`.
    let microsoft = |e: &Values, v: V| {
        let K::Str(false, id) = v.k() else { return false };
        let text = e.text(id);
        let after = text.trim_start_matches(|c: char| c.is_ascii_alphabetic());
        after.len() < text.len() && after.trim_start().starts_with('=')
    };
    let a = &a[..given];
    if !a.is_empty() && a.iter().all(|&v| microsoft(e, v)) {
        return filter(e, "alpha", a);
    }
    let name = if e.global { "alpha" } else { "color.alpha" };
    match a {
        [v] => {
            if let K::Color(c) = v.k() {
                check_legacy(&e.color_at(c), name, "channel() instead")?;
            }
            e.say_opacity(name);
            Ok(V::Num(0, color(e, *v, "color")?.alpha))
        }
        [] if e.global => error("Missing argument $color."),
        [] => error("() isn't a valid CSS value."),
        // The message of the module counts them as one list.
        _ => error(format!("Only 1 argument allowed, but {} were passed.", if e.global { a.len() } else { 1 })),
    }
}

pub fn opacity(e: &mut Values, a: &[V]) -> R<V> {
    if matches!(a[0].k(), K::Num(..)) || e.global && is_special(e, a[0]) {
        return filter(e, "opacity", a);
    }
    if e.global {
        e.say_global("color", "opacity");
    } else {
        e.say_opacity("color.opacity");
    }
    Ok(V::Num(0, color(e, a[0], "color")?.alpha))
}

/// `sass:color` has these functions only to say what replaces them.
fn removed<T>(e: &Values, a: &[V], function: &str, channel: &str, sign: f64) -> R<T> {
    let (c, amount) = (e.show(a[0]), e.show(a[1]));
    let minus = if sign < 0.0 { "-" } else { "" };
    error(format!(
        "The function {function}() isn't in the sass:color module.\n\nRecommendation: color.adjust({c}, ${channel}: \
         {minus}{amount})\n\nMore info: https://sass-lang.com/documentation/functions/color#{function}"
    ))
}

/// Adds to the saturation (1) or lightness (2) of a color in HSL.
pub fn shift(e: &mut Values, a: &[V], i: usize, sign: f64, function: &str) -> R<V> {
    let channel = Space::Hsl.channels()[i].name;
    if !e.global {
        return removed(e, a, function, channel, sign);
    }
    let c = color(e, a[0], "color")?;
    number_named(e, a[1], "amount")?;
    check_legacy(&c, function, &format!("adjust{WITH_SPACE}"))?;
    let amount = bounded(e, a[1], "amount", 0.0, 100.0, None)?;
    let mut ch = c.to(Space::Hsl).ch;
    e.say_adjusts(function, channel, ch[i], amount * sign, 100.0);
    ch[i] = clamp(ch[i] + amount * sign, 0.0, 100.0);
    Ok(e.color(Color::new(Space::Hsl, ch, 0, c.alpha).to(c.space)))
}

pub fn saturate(e: &mut Values, a: &[V]) -> R<V> {
    if a[1].is_undef() {
        if !is_special(e, a[0]) {
            e.number(a[0], "$amount: ")?;
        }
        return css_call(e, "saturate", &a[..1]);
    }
    e.say_global("color", "adjust");
    shift(e, a, 1, 1.0, "saturate")
}

pub fn adjust_hue(e: &mut Values, a: &[V]) -> R<V> {
    if !e.global {
        return removed(e, a, "adjust-hue", "hue", 1.0);
    }
    let c = color(e, a[0], "color")?;
    let degrees = angle(e, a[1], "degrees")?;
    check_legacy(&c, "adjust-hue", &format!("adjust{WITH_SPACE}"))?;
    e.say_adjust_hue(degrees);
    let [h, s, l] = c.to(Space::Hsl).ch;
    Ok(e.color(Color::new(Space::Hsl, [h + degrees, s, l], 0, c.alpha).to(c.space)))
}

/// Adds to the alpha of a color.
pub fn fade(e: &mut Values, a: &[V], sign: f64, function: &str) -> R<V> {
    if !e.global {
        return removed(e, a, function, "alpha", sign);
    }
    let c = color(e, a[0], "color")?;
    number_named(e, a[1], "amount")?;
    check_legacy(&c, function, &format!("adjust{WITH_SPACE}"))?;
    let amount = bounded(e, a[1], "amount", 0.0, 1.0, Some(""))?;
    e.say_adjusts(function, "alpha", c.alpha, amount * sign, 1.0);
    Ok(e.color(Color::new(c.space, c.ch, 0, c.alpha + amount * sign)))
}
