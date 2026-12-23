//! Color spaces, and how the channels of a color change between them.

use super::matrices::*;
use super::number::*;
pub use crate::host::ColorSpace as Space;
use std::f64::consts::PI;

/// A channel of a color space.
pub struct Channel {
    pub name: &'static str,
    pub min: f64,
    pub max: f64,
    /// The unit it is shown in: `deg` only for a hue, and `%` even where it is
    /// stored as a fraction.
    pub unit: &'static str,
    /// Must be given as a percentage.
    pub percent: bool,
    /// Whether what a stylesheet writes stays at or above `min` and at or
    /// below `max`.
    pub clamped: (bool, bool),
}

impl Channel {
    const fn new(name: &'static str, min: f64, max: f64) -> Channel {
        Channel { name, min, max, unit: "", percent: false, clamped: (false, false) }
    }
    const fn unit(self, unit: &'static str) -> Channel {
        Channel { unit, ..self }
    }
    const fn percent(self) -> Channel {
        Channel { unit: "%", percent: true, ..self }
    }
    const fn clamped(self, below: bool, above: bool) -> Channel {
        Channel { clamped: (below, above), ..self }
    }

    pub fn is_hue(&self) -> bool {
        self.unit == "deg"
    }
}

pub static ALPHA: Channel = Channel::new("alpha", 0.0, 1.0);
const HUE: Channel = Channel::new("hue", 0.0, 360.0).unit("deg");
const LIGHTNESS: Channel = Channel::new("lightness", 0.0, 100.0).unit("%").clamped(true, true);
const OK_LIGHTNESS: Channel = Channel { max: 1.0, ..LIGHTNESS };

static RGB: [Channel; 3] = [
    Channel::new("red", 0.0, 255.0).clamped(true, true),
    Channel::new("green", 0.0, 255.0).clamped(true, true),
    Channel::new("blue", 0.0, 255.0).clamped(true, true),
];
static HSL: [Channel; 3] = [
    HUE,
    Channel::new("saturation", 0.0, 100.0).percent().clamped(true, false),
    Channel::new("lightness", 0.0, 100.0).percent(),
];
static HWB: [Channel; 3] =
    [HUE, Channel::new("whiteness", 0.0, 100.0).percent(), Channel::new("blackness", 0.0, 100.0).percent()];
static PREDEFINED: [Channel; 3] =
    [Channel::new("red", 0.0, 1.0), Channel::new("green", 0.0, 1.0), Channel::new("blue", 0.0, 1.0)];
static XYZ: [Channel; 3] = [Channel::new("x", 0.0, 1.0), Channel::new("y", 0.0, 1.0), Channel::new("z", 0.0, 1.0)];
static LAB: [Channel; 3] = [LIGHTNESS, Channel::new("a", -125.0, 125.0), Channel::new("b", -125.0, 125.0)];
static LCH: [Channel; 3] = [LIGHTNESS, Channel::new("chroma", 0.0, 150.0).clamped(true, false), HUE];
static OKLAB: [Channel; 3] = [OK_LIGHTNESS, Channel::new("a", -0.4, 0.4), Channel::new("b", -0.4, 0.4)];
static OKLCH: [Channel; 3] = [OK_LIGHTNESS, Channel::new("chroma", 0.0, 0.4).clamped(true, false), HUE];

/// The spaces in which light adds up, in the order of `MATRICES`.
#[derive(Clone, Copy, PartialEq)]
enum Light {
    Srgb,
    DisplayP3,
    A98Rgb,
    ProphotoRgb,
    Rec2020,
    XyzD65,
    XyzD50,
    Lms,
}

