//! Colors of every space.

use super::base::NONE;
use super::number::*;
pub use super::space::*;

pub static NAMES: [(&str, u32); 148] = [
    ("aliceblue", 0xf0f8ff),
    ("antiquewhite", 0xfaebd7),
    ("aqua", 0x00ffff),
    ("aquamarine", 0x7fffd4),
    ("azure", 0xf0ffff),
    ("beige", 0xf5f5dc),
    ("bisque", 0xffe4c4),
    ("black", 0x000000),
    ("blanchedalmond", 0xffebcd),
    ("blue", 0x0000ff),
    ("blueviolet", 0x8a2be2),
    ("brown", 0xa52a2a),
    ("burlywood", 0xdeb887),
    ("cadetblue", 0x5f9ea0),
    ("chartreuse", 0x7fff00),
    ("chocolate", 0xd2691e),
    ("coral", 0xff7f50),
    ("cornflowerblue", 0x6495ed),
    ("cornsilk", 0xfff8dc),
    ("crimson", 0xdc143c),
    ("cyan", 0x00ffff),
    ("darkblue", 0x00008b),
    ("darkcyan", 0x008b8b),
    ("darkgoldenrod", 0xb8860b),
    ("darkgray", 0xa9a9a9),
    ("darkgreen", 0x006400),
    ("darkgrey", 0xa9a9a9),
    ("darkkhaki", 0xbdb76b),
    ("darkmagenta", 0x8b008b),
    ("darkolivegreen", 0x556b2f),
    ("darkorange", 0xff8c00),
    ("darkorchid", 0x9932cc),
    ("darkred", 0x8b0000),
    ("darksalmon", 0xe9967a),
    ("darkseagreen", 0x8fbc8f),
    ("darkslateblue", 0x483d8b),
    ("darkslategray", 0x2f4f4f),
    ("darkslategrey", 0x2f4f4f),
    ("darkturquoise", 0x00ced1),
    ("darkviolet", 0x9400d3),
    ("deeppink", 0xff1493),
    ("deepskyblue", 0x00bfff),
    ("dimgray", 0x696969),
    ("dimgrey", 0x696969),
    ("dodgerblue", 0x1e90ff),
    ("firebrick", 0xb22222),
    ("floralwhite", 0xfffaf0),
    ("forestgreen", 0x228b22),
    ("fuchsia", 0xff00ff),
    ("gainsboro", 0xdcdcdc),
    ("ghostwhite", 0xf8f8ff),
    ("gold", 0xffd700),
    ("goldenrod", 0xdaa520),
    ("gray", 0x808080),
    ("green", 0x008000),
    ("greenyellow", 0xadff2f),
    ("grey", 0x808080),
    ("honeydew", 0xf0fff0),
    ("hotpink", 0xff69b4),
    ("indianred", 0xcd5c5c),
    ("indigo", 0x4b0082),
    ("ivory", 0xfffff0),
    ("khaki", 0xf0e68c),
    ("lavender", 0xe6e6fa),
    ("lavenderblush", 0xfff0f5),
    ("lawngreen", 0x7cfc00),
    ("lemonchiffon", 0xfffacd),
    ("lightblue", 0xadd8e6),
    ("lightcoral", 0xf08080),
    ("lightcyan", 0xe0ffff),
    ("lightgoldenrodyellow", 0xfafad2),
    ("lightgray", 0xd3d3d3),
    ("lightgreen", 0x90ee90),
    ("lightgrey", 0xd3d3d3),
    ("lightpink", 0xffb6c1),
    ("lightsalmon", 0xffa07a),
    ("lightseagreen", 0x20b2aa),
    ("lightskyblue", 0x87cefa),
    ("lightslategray", 0x778899),
    ("lightslategrey", 0x778899),
    ("lightsteelblue", 0xb0c4de),
    ("lightyellow", 0xffffe0),
    ("lime", 0x00ff00),
    ("limegreen", 0x32cd32),
    ("linen", 0xfaf0e6),
    ("magenta", 0xff00ff),
    ("maroon", 0x800000),
    ("mediumaquamarine", 0x66cdaa),
    ("mediumblue", 0x0000cd),
    ("mediumorchid", 0xba55d3),
    ("mediumpurple", 0x9370db),
    ("mediumseagreen", 0x3cb371),
    ("mediumslateblue", 0x7b68ee),
    ("mediumspringgreen", 0x00fa9a),
    ("mediumturquoise", 0x48d1cc),
    ("mediumvioletred", 0xc71585),
    ("midnightblue", 0x191970),
    ("mintcream", 0xf5fffa),
    ("mistyrose", 0xffe4e1),
    ("moccasin", 0xffe4b5),
    ("navajowhite", 0xffdead),
    ("navy", 0x000080),
    ("oldlace", 0xfdf5e6),
    ("olive", 0x808000),
    ("olivedrab", 0x6b8e23),
    ("orange", 0xffa500),
    ("orangered", 0xff4500),
    ("orchid", 0xda70d6),
    ("palegoldenrod", 0xeee8aa),
    ("palegreen", 0x98fb98),
    ("paleturquoise", 0xafeeee),
    ("palevioletred", 0xdb7093),
    ("papayawhip", 0xffefd5),
    ("peachpuff", 0xffdab9),
    ("peru", 0xcd853f),
    ("pink", 0xffc0cb),
    ("plum", 0xdda0dd),
    ("powderblue", 0xb0e0e6),
    ("purple", 0x800080),
    ("rebeccapurple", 0x663399),
    ("red", 0xff0000),
    ("rosybrown", 0xbc8f8f),
    ("royalblue", 0x4169e1),
    ("saddlebrown", 0x8b4513),
    ("salmon", 0xfa8072),
    ("sandybrown", 0xf4a460),
    ("seagreen", 0x2e8b57),
    ("seashell", 0xfff5ee),
    ("sienna", 0xa0522d),
    ("silver", 0xc0c0c0),
    ("skyblue", 0x87ceeb),
    ("slateblue", 0x6a5acd),
    ("slategray", 0x708090),
    ("slategrey", 0x708090),
    ("snow", 0xfffafa),
    ("springgreen", 0x00ff7f),
    ("steelblue", 0x4682b4),
    ("tan", 0xd2b48c),
    ("teal", 0x008080),
    ("thistle", 0xd8bfd8),
    ("tomato", 0xff6347),
    ("turquoise", 0x40e0d0),
    ("violet", 0xee82ee),
    ("wheat", 0xf5deb3),
    ("white", 0xffffff),
    ("whitesmoke", 0xf5f5f5),
    ("yellow", 0xffff00),
    ("yellowgreen", 0x9acd32),
];

