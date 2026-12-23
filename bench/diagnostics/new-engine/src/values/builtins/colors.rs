//! The functions of `sass:color`, and those of CSS that make a color.

use super::*;

pub fn color(e: &Values, v: V, name: &str) -> R<Color> {
    match v.k() {
        K::Color(c) => Ok(e.color_at(c)),
        _ => error(format!("${name}: {} is not a color.", e.show(v))),
    }
}

fn unquoted<'a>(e: &Values<'a>, v: V, name: &str) -> R<&'a str> {
    match string(e, v, name)? {
        (false, id) => Ok(e.text(id)),
        _ => error(format!("${name}: Expected {} to be an unquoted string.", e.show(v))),
    }
}

fn space_named(name: &str, argument: &str) -> R<Space> {
    Space::named(name).map_or_else(|| error(format!("${argument}: Unknown color space \"{name}\".")), Ok)
}

/// The space of an argument that must be one.
fn space(e: &Values, v: V) -> R<Space> {
    space_named(unquoted(e, v, "space")?, "space")
}

/// The first argument, in the space of another if that is given.
fn in_space(e: &Values, c: V, space: V) -> R<Color> {
    let c = color(e, c, "color")?;
    Ok(if space.is_unset() { c } else { c.to(self::space(e, space)?) })
}

fn channel_name<'a>(e: &Values<'a>, v: V) -> R<&'a str> {
    match string(e, v, "channel")? {
        (true, id) => Ok(e.text(id)),
        _ => error(format!("$channel: Expected {} to be a quoted string.", e.show(v))),
    }
}

/// How messages show a color.
fn show(e: &mut Values, c: &Color) -> String {
    let c = e.color(*c);
    e.show(c)
}

/// The index of a channel. None for alpha.
fn find_channel(e: &mut Values, c: &Color, name: V) -> R<Option<usize>> {
    let name = channel_name(e, name)?;
    match c.space.channels().iter().position(|c| c.name == name) {
        None if name != "alpha" => {
            error(format!("$channel: Color {} doesn't have a channel named \"{name}\".", show(e, c)))
        }
        found => Ok(found),
    }
}

// ---- parts of a color ----------------------------------------------------

pub fn space_of(e: &mut Values, a: &[V]) -> R<V> {
    let name = color(e, a[0], "color")?.space.name();
    Ok(e.str(false, name))
}

pub fn to_space(e: &mut Values, a: &[V]) -> R<V> {
    let c = color(e, a[0], "color")?.complete_in(space(e, a[1])?);
    Ok(e.color(c))
}

pub fn is_legacy(e: &mut Values, a: &[V]) -> R<V> {
    Ok(V::Bool(color(e, a[0], "color")?.space.is_legacy()))
}

pub fn is_missing(e: &mut Values, a: &[V]) -> R<V> {
    let c = color(e, a[0], "color")?;
    let found = find_channel(e, &c, a[1])?;
    Ok(V::Bool(found.map_or(c.alpha_missing(), |i| c.is_missing(i))))
}

pub fn is_powerless(e: &mut Values, a: &[V]) -> R<V> {
    let c = in_space(e, a[0], a[2])?;
    let found = find_channel(e, &c, a[1])?;
    Ok(V::Bool(found.is_some_and(|i| c.is_powerless(i))))
}

pub fn is_in_gamut(e: &mut Values, a: &[V]) -> R<V> {
    Ok(V::Bool(in_space(e, a[0], a[1])?.in_gamut()))
}

pub fn to_gamut(e: &mut Values, a: &[V]) -> R<V> {
    let c = color(e, a[0], "color")?;
    let space = if a[1].is_unset() { c.space } else { space(e, a[1])? };
    if a[2].is_unset() {
        return error(
            "$method: color.to-gamut() requires a $method argument for forwards-compatibility with changes in the CSS \
             spec. Suggestion:\n\n$method: local-minde",
        );
    }
    let map = match unquoted(e, a[2], "method")? {
        "clip" => Color::clipped,
        "local-minde" => Color::mapped,
        name => return error(format!("Unknown gamut map method \"{name}\".")),
    };
    if !space.is_bounded() {
        return Ok(a[0]);
    }
    Ok(e.color(map(&c.to(space)).complete_in(c.space)))
}