impl Space {
    pub fn name(self) -> &'static str {
        match self {
            Space::Rgb => "rgb",
            Space::Hsl => "hsl",
            Space::Hwb => "hwb",
            Space::Srgb => "srgb",
            Space::SrgbLinear => "srgb-linear",
            Space::DisplayP3 => "display-p3",
            Space::DisplayP3Linear => "display-p3-linear",
            Space::A98Rgb => "a98-rgb",
            Space::ProphotoRgb => "prophoto-rgb",
            Space::Rec2020 => "rec2020",
            Space::XyzD65 => "xyz",
            Space::XyzD50 => "xyz-d50",
            Space::Lab => "lab",
            Space::Lch => "lch",
            Space::Oklab => "oklab",
            Space::Oklch => "oklch",
        }
    }

    pub fn named(name: &str) -> Option<Space> {
        use Space::*;
        if name.eq_ignore_ascii_case("xyz-d65") {
            return Some(XyzD65);
        }
        let all = [
            Rgb,
            Hsl,
            Hwb,
            Srgb,
            SrgbLinear,
            DisplayP3,
            DisplayP3Linear,
            A98Rgb,
            ProphotoRgb,
            Rec2020,
            XyzD65,
            XyzD50,
            Lab,
            Lch,
            Oklab,
            Oklch,
        ];
        all.into_iter().find(|s| s.name().eq_ignore_ascii_case(name))
    }

    pub fn channels(self) -> &'static [Channel; 3] {
        match self {
            Space::Rgb => &RGB,
            Space::Hsl => &HSL,
            Space::Hwb => &HWB,
            Space::XyzD65 | Space::XyzD50 => &XYZ,
            Space::Lab => &LAB,
            Space::Lch => &LCH,
            Space::Oklab => &OKLAB,
            Space::Oklch => &OKLCH,
            _ => &PREDEFINED,
        }
    }

    /// One of those that CSS had first. Sass treats their colors as if they
    /// were all in one space.
    #[inline]
    pub fn is_legacy(self) -> bool {
        matches!(self, Space::Rgb | Space::Hsl | Space::Hwb)
    }

    /// Cannot hold every color that people see.
    pub fn is_bounded(self) -> bool {
        self.is_legacy() || std::ptr::eq(self.channels(), &PREDEFINED)
    }

    /// Which channel is the hue.
    #[inline]
    pub fn hue(self) -> Option<usize> {
        match self {
            Space::Hsl | Space::Hwb => Some(0),
            Space::Lch | Space::Oklch => Some(2),
            _ => None,
        }
    }

    /// The linear space it is computed from, and whether each channel is
    /// still to be put on the curve of the space.
    #[inline]
    fn light(self) -> (Light, bool) {
        match self {
            Space::Rgb | Space::Hsl | Space::Hwb | Space::Srgb => (Light::Srgb, true),
            Space::SrgbLinear => (Light::Srgb, false),
            Space::DisplayP3 => (Light::DisplayP3, true),
            Space::DisplayP3Linear => (Light::DisplayP3, false),
            Space::A98Rgb => (Light::A98Rgb, true),
            Space::ProphotoRgb => (Light::ProphotoRgb, true),
            Space::Rec2020 => (Light::Rec2020, true),
            Space::XyzD65 => (Light::XyzD65, false),
            Space::XyzD50 | Space::Lab | Space::Lch => (Light::XyzD50, false),
            Space::Oklab | Space::Oklch => (Light::Lms, false),
        }
    }
}

fn to_linear(space: Light, c: f64) -> f64 {
    let (abs, sign) = (c.abs(), if c == 0.0 { 0.0 } else { c.signum() });
    match space {
        Light::Srgb | Light::DisplayP3 if abs <= 0.04045 => c / 12.92,
        Light::Srgb | Light::DisplayP3 => sign * ((abs + 0.055) / 1.055).powf(2.4),
        Light::A98Rgb => sign * abs.powf(563.0 / 256.0),
        Light::ProphotoRgb if abs <= 16.0 / 512.0 => c / 16.0,
        Light::ProphotoRgb => sign * abs.powf(1.8),
        Light::Rec2020 => sign * abs.powf(2.4),
        _ => c,
    }
}

fn from_linear(space: Light, c: f64) -> f64 {
    let (abs, sign) = (c.abs(), if c == 0.0 { 0.0 } else { c.signum() });
    match space {
        Light::Srgb | Light::DisplayP3 if abs <= 0.0031308 => c * 12.92,
        Light::Srgb | Light::DisplayP3 => sign * (1.055 * abs.powf(1.0 / 2.4) - 0.055),
        Light::A98Rgb => sign * abs.powf(256.0 / 563.0),
        Light::ProphotoRgb if abs >= 1.0 / 512.0 => sign * abs.powf(1.0 / 1.8),
        Light::ProphotoRgb => 16.0 * c,
        Light::Rec2020 => sign * abs.powf(1.0 / 2.4),
        _ => c,
    }
}

fn times(m: &Matrix, [a, b, c]: [f64; 3]) -> [f64; 3] {
    [0, 3, 6].map(|i| m[i] * a + m[i + 1] * b + m[i + 2] * c)
}

/// `n` less the full turns of `turn`. Most hues have none, and the remainder
/// is slow to compute.
#[inline]
pub fn within(n: f64, turn: f64) -> f64 {
    if n >= 0.0 && n < turn { n } else { n.rem_euclid(turn) }
}

fn cube(n: f64) -> f64 {
    n * n * n
}

/// The white of XYZ D50.
const D50: [f64; 3] = [0.3457 / 0.3585, 1.0, (1.0 - 0.3457 - 0.3585) / 0.3585];
const LAB_KAPPA: f64 = 24389.0 / 27.0;
const LAB_EPSILON: f64 = 216.0 / 24389.0;