/// The name Sass prints for a color. `aqua`, `fuchsia` and the `gray`
/// spellings win over their synonyms, and all of those sort first.
fn name_of(rgb: u32) -> Option<&'static str> {
    // One bit per hash of a named color; most colors have no name.
    const FILTER: [u64; 16] = {
        let mut f = [0u64; 16];
        let mut i = 0;
        while i < NAMES.len() {
            let h = slot(NAMES[i].1);
            f[h / 64] |= 1 << (h % 64);
            i += 1;
        }
        f
    };
    const fn slot(rgb: u32) -> usize {
        (rgb.wrapping_mul(0x9e37_79b1) >> 22) as usize
    }
    let h = slot(rgb);
    if FILTER[h / 64] & 1 << (h % 64) == 0 {
        return None;
    }
    NAMES.iter().find(|n| n.1 == rgb).map(|n| n.0)
}

#[derive(Clone, Copy, Debug)]
pub struct Color {
    pub space: Space,
    /// Which channels are missing, as bits of `MISSING` and `MISSING_ALPHA`.
    pub missing: u8,
    /// A missing one is 0.
    pub ch: [f64; 3],
    pub alpha: f64,
    /// How to print it: NONE to infer, FORMAT_FN for the color function
    /// notation, else the string id of the source text.
    pub format: u32,
}
pub const FORMAT_FN: u32 = u32::MAX - 1;

/// The value of a color name in lower case.
pub fn named(name: &str) -> Option<u32> {
    NAMES.iter().find(|n| n.0 == name).map(|n| n.1)
}

/// `n` from `min` to `max`, and never NaN.
pub fn clamp(n: f64, min: f64, max: f64) -> f64 {
    if n > min { n.min(max) } else { min }
}

/// How to get from one hue to another.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum HuePath {
    Shorter,
    Longer,
    Increasing,
    Decreasing,
}

impl HuePath {
    pub fn named(name: &str) -> Option<HuePath> {
        Some(match name.to_ascii_lowercase().as_str() {
            "shorter" => HuePath::Shorter,
            "longer" => HuePath::Longer,
            "increasing" => HuePath::Increasing,
            "decreasing" => HuePath::Decreasing,
            _ => return None,
        })
    }
}