pub fn channel(e: &mut Values, a: &[V]) -> R<V> {
    let c = in_space(e, a[0], a[2])?;
    let name = channel_name(e, a[1])?;
    if name == "alpha" {
        return Ok(V::Num(0, c.alpha));
    }
    let Some(i) = c.space.channels().iter().position(|c| c.name == name) else {
        return error(format!("$channel: Color {} has no channel named {name}.", show(e, &c)));
    };
    let channel = &c.space.channels()[i];
    // In this order, as Dart Sass rounds.
    let n = if channel.unit == "%" { c.ch[i] * 100.0 / channel.max } else { c.ch[i] };
    Ok(with_unit(e, n, channel))
}

/// A value of `channel` in the unit that shows it.
pub fn with_unit(e: &mut Values, n: f64, channel: &Channel) -> V {
    let unit = match channel.unit {
        "" => 0,
        "%" => PERCENT,
        unit => e.intern(unit),
    };
    V::Num(unit, n)
}

pub fn same(e: &mut Values, a: &[V]) -> R<V> {
    let (a, b) = (color(e, a[0], "color1")?, color(e, a[1], "color2")?);
    let filled = |c: &Color| Color { missing: 0, ..*c };
    let (mut a, mut b) = (filled(&a), filled(&b));
    if a.space != b.space {
        (a, b) = (filled(&a.to(Space::XyzD65)), filled(&b.to(Space::XyzD65)));
    }
    Ok(V::Bool(a.equals(&b)))
}

pub fn ie_hex_str(e: &mut Values, a: &[V]) -> R<V> {
    let c = color(e, a[0], "color")?.to(Space::Rgb).mapped();
    let [alpha, r, g, b] = [c.alpha * 255.0, c.ch[0], c.ch[1], c.ch[2]].map(|n| fuzzy_round(n) as u8);
    Ok(e.str(false, &format!("#{alpha:02X}{r:02X}{g:02X}{b:02X}")))
}

// ---- colors from channels ------------------------------------------------

/// A message about the argument `name`, if it has a name.
fn at(name: &str, message: String) -> String {
    if name.is_empty() { message } else { format!("${name}: {message}") }
}