/// What a color lacks, one bit each. The channels are those of the space, and
/// the others say what the source lacked where the result has channels of
/// another kind.
pub const MISSING: [u8; 3] = [1, 2, 4];
pub const MISSING_ALPHA: u8 = 8;
const NO_CHANNELS: u8 = 7;
const NO_LIGHTNESS: u8 = 16;
const NO_CHROMA: u8 = 32;
const NO_HUE: u8 = 64;
/// Of the channels `a` and `b`.
const NO_A: u8 = 1;
const NO_B: u8 = 2;

/// `bits` if `is`.
#[inline]
fn when(is: bool, bits: u8) -> u8 {
    if is { bits } else { 0 }
}

/// The channels of a color in another space, with the bits of those that are
/// missing. A missing channel is 0 in `ch`.
pub fn convert(from: Space, ch: [f64; 3], missing: u8, to: Space) -> ([f64; 3], u8) {
    let [x, y, z] = ch;
    let none = |i: usize| missing & MISSING[i] != 0;
    // What is missing: the channels that both spaces have in common, or what
    // the channels of `from` say about a color.
    let (mut common, mut lost, mut ab) = (0, 0, 0);
    let mut v = ch;
    match from {
        Space::Rgb => {
            v = ch.map(|c| c / 255.0);
            common = missing & NO_CHANNELS;
        }
        Space::Hsl => {
            v = hsl_to_srgb(ch);
            lost = when(none(0), NO_HUE) | when(none(1), NO_CHROMA) | when(none(2), NO_LIGHTNESS);
        }
        Space::Hwb if none(1) && none(2) => {
            if none(0) {
                return ([0.0; 3], NO_CHANNELS);
            }
            let (ch, missing) = convert(from, [x, 0.0, 0.0], 0, to);
            return match to {
                Space::Hsl => ([ch[0], 0.0, 0.0], MISSING[1] | MISSING[2]),
                Space::Lch | Space::Oklch => ([0.0, 0.0, ch[2]], MISSING[0] | MISSING[1]),
                _ => (ch, missing),
            };
        }
        Space::Hwb => {
            v = hwb_to_srgb(ch);
            lost = when(none(0), NO_HUE);
        }
        Space::Lab | Space::Lch | Space::Oklab | Space::Oklch => {
            let polar = from.hue().is_some();
            let (a, b) = if polar {
                lost = when(none(1), NO_CHROMA) | when(none(2), NO_HUE);
                let radians = z * PI / 180.0;
                (y * radians.cos(), y * radians.sin())
            } else {
                ab = when(none(1), NO_A) | when(none(2), NO_B);
                (y, z)
            };
            lost |= when(none(0), NO_LIGHTNESS);
            (lost, ab) = without_color(lost, ab);
            match (from, to) {
                (Space::Lch, Space::Lab) => {
                    let ab = if none(0) || fuzzy_eq(x, 0.0) { NO_A | NO_B } else { ab };
                    return ([x, a, b], when(none(0), MISSING[0]) | ab << 1);
                }
                (Space::Lab, Space::Lch) | (Space::Oklab, Space::Oklch) => return polar_channels([x, a, b], lost),
                (Space::Lab | Space::Lch, _) => {
                    let cubed = |c: f64| {
                        let cube = cube(c);
                        if cube > LAB_EPSILON { cube } else { (116.0 * c - 16.0) / LAB_KAPPA }
                    };
                    let f = (x + 16.0) / 116.0;
                    let y = if x > LAB_KAPPA * LAB_EPSILON { cube(f) } else { x / LAB_KAPPA };
                    v = [cubed(a / 500.0 + f) * D50[0], y * D50[1], cubed(f - b / 200.0) * D50[2]];
                }
                _ => v = times(&OKLAB_TO_LMS, [x, a, b]).map(cube),
            }
        }
        _ => common = missing & NO_CHANNELS,
    }
    (lost, ab) = without_color(lost, ab);
    let nothing = NO_LIGHTNESS | NO_CHROMA | NO_HUE;
    if common == NO_CHANNELS || lost & nothing == nothing {
        return ([0.0; 3], NO_CHANNELS);
    }

    let ((light, curved), (wanted, curve)) = (from.light(), to.light());
    if light != wanted {
        let linear = if curved { v.map(|c| to_linear(light, c)) } else { v };
        v = times(&MATRICES[light as usize][wanted as usize], linear);
        if curve {
            v = v.map(|c| from_linear(wanted, c));
        }
    } else if curved && !curve {
        v = v.map(|c| to_linear(light, c));
    } else if curve && !curved {
        v = v.map(|c| from_linear(light, c));
    }

    let lost_when = |bits: u8, i: usize| when(lost & bits == bits, MISSING[i]);
    match to {
        Space::Rgb => (v.map(|c| c * 255.0), common),
        Space::Hsl => {
            let ch = srgb_to_hsl(v);
            let gray = when(fuzzy_eq(ch[1], 0.0), MISSING[0]);
            (ch, lost_when(NO_HUE, 0) | gray | lost_when(NO_CHROMA, 1) | lost_when(NO_LIGHTNESS, 2))
        }
        Space::Hwb => {
            let (hue, min, max) = hue_and_range(v);
            let (white, black) = (min * 100.0, 100.0 - max * 100.0);
            let gray = when(fuzzy_le(100.0, white + black), MISSING[0]);
            let both = NO_CHROMA | NO_LIGHTNESS;
            ([hue, white, black], lost_when(NO_HUE, 0) | gray | lost_when(both, 1) | lost_when(both, 2))
        }
        Space::Lab | Space::Lch | Space::Oklab | Space::Oklch => {
            let lab = if wanted == Light::Lms {
                let root = |c: f64| c.abs().powf(1.0 / 3.0) * if c == 0.0 { 0.0 } else { c.signum() };
                times(&LMS_TO_OKLAB, v.map(root))
            } else {
                let f = |c: f64| if c > LAB_EPSILON { c.powf(1.0 / 3.0) } else { (LAB_KAPPA * c + 16.0) / 116.0 };
                let [x, y, z] = [f(v[0] / D50[0]), f(v[1] / D50[1]), f(v[2] / D50[2])];
                [116.0 * y - 16.0, 500.0 * (x - y), 200.0 * (y - z)]
            };
            if to.hue().is_some() { polar_channels(lab, lost) } else { (lab, lost_when(NO_LIGHTNESS, 0) | ab << 1) }
        }
        _ => (v, common),
    }
}