impl Color {
    pub fn from_rgb(r: f64, g: f64, b: f64, alpha: f64) -> Color {
        Color { space: Space::Rgb, missing: 0, ch: [r, g, b], alpha, format: NONE }
    }

    pub fn from_hex(rgb: u32, alpha: f64) -> Color {
        Color::from_rgb(f64::from(rgb >> 16 & 255), f64::from(rgb >> 8 & 255), f64::from(rgb & 255), alpha)
    }

    /// A color with these channels as they are.
    pub fn exact(space: Space, mut ch: [f64; 3], missing: u8, alpha: f64) -> Color {
        if missing != 0 {
            for (c, bit) in ch.iter_mut().zip(MISSING) {
                *c = if missing & bit != 0 { 0.0 } else { *c };
            }
        }
        let alpha = if missing & MISSING_ALPHA != 0 { 0.0 } else { clamp(alpha, 0.0, 1.0) };
        Color { space, missing, ch, alpha, format: NONE }
    }

    /// A color with a hue from 0 to 360, and no channel that is NaN or -0. A
    /// negative saturation or chroma means the opposite hue.
    pub fn new(space: Space, mut ch: [f64; 3], missing: u8, alpha: f64) -> Color {
        if let Some(hue) = space.hue() {
            let mut turn = 0.0;
            if space != Space::Hwb {
                turn = if fuzzy_lt(ch[1], 0.0) { 180.0 } else { 0.0 };
                ch[1] = ch[1].abs();
            }
            let h = ch[hue];
            // The detour costs some digits, which `inspect()` shows.
            let turned = within(h, 360.0) + 360.0 + turn;
            ch[hue] =
                if h == 0.0 || !h.is_finite() { 0.0 } else { turned - if turned < 720.0 { 360.0 } else { 720.0 } };
        }
        Color::exact(space, ch.map(|c| if c == 0.0 || c.is_nan() { 0.0 } else { c }), missing, alpha)
    }

    pub fn is_missing(&self, channel: usize) -> bool {
        self.missing & MISSING[channel] != 0
    }

    pub fn alpha_missing(&self) -> bool {
        self.missing & MISSING_ALPHA != 0
    }

    /// The same color in another space.
    pub fn to(&self, space: Space) -> Color {
        if space == self.space {
            return *self;
        }
        let (ch, missing) = convert(self.space, self.ch, self.missing, space);
        match space {
            Space::Rgb | Space::Lab | Space::Oklab => Color::exact(space, ch, missing, self.alpha),
            _ => Color::new(space, ch, missing, self.alpha),
        }
    }

    /// The same, but a legacy color that had to be converted lacks no channel:
    /// who asks for one wants every browser to know it.
    pub fn complete_in(&self, space: Space) -> Color {
        let c = self.to(space);
        if c.missing != 0 && space.is_legacy() && space != self.space { Color::new(space, c.ch, 0, c.alpha) } else { c }
    }

    /// Whether a hue makes no difference.
    pub fn is_powerless(&self, channel: usize) -> bool {
        let [_, b, c] = self.ch;
        self.space.hue() == Some(channel)
            && if self.space == Space::Hwb { fuzzy_le(100.0, b + c) } else { fuzzy_eq(b, 0.0) }
    }

    pub fn in_gamut(&self) -> bool {
        let within = |(&v, c): (&f64, &Channel)| c.is_hue() || fuzzy_le(c.min, v) && fuzzy_le(v, c.max);
        !self.space.is_bounded() || self.ch.iter().zip(self.space.channels()).all(within)
    }

    /// The color in the gamut that is nearest in every channel.
    pub fn clipped(&self) -> Color {
        if self.in_gamut() {
            return *self;
        }
        let mut ch = self.ch;
        for (v, c) in ch.iter_mut().zip(self.space.channels()).filter(|(_, c)| !c.is_hue()) {
            *v = clamp(*v, c.min, c.max);
        }
        Color::new(self.space, ch, self.missing, self.alpha)
    }