/// A color of CSS from the only argument of its function, or that function as
/// text if only the browser can resolve it. Without a `space`, the first
/// channel names it. `name` is that of the argument, if it has one.
pub fn parse(e: &mut Values, function: &str, input: V, mut space: Option<Space>, name: &str) -> R<V> {
    let at = |message| at(name, message);
    let input_as_css = |e: &mut Values| css_call(e, function, &[input]);
    if is_var(e, input) {
        return input_as_css(e);
    }
    let mut list = channel_list(e, input, true, name)?;
    let mut alpha = None;
    if list.sep == Sep::Slash {
        let &[components, last] = list.items() else {
            let were = if list.len == 1 { "was" } else { "were" };
            return error(at(format!("Only 2 slash-separated elements allowed, but {} {were} passed.", list.len)));
        };
        alpha = Some(last);
        if is_var(e, components) {
            list = e.as_list(components);
        } else {
            list = channel_list(e, components, false, name)?;
        }
    }
    let mut channels = list.items().to_vec();
    match (alpha, channels.last().map(|v| v.k())) {
        (None, Some(K::Slash(s))) => {
            let (third, last) = e.slash_parts(s);
            *channels.last_mut().unwrap() = third;
            alpha = Some(last);
        }
        (None, Some(K::Str(false, id))) => {
            // `3/var(--x)` is text by now.
            let parts: Vec<&str> = e.text(id).split('/').collect();
            match parts[..] {
                [_] => {}
                [third, last] => {
                    *channels.last_mut().unwrap() = number_or_text(e, third);
                    alpha = Some(number_or_text(e, last));
                }
                _ => return input_as_css(e),
            }
        }
        _ => {}
    }
    let Some(&first) = channels.first() else {
        return error(at("Color component list may not be empty.".to_owned()));
    };
    if is_word(e, first, "from") {
        return input_as_css(e);
    }
    let unknown = channels.len() == 1 && is_var(e, first);
    if !unknown {
        if space.is_none() {
            let word = unquoted(e, first, name)?;
            if !is_var(e, first) {
                let named = space_named(word, name)?;
                if named.is_legacy() || matches!(named, Space::Lab | Space::Lch | Space::Oklab | Space::Oklch) {
                    let named = named.name();
                    return error(at(format!(
                        "The color() function doesn't support the color space {named}. Use the {named}() function instead."
                    )));
                }
                space = Some(named);
            }
            channels.remove(0);
        }
        for (i, &v) in channels.iter().enumerate() {
            if !is_special(e, v) && !matches!(e.unslash(v).k(), K::Num(..)) && !is_word(e, v, "none") {
                let known = space.and_then(|s| s.channels().get(i));
                let which = known.map_or(format!("channel {}", i + 1), |c| format!("{} channel", c.name));
                return error(at(format!("Expected {which} to be a number, was {}.", e.show(v))));
            }
        }
    }
    // Browsers have known the form with commas for longer.
    let as_css = |e: &mut Values, channels: &[V]| match space {
        Some(Space::Rgb | Space::Hsl) if channels.len() == 3 => {
            let all: Vec<V> = channels.iter().copied().chain(alpha).collect();
            css_call(e, function, &all)
        }
        _ => input_as_css(e),
    };
    let opacity = match alpha {
        None => Some(1.0),
        Some(v) if is_special(e, v) => return as_css(e, &channels),
        Some(v) if matches!(v.k(), K::Str(false, id) if e.text(id) == "none") => None,
        Some(v) => {
            number_named(e, v, name)?;
            Some(clamp(unit_or_percent(e, v, "alpha", 1.0)?, 0.0, 1.0))
        }
    };
    let Some(space) = space.filter(|_| !unknown) else { return input_as_css(e) };
    if channels.iter().any(|&v| is_special(e, v)) {
        return as_css(e, &channels);
    }
    let &[x, y, z] = &channels[..] else {
        let (space, count) = (space.name(), channels.len());
        return error(at(format!("The {space} color space has 3 channels but {} has {count}.", e.show(input))));
    };
    let c = from_channels(e, space, [x, y, z], opacity, true)?;
    Ok(e.color(c))
}

/// The argument `name` as a list that separates its items as CSS functions do.
fn channel_list(e: &mut Values, v: V, slash: bool, name: &str) -> R<List> {
    let l = e.as_list(v);
    let separator = l.sep == Sep::Comma || !slash && l.sep == Sep::Slash;
    if !separator && !l.brackets {
        return Ok(l);
    }
    let or_slash = if slash { " or slash-" } else { "" };
    let wanted = match (separator, l.brackets) {
        (true, true) => format!("an unbracketed, space-{or_slash}separated"),
        (true, _) => format!("a space-{or_slash}separated"),
        _ => "an unbracketed".to_owned(),
    };
    error(at(name, format!("Expected {wanted} list, was {}", e.show(v))))
}