/// A color without `a` and `b` has neither chroma nor hue, and the reverse.
fn without_color(lost: u8, ab: u8) -> (u8, u8) {
    let both = NO_CHROMA | NO_HUE;
    if ab == NO_A | NO_B {
        (lost | both, ab)
    } else if lost & both == both {
        (lost, NO_A | NO_B)
    } else {
        (lost, ab)
    }
}

/// The lightness, chroma and hue of a color with lightness, `a` and `b`.
fn polar_channels([l, a, b]: [f64; 3], lost: u8) -> ([f64; 3], u8) {
    let chroma = (a * a + b * b).sqrt();
    let hue = b.atan2(a) * 180.0 / PI;
    let gray = lost & NO_HUE != 0 || fuzzy_eq(chroma, 0.0);
    let missing =
        when(lost & NO_LIGHTNESS != 0, MISSING[0]) | when(lost & NO_CHROMA != 0, MISSING[1]) | when(gray, MISSING[2]);
    ([l, chroma, if hue < 0.0 { hue + 360.0 } else { hue }], missing)
}

/// The hue in degrees, the lowest and the highest channel.
fn hue_and_range([r, g, b]: [f64; 3]) -> (f64, f64, f64) {
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let delta = max - min;
    // Unlike here, NaN wins in Dart.
    if r.is_nan() || g.is_nan() || b.is_nan() {
        return (0.0, f64::NAN, f64::NAN);
    }
    let hue = if max == min {
        0.0
    } else if max == r {
        60.0 * (g - b) / delta + 360.0
    } else if max == g {
        60.0 * (b - r) / delta + 120.0
    } else {
        60.0 * (r - g) / delta + 240.0
    };
    (hue, min, max)
}

/// Hue in degrees, saturation and lightness in percent.
fn srgb_to_hsl(rgb: [f64; 3]) -> [f64; 3] {
    let (mut hue, min, max) = hue_and_range(rgb);
    let lightness = (min + max) / 2.0;
    let saturation = if lightness == 0.0 || lightness == 1.0 {
        0.0
    } else {
        100.0 * (max - lightness) / lightness.min(1.0 - lightness)
    };
    if saturation < 0.0 {
        hue += 180.0;
    }
    [hue, saturation.abs(), lightness * 100.0]
}

fn hsl_to_srgb([h, s, l]: [f64; 3]) -> [f64; 3] {
    let hue = within(h / 360.0, 1.0);
    let (s, l) = (s / 100.0, l / 100.0);
    let m2 = if l <= 0.5 { l * (s + 1.0) } else { l + s - l * s };
    let m1 = l * 2.0 - m2;
    [hue + 1.0 / 3.0, hue, hue - 1.0 / 3.0].map(|h| hue_channel(m1, m2, h))
}

fn hwb_to_srgb([h, w, b]: [f64; 3]) -> [f64; 3] {
    let hue = within(h, 360.0) / 360.0;
    let (w, b) = (w / 100.0, b / 100.0);
    let (w, b) = if w + b > 1.0 { (w / (w + b), b / (w + b)) } else { (w, b) };
    let factor = 1.0 - w - b;
    [hue + 1.0 / 3.0, hue, hue - 1.0 / 3.0].map(|h| hue_channel(0.0, 1.0, h) * factor + w)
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