    /// The color in the gamut that looks most like this one: with less chroma,
    /// and clipped as soon as nobody sees the difference.
    pub fn mapped(&self) -> Color {
        const VISIBLE: f64 = 0.02;
        const EPSILON: f64 = 0.0001;
        if self.in_gamut() {
            return *self;
        }
        let origin = self.to(Space::Oklch);
        let [lightness, mut max, hue] = origin.ch;
        let alpha = self.missing & MISSING_ALPHA;
        if fuzzy_le(1.0, lightness) {
            return if self.space.is_legacy() {
                Color::exact(Space::Rgb, [255.0; 3], alpha, self.alpha).to(self.space)
            } else {
                Color::new(self.space, [1.0; 3], alpha, self.alpha)
            };
        } else if fuzzy_le(lightness, 0.0) {
            return Color::exact(Space::Rgb, [0.0; 3], alpha, self.alpha).to(self.space);
        }
        let mut clipped = self.clipped();
        if clipped.distance(self) < VISIBLE {
            return clipped;
        }
        let (mut min, mut min_in_gamut) = (0.0, true);
        while max - min > EPSILON {
            let chroma = (min + max) / 2.0;
            let current =
                Color::new(Space::Oklch, [lightness, chroma, hue], origin.missing & !MISSING[1], origin.alpha)
                    .to(self.space);
            if min_in_gamut && current.in_gamut() {
                min = chroma;
                continue;
            }
            clipped = current.clipped();
            let distance = clipped.distance(&current);
            if distance >= VISIBLE {
                max = chroma;
                continue;
            }
            if VISIBLE - distance < EPSILON {
                break;
            }
            min_in_gamut = false;
            min = chroma;
        }
        clipped
    }

    /// How different two colors look.
    fn distance(&self, other: &Color) -> f64 {
        let (a, b) = (self.to(Space::Oklab).ch, other.to(Space::Oklab).ch);
        (0..3).map(|i| (a[i] - b[i]) * (a[i] - b[i])).sum::<f64>().sqrt()
    }

    /// `weight` of this color, up to 1, and the rest of `other`, computed in
    /// `space`. What one of them lacks comes from the other.
    pub fn mix(&self, other: &Color, space: Space, path: HuePath, weight: f64) -> Color {
        if fuzzy_eq(weight, 0.0) {
            return *other;
        } else if fuzzy_eq(weight, 1.0) {
            return *self;
        }
        let (a, b) = (self.to(space), other.to(space));
        let rest = 1.0 - weight;
        let share = |c: &Color, weight: f64| if c.alpha_missing() { weight } else { c.alpha * weight };
        let (of_a, of_b) = (share(self, weight), share(other, rest));
        let missing_alpha = self.missing & other.missing & MISSING_ALPHA;
        let alpha_of = |c: &Color, other: &Color| if c.alpha_missing() { other.alpha } else { c.alpha };
        let alpha = alpha_of(self, other) * weight + alpha_of(other, self) * rest;
        let mut ch = [0.0; 3];
        for (i, c) in ch.iter_mut().enumerate() {
            let x = if a.is_missing(i) { b.ch[i] } else { a.ch[i] };
            let y = if b.is_missing(i) { a.ch[i] } else { b.ch[i] };
            *c = if space.hue() == Some(i) {
                let (x, y) = turned(x, y, path);
                x * weight + y * rest
            } else {
                (x * of_a + y * of_b) / if missing_alpha != 0 { 1.0 } else { alpha }
            };
        }
        Color::new(space, ch, a.missing & b.missing & !MISSING_ALPHA | missing_alpha, alpha).complete_in(self.space)
    }

    /// Whether Sass takes them for the same value.
    pub fn equals(&self, other: &Color) -> bool {
        if self.space != other.space {
            let alike = |c: &Color| (c.space.is_legacy(), c.missing & MISSING_ALPHA);
            return self.space.is_legacy()
                && alike(self) == alike(other)
                && self.to(Space::Rgb).equals(&other.to(Space::Rgb));
        }
        self.missing == other.missing
            && fuzzy_eq(self.alpha, other.alpha)
            && (0..3).all(|i| fuzzy_eq(self.ch[i], other.ch[i]))
    }
}

/// Two hues with full turns added so that the way between them is `path`.
fn turned(mut a: f64, mut b: f64, path: HuePath) -> (f64, f64) {
    let way = b - a;
    match path {
        HuePath::Shorter if way > 180.0 => a += 360.0,
        HuePath::Shorter if way < -180.0 => b += 360.0,
        HuePath::Longer if way > 0.0 && way < 180.0 => b += 360.0,
        HuePath::Longer if way > -180.0 && way <= 0.0 => a += 360.0,
        HuePath::Increasing if way < 0.0 => b += 360.0,
        HuePath::Decreasing if way > 0.0 => a += 360.0,
        _ => {}
    }
    (a, b)
}