fn is_word(e: &Values, v: V, word: &str) -> bool {
    matches!(v.k(), K::Str(false, id) if e.text(id).eq_ignore_ascii_case(word))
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

/// A color from numbers, and an alpha that may be missing. Of the channels,
/// everything that is not a number is missing. With `limit`, channels stay in the range that CSS allows.
#[inline(always)]
fn from_channels(e: &mut Values, space: Space, values: [V; 3], alpha: Option<f64>, limit: bool) -> R<Color> {
    let mut missing = if alpha.is_none() { MISSING_ALPHA } else { 0 };
    for (v, bit) in values.iter().zip(MISSING) {
        missing |= if matches!(v.k(), K::Str(..) | K::Undef) { bit } else { 0 };
    }
    let given = |i: usize| missing & MISSING[i] == 0;
    for i in (1..3).filter(|&i| given(i)) {
        let name = space.channels()[i].name;
        match space {
            Space::Hsl => e.say_percent(values[i], name),
            Space::Hwb => percent(e, values[i], name)?,
            _ => {}
        }
    }
    let mut ch = [0.0; 3];
    for i in (0..3).filter(|&i| given(i)) {
        let channel = &space.channels()[i];
        let n = channel_value(e, space, i, values[i])?;
        let (below, above) = if limit { channel.clamped } else { (false, false) };
        ch[i] = match (below, above) {
            (true, true) => clamp(n, channel.min, channel.max),
            (true, false) => clamp(n, channel.min, f64::INFINITY),
            _ => n,
        };
    }
    if space == Space::Hwb && ch[1] + ch[2] > 100.0 {
        let sum = ch[1] + ch[2];
        ch = [ch[0], ch[1] / sum * 100.0, ch[2] / sum * 100.0];
    }
    let alpha = alpha.unwrap_or(0.0);
    Ok(match space {
        Space::Rgb => Color { format: if limit { FORMAT_FN } else { NONE }, ..Color::exact(space, ch, missing, alpha) },
        _ => Color::new(space, ch, missing, alpha),
    })
}

/// Fails unless a number is a percentage.
fn percent(e: &Values, v: V, name: &str) -> R<()> {
    match number_named(e, v, name)? {
        (PERCENT, _) => Ok(()),
        _ => error(format!("${name}: Expected {} to have unit \"%\".", e.show(v))),
    }
}

/// What a number means as channel `i`. Percentages count from 0 to `max`.
#[inline(always)]
fn channel_value(e: &mut Values, space: Space, i: usize, v: V) -> R<f64> {
    let channel = &space.channels()[i];
    let name = channel.name;
    let (unit, n) = number_named(e, v, name)?;
    if channel.is_hue() {
        if unit != 0 && !space.is_legacy() {
            let deg = e.intern("deg");
            if e.unit_factor(unit, deg).is_none() {
                return error(format!("${name}: Expected {} to have an angle unit (deg, grad, rad, turn).", e.show(v)));
            }
        }
        return Ok(within(angle(e, v, name)?, 360.0));
    }
    match space {
        // Dart Sass computes this, which can change the last digit.
        Space::Hsl => Ok(channel.max * n / 100.0),
        Space::Hwb => Ok(n),
        _ => unit_or_percent(e, v, name, channel.max),
    }
}

fn unit_or_percent(e: &Values, v: V, name: &str, max: f64) -> R<f64> {
    let (u, n) = number_named(e, v, name)?;
    match u {
        0 => Ok(n),
        PERCENT => Ok(max * n / 100.0),
        _ => error(format!("${name}: Expected {} to have unit \"%\" or no units.", e.show(v))),
    }
}

/// `rgb()` or `hsl()`, which also take their channels one by one.
#[inline(always)]
pub fn legacy(e: &mut Values, a: &[V], function: &str, space: Space) -> R<V> {
    let count = a.iter().position(|v| v.is_undef()).unwrap_or(a.len());
    let a = &a[..count];
    match *a {
        [input] => return parse(e, function, input, Some(space), "channels"),
        [c, alpha] if space == Space::Rgb => return with_alpha(e, function, c, alpha),
        [x, y] => {
            if is_var(e, x) || is_var(e, y) {
                return css_call(e, function, a);
            }
            return error("Missing argument $lightness.");
        }
        _ => {}
    }
    if !a.iter().all(|v| matches!(v.k(), K::Num(..))) {
        if a.iter().any(|&v| is_special(e, v)) {
            return css_call(e, function, a);
        }
        for (&v, channel) in a.iter().zip(space.channels()) {
            number_named(e, v, channel.name)?;
        }
    }
    let alpha = if count > 3 { clamp(unit_or_percent(e, a[3], "alpha", 1.0)?, 0.0, 1.0) } else { 1.0 };
    let c = from_channels(e, space, [a[0], a[1], a[2]], Some(alpha), true)?;
    Ok(e.color(c))
}

/// `rgb()` of a color and its new alpha.
fn with_alpha(e: &mut Values, function: &str, first: V, alpha: V) -> R<V> {
    if is_var(e, first) || is_var(e, alpha) && !matches!(first.k(), K::Color(_)) {
        return css_call(e, function, &[first, alpha]);
    }
    let c = color(e, first, "color")?;
    if !c.space.is_legacy() {
        let (c, alpha) = (e.show(first), e.show(alpha));
        return error(format!(
            "${function}: Expected {c} to be in the legacy RGB, HSL, or HWB color space.\n\nRecommendation: \
             color.change({c}, $alpha: {alpha})"
        ));
    }
    let ch = c.to(Space::Rgb).ch;
    if is_special(e, alpha) {
        let [r, g, b] = ch.map(|n| V::Num(0, n));
        return css_call(e, function, &[r, g, b, alpha]);
    }
    let alpha = unit_or_percent(e, alpha, "alpha", 1.0)?;
    Ok(e.color(Color::new(Space::Rgb, ch, 0, alpha)))
}

/// `hwb()` of `sass:color`, which also takes its channels one by one.
pub fn hwb(e: &mut Values, a: &[V]) -> R<V> {
    if a[1].is_undef() {
        return parse(e, "hwb", a[0], Some(Space::Hwb), "channels");
    }
    let channels = e.list(&a[..3], Sep::Space, false);
    let alpha = if a[3].is_undef() { V::Num(0, 1.0) } else { a[3] };
    let input = e.list(&[channels, alpha], Sep::Slash, false);
    parse(e, "hwb", input, Some(Space::Hwb), "")
}

// ---- other colors --------------------------------------------------------

/// `$weight`, or `default` percent if it is not given.
fn weight(e: &Values, v: V, default: f64) -> R<V> {
    let v = if v.is_undef() { V::Num(PERCENT, default) } else { v };
    number_named(e, v, "weight")?;
    Ok(v)
}

pub fn mix(e: &mut Values, a: &[V]) -> R<V> {
    let (x, y) = (color(e, a[0], "color1")?, color(e, a[1], "color2")?);
    let weight = weight(e, a[2], 50.0)?;
    if !a[3].is_unset() {
        let (space, path) = method(e, a[3])?;
        let weight = bounded(e, weight, "weight", 0.0, 100.0, Some("%"))? / 100.0;
        return Ok(e.color(x.mix(&y, space, path, weight)));
    }
    e.say_percent(weight, "weight");
    for (c, name) in [(x, "color1"), (y, "color2")] {
        if !c.space.is_legacy() {
            let c = show(e, &c);
            return error(format!(
                "${name}: To use color.mix() with non-legacy color {c}, you must provide a $method."
            ));
        }
    }
    let c = mix_legacy(e, &x, &y, weight)?;
    Ok(e.color(c))
}

/// Mixes RGB channels, where the less transparent color counts for more.
fn mix_legacy(e: &Values, a: &Color, b: &Color, weight: V) -> R<Color> {
    let weight = bounded(e, weight, "weight", 0.0, 100.0, None)? / 100.0;
    let w = weight * 2.0 - 1.0;
    let distance = a.alpha - b.alpha;
    let combined = if w * distance == -1.0 { w } else { (w + distance) / (1.0 + w * distance) };
    let w1 = (combined + 1.0) / 2.0;
    let w2 = 1.0 - w1;
    let (x, y) = (a.to(Space::Rgb).ch, b.to(Space::Rgb).ch);
    let ch = [0, 1, 2].map(|i| x[i] * w1 + y[i] * w2);
    Ok(Color::exact(Space::Rgb, ch, 0, a.alpha * weight + b.alpha * (1.0 - weight)))
}

/// The space and the way between hues that `$method` names.
fn method(e: &mut Values, v: V) -> R<(Space, HuePath)> {
    const NAME: &str = "method";
    let list = channel_list(e, v, false, NAME)?;
    let items = list.items();
    let Some(&first) = items.first() else {
        return error("$method: Expected a color interpolation method, got an empty list.");
    };
    let space = space_named(unquoted(e, first, NAME)?, NAME)?;
    let Some(&second) = items.get(1) else { return Ok((space, HuePath::Shorter)) };
    let (quoted, id) = string(e, second, NAME)?;
    if quoted {
        return error(format!("Expected {} to be an unquoted string.", e.show(second)));
    }
    let word = e.text(id).to_ascii_lowercase();
    let Some(path) = HuePath::named(&word) else {
        return error(format!("$method: Unknown hue interpolation method {}.", e.show(second)));
    };
    let shown = e.show(v);
    let Some(&third) = items.get(2) else {
        return error(format!("$method: Expected unquoted string \"hue\" after {shown}."));
    };
    if !unquoted(e, third, NAME)?.eq_ignore_ascii_case("hue") {
        let third = e.show(third);
        return error(format!("$method: Expected unquoted string \"hue\" at the end of {shown}, was {third}."));
    }
    if items.len() > 3 {
        return error(format!("$method: Expected nothing after \"hue\" in {shown}."));
    }
    if space.hue().is_none() {
        let space = space.name();
        return error(format!(
            "$method: Hue interpolation method \"HueInterpolationMethod.{word} hue\" may not be set for rectangular color space {space}."
        ));
    }
    Ok((space, path))
}

/// Fails if channel `i`, or alpha for 3, is missing. CSS may still decide what
/// changing it means.
fn check_present(c: &Color, i: usize) -> R<()> {
    if c.missing & [MISSING[0], MISSING[1], MISSING[2], MISSING_ALPHA][i] == 0 {
        return Ok(());
    }
    let mut color = Vec::new();
    c.write(&mut color, Form::Css);
    error(format!(
        "${}: Because the CSS working group is still deciding on the best behavior, Sass doesn't currently support \
         modifying missing channels (color: {}).",
        c.space.channels().get(i).unwrap_or(&ALPHA).name,
        String::from_utf8_lossy(&color)
    ))
}

pub fn complement(e: &mut Values, a: &[V]) -> R<V> {
    let c = color(e, a[0], "color")?;
    let plain = a[1].is_unset();
    let space = if plain && c.space.is_legacy() { Space::Hsl } else { space(e, a[1])? };
    let Some(hue) = space.hue() else {
        return error(format!("$space: Color space {} doesn't have a hue channel.", space.name()));
    };
    let mut turned = if plain { c.complete_in(space) } else { c.to(space) };
    check_present(&turned, hue)?;
    turned.ch[hue] += 180.0;
    Ok(e.color(Color::new(space, turned.ch, turned.missing, turned.alpha).complete_in(c.space)))
}

pub fn grayscale(e: &mut Values, a: &[V]) -> R<V> {
    if matches!(a[0].k(), K::Num(..)) || e.global && is_special(e, a[0]) {
        return filter(e, "grayscale", a);
    }
    e.say_global("color", "grayscale");
    let c = color(e, a[0], "color")?;
    let legacy = c.space.is_legacy();
    let polar = c.to(if legacy { Space::Hsl } else { Space::Oklch });
    let gray = Color::new(
        polar.space,
        [polar.ch[0], 0.0, polar.ch[2]],
        polar.missing & !MISSING[1] & !MISSING_ALPHA,
        polar.alpha,
    );
    Ok(e.color(gray.complete_in(c.space)))
}

pub fn invert(e: &mut Values, a: &[V]) -> R<V> {
    let css = matches!(a[0].k(), K::Num(..)) || e.global && is_special(e, a[0]);
    if !css {
        e.say_global("color", "invert");
    }
    let weight = weight(e, a[1], 100.0)?;
    if css {
        if !matches!(weight.k(), K::Num(PERCENT, n) if n == 100.0) {
            return error("Only one argument may be passed to the plain-CSS invert() function.");
        }
        return filter(e, "invert", &a[..1]);
    }
    let c = color(e, a[0], "color")?;
    if a[2].is_unset() {
        if !c.space.is_legacy() {
            let c = show(e, &c);
            return error(format!(
                "$color: To use color.invert() with non-legacy color {c}, you must provide a $space."
            ));
        }
        e.say_percent(weight, "weight");
        let inverse = inverse(&c.to(Space::Rgb))?;
        let mixed = mix_legacy(e, &Color { alpha: c.alpha, ..inverse }, &c, weight)?;
        return Ok(e.color(mixed.to(c.space)));
    }
    let space = space(e, a[2])?;
    let weight = bounded(e, weight, "weight", 0.0, 100.0, Some("%"))? / 100.0;
    if fuzzy_eq(weight, 0.0) {
        return Ok(a[0]);
    }
    let inverse = inverse(&c.to(space))?;
    Ok(e.color(if fuzzy_eq(weight, 1.0) {
        inverse.complete_in(c.space)
    } else {
        c.mix(&inverse, space, HuePath::Shorter, 1.0 - weight)
    }))
}

/// The opposite of a color in its space. Alpha is never missing.
fn inverse(c: &Color) -> R<Color> {
    let mut ch = c.ch;
    let mut missing = c.missing & !MISSING_ALPHA;
    // A color with a hue keeps its saturation or chroma.
    let kept = c.space.hue().map(|_| 1);
    for i in 0..3 {
        let channel = &c.space.channels()[i];
        if Some(i) == kept || c.space == Space::Hwb && i == 2 {
            continue;
        }
        check_present(c, i)?;
        ch[i] = if channel.is_hue() {
            (ch[i] + 180.0).rem_euclid(360.0)
        } else if channel.min < 0.0 {
            -ch[i]
        } else {
            channel.max - ch[i]
        };
    }
    if c.space == Space::Hwb {
        // White and black swap places.
        ch.swap(1, 2);
        missing = missing & MISSING[0] | (missing & MISSING[1]) << 1 | (missing & MISSING[2]) >> 1;
    }
    Ok(Color::new(c.space, ch, missing, c.alpha))
}

// ---- changing channels ---------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
pub enum Update {
    Adjust,
    Scale,
    Change,
}

/// `adjust()`, `scale()` or `change()`. After the color, `a` holds the name of
/// each other argument before its value.
pub fn update(e: &mut Values, a: &[V], how: Update) -> R<V> {
    let original = color(e, a[0], "color")?;
    let (mut space, mut alpha) = (None, None);
    let mut channels: [(&str, V); 8] = [("", V::Undef); 8];
    let mut count = 0;
    for pair in a[1..].chunks_exact(2) {
        let K::Str(_, name) = pair[0].k() else { unreachable!() };
        match e.text(name) {
            "space" => space = Some(self::space(e, pair[1])),
            "alpha" => alpha = Some(pair[1]),
            // More of them cannot all belong to one space.
            name if count < channels.len() => {
                channels[count] = (name, pair[1]);
                count += 1;
            }
            _ => {}
        }
    }
    let channels = &channels[..count];
    // A legacy color changes in the legacy space that the channels imply.
    let c = match space {
        Some(space) => original.to(space?),
        None if original.space.is_legacy() => original.complete_in(implied_space(channels).unwrap_or(original.space)),
        None => original,
    };
    let mut values = [None, None, None, alpha];
    for &(name, v) in channels {
        let Some(i) = c.space.channels().iter().position(|c| c.name == name) else {
            let space = c.space.name();
            return error(format!("${name}: Color space {space} doesn't have a channel with this name."));
        };
        values[i] = Some(v);
    }
    let result = if how == Update::Change {
        change(e, &c, values)?
    } else {
        for (i, v) in values.iter().enumerate().filter_map(|(i, v)| Some((i, (*v)?))) {
            number_named(e, v, c.space.channels().get(i).unwrap_or(&ALPHA).name)?;
        }
        let mut now = [c.ch[0], c.ch[1], c.ch[2], c.alpha];
        for i in 0..4 {
            if let Some(v) = values[i] {
                now[i] = if how == Update::Scale { scaled(e, &c, i, v)? } else { adjusted(e, &c, i, v)? };
            }
        }
        Color::new(c.space, [now[0], now[1], now[2]], c.missing, now[3])
    };
    Ok(e.color(result.complete_in(original.space)))
}

fn implied_space(channels: &[(&str, V)]) -> Option<Space> {
    let of = |name: &str| match name {
        "red" | "green" | "blue" => Some(Space::Rgb),
        "saturation" | "lightness" => Some(Space::Hsl),
        "whiteness" | "blackness" => Some(Space::Hwb),
        _ => None,
    };
    let hue = || channels.iter().any(|c| c.0 == "hue").then_some(Space::Hsl);
    channels.iter().find_map(|c| of(c.0)).or_else(hue)
}

fn change(e: &mut Values, c: &Color, values: [Option<V>; 4]) -> R<Color> {
    let mut all = [V::Undef; 3];
    for (i, v) in all.iter_mut().enumerate() {
        *v = match values[i] {
            Some(v) => match e.unslash(v).k() {
                K::Num(..) => v,
                _ if is_word(e, v, "none") => V::Undef,
                _ => return not_a_channel(e, v, c.space.channels()[i].name),
            },
            None if c.is_missing(i) => V::Undef,
            // These must be percentages.
            None => V::Num(if c.space.channels()[i].percent { PERCENT } else { 0 }, c.ch[i]),
        };
    }
    let alpha = match values[3] {
        None => Some(c.alpha),
        Some(v) if is_word(e, v, "none") => None,
        Some(v) => Some(match e.unslash(v).k() {
            K::Num(PERCENT, _) => bounded(e, v, "alpha", 0.0, 100.0, Some("%"))? / 100.0,
            K::Num(unit, _) => {
                if unit != 0 {
                    e.say_unit(v, "alpha", "%");
                }
                bounded(e, v, "alpha", 0.0, 1.0, None)?
            }
            _ => return not_a_channel(e, v, "alpha"),
        }),
    };
    from_channels(e, c.space, all, alpha, false)
}

fn not_a_channel<T>(e: &Values, v: V, name: &str) -> R<T> {
    error(format!("${name}: {} is not a number or unquoted \"none\".", e.show(v)))
}

/// Channel `i` moved by a percentage of the way to its limit.
fn scaled(e: &mut Values, c: &Color, i: usize, v: V) -> R<f64> {
    let channel = c.space.channels().get(i).unwrap_or(&ALPHA);
    let name = channel.name;
    if channel.is_hue() {
        return error(format!("${name}: Channel isn't scalable."));
    }
    check_present(c, i)?;
    percent(e, v, name)?;
    let factor = bounded(e, v, name, -100.0, 100.0, Some("%"))? / 100.0;
    let old = c.ch.get(i).copied().unwrap_or(c.alpha);
    // One that is already out of range does not move further out.
    Ok(if factor > 0.0 && old < channel.max {
        old + (channel.max - old) * factor
    } else if factor < 0.0 && old > channel.min {
        old + (old - channel.min) * factor
    } else {
        old
    })
}

/// Channel `i` with `v` added.
fn adjusted(e: &mut Values, c: &Color, i: usize, v: V) -> R<f64> {
    check_present(c, i)?;
    let Some(channel) = c.space.channels().get(i) else {
        e.say_unitless(v, "alpha");
        return Ok(clamp(c.alpha + number_named(e, v, "alpha")?.1, 0.0, 1.0));
    };
    match c.space {
        Space::Hsl if i > 0 => e.say_percent(v, channel.name),
        Space::Hwb if i > 0 => percent(e, v, channel.name)?,
        _ => {}
    }
    let old = c.ch[i];
    let new = old + channel_value(e, c.space, i, v)?;
    Ok(match channel.clamped {
        (true, _) if new < channel.min => new.max(old.min(channel.min)),
        (_, true) if new > channel.max => new.min(old.max(channel.max)),
        _ => new,
    })
}
