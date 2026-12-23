//! Legacy colors: RGB, HSL and HWB.

use super::base::NONE;
use super::number::*;

pub static NAMES: [(&str, u32); 148] = [
    ("aliceblue", 0xf0f8ff), ("antiquewhite", 0xfaebd7), ("aqua", 0x00ffff), ("aquamarine", 0x7fffd4),
    ("azure", 0xf0ffff), ("beige", 0xf5f5dc), ("bisque", 0xffe4c4), ("black", 0x000000),
    ("blanchedalmond", 0xffebcd), ("blue", 0x0000ff), ("blueviolet", 0x8a2be2), ("brown", 0xa52a2a),
    ("burlywood", 0xdeb887), ("cadetblue", 0x5f9ea0), ("chartreuse", 0x7fff00), ("chocolate", 0xd2691e),
    ("coral", 0xff7f50), ("cornflowerblue", 0x6495ed), ("cornsilk", 0xfff8dc), ("crimson", 0xdc143c),
    ("cyan", 0x00ffff), ("darkblue", 0x00008b), ("darkcyan", 0x008b8b), ("darkgoldenrod", 0xb8860b),
    ("darkgray", 0xa9a9a9), ("darkgreen", 0x006400), ("darkgrey", 0xa9a9a9), ("darkkhaki", 0xbdb76b),
    ("darkmagenta", 0x8b008b), ("darkolivegreen", 0x556b2f), ("darkorange", 0xff8c00), ("darkorchid", 0x9932cc),
    ("darkred", 0x8b0000), ("darksalmon", 0xe9967a), ("darkseagreen", 0x8fbc8f), ("darkslateblue", 0x483d8b),
    ("darkslategray", 0x2f4f4f), ("darkslategrey", 0x2f4f4f), ("darkturquoise", 0x00ced1), ("darkviolet", 0x9400d3),
    ("deeppink", 0xff1493), ("deepskyblue", 0x00bfff), ("dimgray", 0x696969), ("dimgrey", 0x696969),
    ("dodgerblue", 0x1e90ff), ("firebrick", 0xb22222), ("floralwhite", 0xfffaf0), ("forestgreen", 0x228b22),
    ("fuchsia", 0xff00ff), ("gainsboro", 0xdcdcdc), ("ghostwhite", 0xf8f8ff), ("gold", 0xffd700),
    ("goldenrod", 0xdaa520), ("gray", 0x808080), ("green", 0x008000), ("greenyellow", 0xadff2f),
    ("grey", 0x808080), ("honeydew", 0xf0fff0), ("hotpink", 0xff69b4), ("indianred", 0xcd5c5c),
    ("indigo", 0x4b0082), ("ivory", 0xfffff0), ("khaki", 0xf0e68c), ("lavender", 0xe6e6fa),
    ("lavenderblush", 0xfff0f5), ("lawngreen", 0x7cfc00), ("lemonchiffon", 0xfffacd), ("lightblue", 0xadd8e6),
    ("lightcoral", 0xf08080), ("lightcyan", 0xe0ffff), ("lightgoldenrodyellow", 0xfafad2), ("lightgray", 0xd3d3d3),
    ("lightgreen", 0x90ee90), ("lightgrey", 0xd3d3d3), ("lightpink", 0xffb6c1), ("lightsalmon", 0xffa07a),
    ("lightseagreen", 0x20b2aa), ("lightskyblue", 0x87cefa), ("lightslategray", 0x778899), ("lightslategrey", 0x778899),
    ("lightsteelblue", 0xb0c4de), ("lightyellow", 0xffffe0), ("lime", 0x00ff00), ("limegreen", 0x32cd32),
    ("linen", 0xfaf0e6), ("magenta", 0xff00ff), ("maroon", 0x800000), ("mediumaquamarine", 0x66cdaa),
    ("mediumblue", 0x0000cd), ("mediumorchid", 0xba55d3), ("mediumpurple", 0x9370db), ("mediumseagreen", 0x3cb371),
    ("mediumslateblue", 0x7b68ee), ("mediumspringgreen", 0x00fa9a), ("mediumturquoise", 0x48d1cc), ("mediumvioletred", 0xc71585),
    ("midnightblue", 0x191970), ("mintcream", 0xf5fffa), ("mistyrose", 0xffe4e1), ("moccasin", 0xffe4b5),
    ("navajowhite", 0xffdead), ("navy", 0x000080), ("oldlace", 0xfdf5e6), ("olive", 0x808000),
    ("olivedrab", 0x6b8e23), ("orange", 0xffa500), ("orangered", 0xff4500), ("orchid", 0xda70d6),
    ("palegoldenrod", 0xeee8aa), ("palegreen", 0x98fb98), ("paleturquoise", 0xafeeee), ("palevioletred", 0xdb7093),
    ("papayawhip", 0xffefd5), ("peachpuff", 0xffdab9), ("peru", 0xcd853f), ("pink", 0xffc0cb),
    ("plum", 0xdda0dd), ("powderblue", 0xb0e0e6), ("purple", 0x800080), ("rebeccapurple", 0x663399),
    ("red", 0xff0000), ("rosybrown", 0xbc8f8f), ("royalblue", 0x4169e1), ("saddlebrown", 0x8b4513),
    ("salmon", 0xfa8072), ("sandybrown", 0xf4a460), ("seagreen", 0x2e8b57), ("seashell", 0xfff5ee),
    ("sienna", 0xa0522d), ("silver", 0xc0c0c0), ("skyblue", 0x87ceeb), ("slateblue", 0x6a5acd),
    ("slategray", 0x708090), ("slategrey", 0x708090), ("snow", 0xfffafa), ("springgreen", 0x00ff7f),
    ("steelblue", 0x4682b4), ("tan", 0xd2b48c), ("teal", 0x008080), ("thistle", 0xd8bfd8),
    ("tomato", 0xff6347), ("turquoise", 0x40e0d0), ("violet", 0xee82ee), ("wheat", 0xf5deb3),
    ("white", 0xffffff), ("whitesmoke", 0xf5f5f5), ("yellow", 0xffff00), ("yellowgreen", 0x9acd32),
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

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Space {
    Rgb,
    Hsl,
    Hwb,
}

#[derive(Clone, Copy, Debug)]
pub struct Color {
    pub space: Space,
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

impl Color {
    pub fn from_rgb(r: f64, g: f64, b: f64, alpha: f64) -> Color {
        Color { space: Space::Rgb, ch: [r, g, b], alpha, format: NONE }
    }

    /// An HSL color. A negative saturation means the opposite hue.
    pub fn from_hsl([hue, s, l]: [f64; 3], alpha: f64, format: u32) -> Color {
        let hue = if s < 0.0 && !fuzzy_eq(s, 0.0) { hue.rem_euclid(360.0) + 180.0 } else { hue };
        Color { space: Space::Hsl, ch: [normal_hue(hue), s.abs(), l], alpha, format }
    }

    pub fn from_hex(rgb: u32, alpha: f64) -> Color {
        Color::from_rgb(f64::from(rgb >> 16 & 255), f64::from(rgb >> 8 & 255), f64::from(rgb & 255), alpha)
    }

    /// RGB channels from 0 to 255, not rounded or clamped.
    pub fn rgb(&self) -> [f64; 3] {
        match self.space {
            Space::Rgb => self.ch,
            Space::Hsl => hsl_to_rgb(self.ch),
            Space::Hwb => {
                let [h, w, b] = self.ch;
                let (w, b) = (w / 100.0, b / 100.0);
                let (w, b) = if w + b > 1.0 { (w / (w + b), b / (w + b)) } else { (w, b) };
                let factor = 1.0 - w - b;
                let hue = h / 360.0;
                let f = |h| (hue_channel(0.0, 1.0, h) * factor + w) * 255.0;
                [f(hue + 1.0 / 3.0), f(hue), f(hue - 1.0 / 3.0)]
            }
        }
    }

    /// Hue in degrees, saturation and lightness in percent.
    pub fn hsl(&self) -> [f64; 3] {
        if self.space == Space::Hsl {
            return self.ch;
        }
        let [r, g, b] = self.rgb().map(|c| c / 255.0);
        let (max, min) = (r.max(g).max(b), r.min(g).min(b));
        let delta = max - min;
        let mut hue = if max == min {
            0.0
        } else if max == r {
            60.0 * (g - b) / delta + 360.0
        } else if max == g {
            60.0 * (b - r) / delta + 120.0
        } else {
            60.0 * (r - g) / delta + 240.0
        };
        let lightness = (min + max) / 2.0;
        let mut saturation = if lightness == 0.0 || lightness == 1.0 {
            0.0
        } else {
            100.0 * (max - lightness) / lightness.min(1.0 - lightness)
        };
        if saturation < 0.0 {
            hue += 180.0;
            saturation = saturation.abs();
        }
        let hue = if fuzzy_eq(saturation, 0.0) { 0.0 } else { normal_hue(hue) };
        [hue, saturation, lightness * 100.0]
    }

    pub fn hwb(&self) -> [f64; 3] {
        if self.space == Space::Hwb {
            return self.ch;
        }
        let rgb = self.rgb();
        let max = rgb[0].max(rgb[1]).max(rgb[2]);
        let min = rgb[0].min(rgb[1]).min(rgb[2]);
        [self.hsl()[0], min / 255.0 * 100.0, 100.0 - max / 255.0 * 100.0]
    }

    /// The same color stored in another space, printed by inference.
    pub fn to(&self, space: Space) -> Color {
        let ch = match space {
            Space::Rgb => self.rgb(),
            Space::Hsl => self.hsl(),
            Space::Hwb => self.hwb(),
        };
        Color { space, ch, alpha: self.alpha, format: NONE }
    }
}

/// From 0 to 360. The detour costs some digits, which `inspect()` shows.
fn normal_hue(hue: f64) -> f64 {
    (hue.rem_euclid(360.0) + 360.0) % 360.0
}

fn hue_channel(m1: f64, m2: f64, mut hue: f64) -> f64 {
    if hue < 0.0 {
        hue += 1.0;
    }
    if hue > 1.0 {
        hue -= 1.0;
    }
    if hue < 1.0 / 6.0 {
        m1 + (m2 - m1) * hue * 6.0
    } else if hue < 0.5 {
        m2
    } else if hue < 2.0 / 3.0 {
        m1 + (m2 - m1) * (2.0 / 3.0 - hue) * 6.0
    } else {
        m1
    }
}

fn hsl_to_rgb([h, s, l]: [f64; 3]) -> [f64; 3] {
    let hue = (h / 360.0).rem_euclid(1.0);
    let (s, l) = (s / 100.0, l / 100.0);
    let m2 = if l <= 0.5 { l * (s + 1.0) } else { l + s - l * s };
    let m1 = l * 2.0 - m2;
    [hue + 1.0 / 3.0, hue, hue - 1.0 / 3.0].map(|h| hue_channel(m1, m2, h) * 255.0)
}

impl Color {
    /// The name of an equal color, if one has a name.
    pub fn name(&self) -> Option<&'static str> {
        if fuzzy_eq(self.alpha, 0.0) {
            return self.rgb().iter().all(|&v| fuzzy_eq(v, 0.0)).then_some("transparent");
        }
        let mut rgb = 0;
        for v in self.rgb() {
            let v = fuzzy_int(v).filter(|v| (0..256).contains(v))?;
            rgb = rgb << 8 | v as u32;
        }
        name_of(rgb).filter(|_| fuzzy_eq(self.alpha, 1.0))
    }

    /// Writes a color that has no source text of its own.
    /// Like `inspect()` for a color just converted, whose hue is missing if it
    /// has no effect.
    pub fn write_converted(&self, out: &mut Vec<u8>) {
        let [_, b, c] = self.ch;
        let name = match self.space {
            Space::Hsl if fuzzy_eq(b, 0.0) => "hsl",
            Space::Hwb if fuzzy_le(100.0, b + c) => "hwb",
            _ => return self.write(out, true),
        };
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(b"(none");
        for v in [b, c] {
            out.push(b' ');
            write_exact(out, v);
            out.push(b'%');
        }
        if !fuzzy_eq(self.alpha, 1.0) {
            out.extend_from_slice(b" / ");
            write_exact(out, self.alpha);
        }
        out.push(b')');
    }

    pub fn write(&self, out: &mut Vec<u8>, inspect: bool) {
        let c = self;
        let opaque = fuzzy_eq(c.alpha, 1.0);
        let write = if inspect { write_exact } else { write_f64 };
        if inspect && c.space == Space::Hwb {
            out.extend_from_slice(b"hwb(");
            write(out, c.ch[0]);
            for v in &c.ch[1..] {
                out.push(b' ');
                write(out, *v);
                out.push(b'%');
            }
            if !opaque {
                out.extend_from_slice(b" / ");
                write(out, c.alpha);
            }
            out.push(b')');
            return;
        }
        let max = if c.space == Space::Rgb { 255.0 } else { 100.0 };
        let bounded = &c.ch[usize::from(c.space != Space::Rgb)..];
        let visible = bounded.iter().all(|&v| fuzzy_le(0.0, v) && fuzzy_le(v, max));
        if c.space == Space::Hsl || !visible && !inspect {
            return write_hsl(out, c, write);
        }
        let rgb = c.rgb();
        let hex = |v: &f64| fuzzy_int(*v).is_some_and(|i| (0..256).contains(&i));
        if c.format == FORMAT_FN || !opaque || !rgb.iter().all(hex) {
            return if c.space == Space::Hwb { write_hsl(out, c, write) } else { write_rgb(out, rgb, c.alpha, write) };
        }
        let hex = rgb.iter().fold(0, |h, v| h << 8 | v.round() as u32);
        if let Some(name) = name_of(hex) {
            out.extend_from_slice(name.as_bytes());
        } else {
            out.push(b'#');
            for shift in (0..6).rev() {
                out.push(b"0123456789abcdef"[(hex >> (shift * 4) & 15) as usize]);
            }
        }
    }
}

impl Color {
    /// Writes a color as compressed CSS, the shortest way there is.
    pub fn write_short(&self, out: &mut Vec<u8>) {
        let opaque = fuzzy_eq(self.alpha, 1.0);
        let max = if self.space == Space::Rgb { 255.0 } else { 100.0 };
        let bounded = &self.ch[usize::from(self.space != Space::Rgb)..];
        let visible = bounded.iter().all(|&v| fuzzy_le(0.0, v) && fuzzy_le(v, max));
        let rgb = self.rgb();
        let hex = |v: &f64| fuzzy_int(*v).filter(|i| (0..256).contains(i)).map(|i| i as u32);
        if let (true, true, [Some(r), Some(g), Some(b)]) = (visible, opaque, [hex(&rgb[0]), hex(&rgb[1]), hex(&rgb[2])]) {
            let double = [r, g, b].iter().all(|v| v % 17 == 0);
            if let Some(name) = name_of(r << 16 | g << 8 | b).filter(|name| name.len() <= if double { 4 } else { 7 }) {
                out.extend_from_slice(name.as_bytes());
                return;
            }
            out.push(b'#');
            for v in [r, g, b] {
                let digits = [v >> 4, v & 15].map(|d| b"0123456789abcdef"[d as usize]);
                out.extend_from_slice(&digits[usize::from(double)..]);
            }
            return;
        }
        let written = |ch: [f64; 3]| {
            ch.map(|v| {
                let mut text = Vec::new();
                write_short(&mut text, v);
                text
            })
        };
        let (rgb, hsl) = (written(rgb), written(self.hsl()));
        let length = |ch: &[Vec<u8>; 3]| ch.iter().map(Vec::len).sum::<usize>();
        // Two more for the signs after the percentages.
        let (name, ch, unit): (&[u8], _, &[u8]) =
            if visible && length(&rgb) <= length(&hsl) + 2 { (b"rgb", rgb, b"") } else { (b"hsl", hsl, b"%") };
        out.extend_from_slice(name);
        out.extend_from_slice(if opaque { b"(" } else { b"a(" });
        for (i, v) in ch.iter().enumerate() {
            if i > 0 {
                out.push(b',');
            }
            out.extend_from_slice(v);
            out.extend_from_slice(if i > 0 { unit } else { b"" });
        }
        if !opaque {
            out.push(b',');
            write_short(out, self.alpha);
        }
        out.push(b')');
    }
}

fn write_rgb(out: &mut Vec<u8>, rgb: [f64; 3], alpha: f64, write: fn(&mut Vec<u8>, f64)) {
    let opaque = fuzzy_eq(alpha, 1.0);
    out.extend_from_slice(if opaque { b"rgb(" } else { b"rgba(" });
    for (i, v) in rgb.iter().enumerate() {
        if i > 0 {
            out.extend_from_slice(b", ");
        }
        write(out, *v);
    }
    if !opaque {
        out.extend_from_slice(b", ");
        write(out, alpha);
    }
    out.push(b')');
}

fn write_hsl(out: &mut Vec<u8>, c: &Color, write: fn(&mut Vec<u8>, f64)) {
    let opaque = fuzzy_eq(c.alpha, 1.0);
    let [h, s, l] = c.hsl();
    out.extend_from_slice(if opaque { b"hsl(" } else { b"hsla(" });
    write(out, h);
    for v in [s, l] {
        out.extend_from_slice(b", ");
        write(out, v);
        out.push(b'%');
    }
    if !opaque {
        out.extend_from_slice(b", ");
        write(out, c.alpha);
    }
    out.push(b')');
}