impl Color {
    /// The name of an equal color, if one has a name.
    pub fn name(&self) -> Option<&'static str> {
        if !self.space.is_legacy() || self.missing != 0 {
            return None;
        }
        let ch = self.to(Space::Rgb).ch;
        if fuzzy_eq(self.alpha, 0.0) {
            return ch.iter().all(|&v| fuzzy_eq(v, 0.0)).then_some("transparent");
        }
        let mut rgb = 0;
        for v in ch {
            let v = fuzzy_int(v).filter(|v| (0..256).contains(v))?;
            rgb = rgb << 8 | v as u32;
        }
        name_of(rgb).filter(|_| fuzzy_eq(self.alpha, 1.0))
    }

    /// Writes a color that has no source text of its own.
    pub fn write(&self, out: &mut Vec<u8>, form: Form) {
        if self.missing != 0 || !self.space.is_legacy() {
            return self.write_modern(out, form);
        }
        // Only HSL can express others, because browsers clamp the rest.
        if form != Form::Inspect && !self.in_gamut() {
            return self.write_hsl(out, form);
        }
        if form != Form::Short {
            match self.space {
                Space::Hsl => return self.write_hsl(out, form),
                Space::Hwb if form == Form::Inspect => {
                    return self.write_parts(out, b"hwb(", ["", "%", "%"], form);
                }
                Space::Rgb if self.format == FORMAT_FN => return write_rgb(out, self.ch, self.alpha, form),
                _ => {}
            }
        }
        let rgb = self.to(Space::Rgb).ch;
        if fuzzy_eq(self.alpha, 1.0) && write_hex(out, rgb, form == Form::Short) {
            return;
        }
        if form != Form::Short {
            // What the author wrote is closer to HSL than to RGB.
            return if self.space == Space::Hwb {
                self.write_hsl(out, form)
            } else {
                write_rgb(out, rgb, self.alpha, form)
            };
        }
        let mark = out.len();
        write_rgb(out, rgb, self.alpha, form);
        let mut hsl = Vec::new();
        Color { space: Space::Rgb, ch: rgb, ..*self }.write_hsl(&mut hsl, form);
        // Two more for the signs after the percentages.
        if out.len() - mark > hsl.len() + 2 {
            out.truncate(mark);
            out.extend_from_slice(&hsl);
        }
    }

    fn write_hsl(&self, out: &mut Vec<u8>, form: Form) {
        let [h, s, l] = self.to(Space::Hsl).ch;
        out.extend_from_slice(if fuzzy_eq(self.alpha, 1.0) { b"hsl(" } else { b"hsla(" });
        write_channel(out, h, "", form);
        for v in [s, l] {
            out.extend_from_slice(comma(form));
            write_channel(out, v, "%", form);
        }
        write_alpha(out, self.alpha, form);
    }

    /// Writes a color that old browsers do not know anyway.
    fn write_modern(&self, out: &mut Vec<u8>, form: Form) {
        let name = self.space.name();
        let deg = if form == Form::Short { "" } else { "deg" };
        let hue = if self.space.hue().is_some() { deg } else { "" };
        let [_, b, c] = MISSING;
        match self.space {
            Space::Rgb => self.write_parts(out, b"rgb(", ["", "", ""], form),
            Space::Hsl | Space::Hwb => self.write_parts(out, format!("{name}(").as_bytes(), [deg, "%", "%"], form),
            Space::Lab | Space::Lch | Space::Oklab | Space::Oklch => {
                let l = self.ch[0];
                let max = self.space.channels()[0].max;
                let within = |max: f64| form == Form::Inspect || fuzzy_le(0.0, l) && fuzzy_le(l, max);
                // Browsers clamp the lightness, except in a calculation.
                let base = if form == Form::Short { "red" } else { "black" };
                if !within(max) && self.missing & (b | c) == 0 {
                    let comma = comma(form);
                    out.extend_from_slice(b"color-mix(in ");
                    out.extend_from_slice(name.as_bytes());
                    out.extend_from_slice(comma);
                    self.to(Space::XyzD65).write_modern(out, form);
                    out.extend_from_slice(if form == Form::Short { b"100%" } else { b" 100%" });
                    out.extend_from_slice(comma);
                    out.extend_from_slice(base.as_bytes());
                    out.push(b')');
                    return;
                }
                let from = if within(100.0) { String::new() } else { format!("from {base} ") };
                let start = format!("{name}({from}");
                if form == Form::Short {
                    return self.write_parts(out, start.as_bytes(), ["", "", ""], form);
                }
                let shown = Color { ch: [l * 100.0 / max, self.ch[1], self.ch[2]], ..*self };
                shown.write_parts(out, start.as_bytes(), ["%", "", hue], form);
            }
            _ => self.write_parts(out, format!("color({name} ").as_bytes(), ["", "", ""], form),
        }
    }

    /// Writes the channels with these units after `start`.
    fn write_parts(&self, out: &mut Vec<u8>, start: &[u8], units: [&str; 3], form: Form) {
        out.extend_from_slice(start);
        for (i, unit) in units.into_iter().enumerate() {
            if i > 0 {
                out.push(b' ');
            }
            if self.is_missing(i) {
                out.extend_from_slice(b"none");
            } else {
                write_channel(out, self.ch[i], unit, form);
            }
        }
        if !fuzzy_eq(self.alpha, 1.0) {
            out.extend_from_slice(if form == Form::Short { b"/" } else { b" / " });
            if self.alpha_missing() {
                out.extend_from_slice(b"none");
            } else {
                write_number(out, self.alpha, form);
            }
        }
        out.push(b')');
    }
}

/// Writes a channel, which only a calculation can do if it is not finite.
fn write_channel(out: &mut Vec<u8>, n: f64, unit: &str, form: Form) {
    if n.is_finite() {
        write_number(out, n, form);
        out.extend_from_slice(unit.as_bytes());
        return;
    }
    out.extend_from_slice(b"calc(");
    out.extend_from_slice(infinite(n));
    if !unit.is_empty() {
        out.extend_from_slice(if form == Form::Short { b"*1" } else { b" * 1" });
        out.extend_from_slice(unit.as_bytes());
    }
    out.push(b')');
}

fn comma(form: Form) -> &'static [u8] {
    if form == Form::Short { b"," } else { b", " }
}

/// Writes the name of a color or its hexadecimal digits, the shorter one if
/// `short`. False if it has neither.
fn write_hex(out: &mut Vec<u8>, rgb: [f64; 3], short: bool) -> bool {
    let hex = |v: f64| fuzzy_int(v).filter(|i| (0..256).contains(i)).map(|i| i as u32);
    let [Some(r), Some(g), Some(b)] = rgb.map(hex) else { return false };
    let double = short && [r, g, b].iter().all(|v| v % 17 == 0);
    let longest = if !short {
        usize::MAX
    } else if double {
        4
    } else {
        7
    };
    if let Some(name) = name_of(r << 16 | g << 8 | b).filter(|name| name.len() <= longest) {
        out.extend_from_slice(name.as_bytes());
        return true;
    }
    out.push(b'#');
    for v in [r, g, b] {
        let digits = [v >> 4, v & 15].map(|d| b"0123456789abcdef"[d as usize]);
        out.extend_from_slice(&digits[usize::from(double)..]);
    }
    true
}

/// Channels that are not all integers are written as percentages, which old
/// browsers don't round.
fn write_rgb(out: &mut Vec<u8>, rgb: [f64; 3], alpha: f64, form: Form) {
    out.extend_from_slice(if fuzzy_eq(alpha, 1.0) { b"rgb(" } else { b"rgba(" });
    let integer =
        |&v: &f64| v.is_finite() && if form == Form::Inspect { fuzzy_eq(v, v.round()) } else { v == v.round() };
    let integers = rgb.iter().all(integer);
    for (i, v) in rgb.into_iter().enumerate() {
        if i > 0 {
            out.extend_from_slice(comma(form));
        }
        if integers {
            // Never -0.
            write_f64(out, v.round() + 0.0);
        } else {
            write_channel(out, v * 100.0 / 255.0, "%", form);
        }
    }
    write_alpha(out, alpha, form);
}

fn write_alpha(out: &mut Vec<u8>, alpha: f64, form: Form) {
    if !fuzzy_eq(alpha, 1.0) {
        out.extend_from_slice(comma(form));
        write_number(out, alpha, form);
    }
    out.push(b')');
}
