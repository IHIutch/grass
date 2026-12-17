//! CSS Color Level 4 color representation.
//!
//! Colors are stored in their native color space with three channels and an alpha.
//! Legacy spaces (RGB, HSL, HWB) use their traditional channel ranges:
//! - RGB: red/green/blue in [0, 255]
//! - HSL: hue in [0, 360], saturation/lightness in [0, 100] (matches dart-sass's
//!   internal storage, which is already 100-scaled)
//! - HWB: hue in [0, 360], whiteness/blackness in [0, 100] (same as above)
//!
//! Modern spaces store channels in their natural ranges per CSS Color Level 4.
//!
//! Channels may be `None` to represent the CSS "missing" component (`none` keyword).
//! This is important for interpolation behavior in CSS Color 4.

use crate::value::{fuzzy_round, Number};
pub(crate) use name::NAMED_COLORS;
pub(crate) use space::{ColorSpace, HueInterpolationMethod};

pub(crate) mod conversion;
mod name;
pub(crate) mod space;

#[derive(Debug, Clone)]
pub struct Color {
    /// The color space this color is stored in.
    space: ColorSpace,
    /// Three channel values in the native space, or None for missing channels.
    channels: [Option<f64>; 3],
    /// Alpha channel (0.0-1.0), or None for missing alpha.
    alpha: Option<f64>,
    /// How this color should be serialized.
    pub(crate) format: ColorFormat,
}

#[derive(Debug, Clone, Eq, PartialEq)]
pub(crate) enum ColorFormat {
    Rgb,
    Hsl,
    /// Literal string from source text. Either a named color like `red` or a hex color
    Literal(String),
    /// Use the most appropriate format
    Infer,
}

impl PartialEq for Color {
    fn eq(&self, other: &Self) -> bool {
        // Check alpha equality: none != explicit value
        match (self.alpha, other.alpha) {
            (None, Some(_)) | (Some(_), None) => return false,
            (Some(a), Some(b)) => {
                let a_clamped = a.clamp(0.0, 1.0);
                let b_clamped = b.clamp(0.0, 1.0);
                if Number(a_clamped) != Number(b_clamped) && !(a_clamped >= 1.0 && b_clamped >= 1.0)
                {
                    return false;
                }
            }
            (None, None) => {}
        }

        let self_legacy = self.space.is_legacy();
        let other_legacy = other.space.is_legacy();

        if self_legacy && other_legacy {
            // For legacy colors in the same space, none != explicit value
            // For legacy colors in different spaces, none channels are treated
            // as their default value (0) during comparison via RGB conversion
            if self.space == other.space {
                for i in 0..3 {
                    match (self.channels[i], other.channels[i]) {
                        (None, Some(_)) | (Some(_), None) => return false,
                        _ => {}
                    }
                }
            }

            // Legacy colors compare via exact RGB values (no rounding)
            let s = self.to_rgb_channels_raw();
            let o = other.to_rgb_channels_raw();

            Number(s[0]) == Number(o[0])
                && Number(s[1]) == Number(o[1])
                && Number(s[2]) == Number(o[2])
        } else if !self_legacy && !other_legacy {
            // Modern colors: must be same space, and none != 0
            if self.space != other.space {
                return false;
            }

            for i in 0..3 {
                match (self.channels[i], other.channels[i]) {
                    (None, None) => continue,
                    (None, Some(_)) | (Some(_), None) => return false,
                    (Some(a), Some(b)) => {
                        if Number(a) != Number(b) {
                            return false;
                        }
                    }
                }
            }
            true
        } else {
            // Legacy vs modern: never equal
            false
        }
    }
}

impl Eq for Color {}

impl Color {
    /// Match named colors by value, without rounding fractional channels to a name.
    pub(crate) fn name(&self) -> Option<&'static str> {
        // HSL and HWB resolve missing components during RGB conversion.
        // A missing RGB component itself cannot match a named color.
        if !self.space.is_legacy()
            || (self.space == ColorSpace::Rgb && self.channels.contains(&None))
        {
            return None;
        }
        let rgb = self.to_rgb_channels_raw();
        let bytes = rgb.map(|v| v.round() as u8);
        if rgb
            .iter()
            .zip(bytes)
            .any(|(&v, byte)| Number(v) != Number(f64::from(byte)))
        {
            return None;
        }
        let alpha = Number(self.alpha?);
        if alpha == Number(1.0) {
            NAMED_COLORS.get_by_rgba(bytes).copied()
        } else if alpha == Number(0.0) && bytes == [0; 3] {
            Some("transparent")
        } else {
            None
        }
    }

    /// Get the RGB channel values [red, green, blue] in 0-255 range.
    /// Converts from native space if necessary.
    pub(crate) fn to_rgb_channels(&self) -> [f64; 3] {
        let raw = self.to_rgb_channels_raw();
        match self.space {
            ColorSpace::Rgb => raw,
            ColorSpace::Hsl | ColorSpace::Hwb => [
                fuzzy_round(raw[0]),
                fuzzy_round(raw[1]),
                fuzzy_round(raw[2]),
            ],
            _ => raw,
        }
    }

    /// Raw RGB channel values without rounding, for out-of-gamut/fractional detection.
    pub(crate) fn to_rgb_channels_raw(&self) -> [f64; 3] {
        let c0 = self.channels[0].unwrap_or(0.0);
        let c1 = self.channels[1].unwrap_or(0.0);
        let c2 = self.channels[2].unwrap_or(0.0);

        match self.space {
            ColorSpace::Rgb => [c0, c1, c2],
            ColorSpace::Hsl => {
                let srgb = conversion::hsl_to_srgb(c0, c1, c2);
                [srgb[0] * 255.0, srgb[1] * 255.0, srgb[2] * 255.0]
            }
            ColorSpace::Hwb => {
                let srgb = conversion::hwb_to_srgb(c0, c1, c2);
                [srgb[0] * 255.0, srgb[1] * 255.0, srgb[2] * 255.0]
            }
            _ => {
                // Modern spaces: convert through XYZ to sRGB, scale to 0-255
                let srgb = conversion::convert([c0, c1, c2], self.space, ColorSpace::SRgb);
                [srgb[0] * 255.0, srgb[1] * 255.0, srgb[2] * 255.0]
            }
        }
    }

    /// Get the HSL channel values (hue, saturation, lightness).
    /// Returns (hue 0-360, saturation 0-100, lightness 0-100).
    fn to_hsl_channels(&self) -> [f64; 3] {
        match self.space {
            ColorSpace::Hsl => [
                self.channels[0].unwrap_or(0.0),
                self.channels[1].unwrap_or(0.0),
                self.channels[2].unwrap_or(0.0),
            ],
            _ => {
                let rgb = self.to_rgb_channels();
                conversion::srgb_to_hsl(rgb[0] / 255.0, rgb[1] / 255.0, rgb[2] / 255.0)
            }
        }
    }

    pub fn color_space(&self) -> ColorSpace {
        self.space
    }

    /// Get the raw channel values (with None for missing channels).
    pub fn raw_channels(&self) -> [Option<f64>; 3] {
        self.channels
    }

    /// Get the raw alpha value (None for missing alpha).
    pub fn raw_alpha(&self) -> Option<f64> {
        self.alpha
    }
}

// ---- Legacy constructors ----
impl Color {
    pub(crate) const fn new_rgba(
        red: Number,
        green: Number,
        blue: Number,
        alpha: Number,
        format: ColorFormat,
    ) -> Color {
        Color {
            space: ColorSpace::Rgb,
            channels: [Some(red.0), Some(green.0), Some(blue.0)],
            alpha: Some(alpha.0),
            format,
        }
    }

    /// Create from named color lookup (rgba bytes).
    pub fn new(red: u8, green: u8, blue: u8, alpha: u8, format: String) -> Self {
        Color {
            space: ColorSpace::Rgb,
            channels: [Some(red as f64), Some(green as f64), Some(blue as f64)],
            alpha: Some(alpha as f64 / 255.0),
            format: ColorFormat::Literal(format),
        }
    }

    /// Create a new `Color` with just RGBA values.
    /// Color representation is created automatically.
    pub fn from_rgba(red: Number, green: Number, blue: Number, alpha: Number) -> Self {
        Color {
            space: ColorSpace::Rgb,
            channels: [
                Some(fuzzy_round(red.0).clamp(0.0, 255.0)),
                Some(fuzzy_round(green.0).clamp(0.0, 255.0)),
                Some(fuzzy_round(blue.0).clamp(0.0, 255.0)),
            ],
            alpha: Some(alpha.clamp(0.0, 1.0).0),
            format: ColorFormat::Infer,
        }
    }

    pub fn from_rgba_fn(red: Number, green: Number, blue: Number, alpha: Number) -> Self {
        // NaN clamps to min (0) for RGB channels and alpha, per CSS spec
        fn nan_clamp(v: f64, min: f64, max: f64) -> f64 {
            if v.is_nan() {
                min
            } else {
                v.clamp(min, max)
            }
        }
        Color {
            space: ColorSpace::Rgb,
            channels: [
                Some(nan_clamp(red.0, 0.0, 255.0)),
                Some(nan_clamp(green.0, 0.0, 255.0)),
                Some(nan_clamp(blue.0, 0.0, 255.0)),
            ],
            alpha: Some(nan_clamp(alpha.0, 0.0, 1.0)),
            format: ColorFormat::Rgb,
        }
    }

    /// Create RGBA representation from HSLA values.
    /// hue in degrees, saturation and lightness in [0, 100].
    pub fn from_hsla(hue: Number, saturation: Number, lightness: Number, alpha: Number) -> Self {
        let hue = hue % Number(360.0);
        // NaN saturation → 0 (dart-sass behavior), clamp finite to non-negative
        let sat = if saturation.0.is_nan() {
            0.0
        } else {
            saturation.0.max(0.0)
        };
        // NaN alpha clamps to 0, per CSS spec
        let alpha_val = if alpha.0.is_nan() {
            0.0
        } else {
            alpha.clamp(0.0, 1.0).0
        };
        Color {
            space: ColorSpace::Hsl,
            channels: [Some(hue.0), Some(sat), Some(lightness.0)],
            alpha: Some(alpha_val),
            format: ColorFormat::Infer,
        }
    }

    pub fn from_hsla_fn(hue: Number, saturation: Number, luminance: Number, alpha: Number) -> Self {
        let mut color = Self::from_hsla(hue, saturation, luminance, alpha);
        color.format = ColorFormat::Hsl;
        color
    }

    /// Create a color in any color space with explicit channels and alpha.
    /// Channels and alpha can be None to represent CSS "none" (missing).
    pub(crate) fn for_space(
        space: ColorSpace,
        channels: [Option<f64>; 3],
        alpha: Option<f64>,
        format: ColorFormat,
    ) -> Self {
        Color {
            space,
            channels,
            alpha,
            format,
        }
    }

    pub fn from_hwb(hue: Number, white: Number, black: Number, alpha: Number) -> Color {
        let h = hue.rem_euclid(360.0);
        let mut w = white.0;
        let mut b = black.0;

        // When whiteness + blackness > 100, normalize proportionally (CSS Color 4 spec)
        let sum = w + b;
        if sum > 100.0 {
            w = w * 100.0 / sum;
            b = b * 100.0 / sum;
        }

        // NaN alpha clamps to 0, per CSS spec
        let alpha_val = if alpha.0.is_nan() {
            0.0
        } else {
            alpha.0.clamp(0.0, 1.0)
        };

        Color {
            space: ColorSpace::Hwb,
            channels: [Some(h), Some(w), Some(b)],
            alpha: Some(alpha_val),
            format: ColorFormat::Infer,
        }
    }
}

// ---- RGBA getters ----
impl Color {
    pub fn red(&self) -> Number {
        Number(self.to_rgb_channels()[0]).round()
    }

    pub fn green(&self) -> Number {
        Number(self.to_rgb_channels()[1]).round()
    }

    pub fn blue(&self) -> Number {
        Number(self.to_rgb_channels()[2]).round()
    }

    /// Mix two colors together with weight.
    /// Algorithm adapted from dart-sass.
    pub fn mix(&self, other: &Color, weight: Number) -> Self {
        let weight = weight.clamp(0.0, 100.0);
        let normalized_weight = weight * Number(2.0) - Number::one();
        let alpha_distance = self.alpha() - other.alpha();

        let combined_weight1 = if normalized_weight * alpha_distance == Number(-1.0) {
            normalized_weight
        } else {
            (normalized_weight + alpha_distance)
                / (Number::one() + normalized_weight * alpha_distance)
        };
        let weight1 = (combined_weight1 + Number::one()) / Number(2.0);
        let weight2 = Number::one() - weight1;

        let self_rgb = self.to_rgb_channels_raw();
        let other_rgb = other.to_rgb_channels_raw();

        Color {
            space: ColorSpace::Rgb,
            channels: [
                Some(
                    (Number(self_rgb[0]) * weight1 + Number(other_rgb[0]) * weight2)
                        .0
                        .clamp(0.0, 255.0),
                ),
                Some(
                    (Number(self_rgb[1]) * weight1 + Number(other_rgb[1]) * weight2)
                        .0
                        .clamp(0.0, 255.0),
                ),
                Some(
                    (Number(self_rgb[2]) * weight1 + Number(other_rgb[2]) * weight2)
                        .0
                        .clamp(0.0, 255.0),
                ),
            ],
            alpha: Some(
                (self.alpha() * weight + other.alpha() * (Number::one() - weight))
                    .clamp(0.0, 1.0)
                    .0,
            ),
            format: ColorFormat::Infer,
        }
    }

    /// Simple linear interpolation mix in a given color space.
    /// Both colors must already be in the target space.
    /// weight is the proportion of self (1.0 = 100% self, 0.0 = 100% other).
    fn mix_in_space(&self, other: &Color, weight: Number, space: ColorSpace) -> Color {
        let w1 = weight.0;
        let w2 = 1.0 - w1;

        let channels: [Option<f64>; 3] = std::array::from_fn(|i| {
            let v1 = self.channels[i].unwrap_or(0.0);
            let v2 = other.channels[i].unwrap_or(0.0);
            Some(v1 * w1 + v2 * w2)
        });

        let a1 = self.alpha.unwrap_or(1.0);
        let a2 = other.alpha.unwrap_or(1.0);

        Color {
            space,
            channels,
            alpha: Some(a1 * w1 + a2 * w2),
            format: ColorFormat::Infer,
        }
    }

    /// CSS Color 4 interpolation with full support for:
    /// - Hue interpolation methods (polar spaces)
    /// - Missing channel handling
    /// - Powerless hue detection
    /// - Premultiplied alpha interpolation
    ///
    /// `weight` is the proportion of `self` (0.0–1.0).
    /// Result is converted back to `self`'s original color space.
    pub fn mix_with_method(
        &self,
        other: &Color,
        weight: f64,
        space: ColorSpace,
        hue_method: HueInterpolationMethod,
    ) -> Color {
        let c1 = self.to_space(space);
        let c2 = other.to_space(space);

        let hue_idx = space.hue_channel_index();

        // Step 1: Resolve missing channels.
        // If one color has `none` for a channel, use the other color's value.
        // If both are `none`, result is `none`.
        // Powerless channels are also treated as missing per CSS Color 4.
        let mut v1 = [0.0_f64; 3];
        let mut v2 = [0.0_f64; 3];
        let mut both_none = [false; 3];

        for i in 0..3 {
            let ch1 = if c1.channels[i].is_none() || c1.is_channel_powerless(i) {
                None
            } else {
                c1.channels[i]
            };
            let ch2 = if c2.channels[i].is_none() || c2.is_channel_powerless(i) {
                None
            } else {
                c2.channels[i]
            };

            match (ch1, ch2) {
                (None, None) => {
                    both_none[i] = true;
                    v1[i] = 0.0;
                    v2[i] = 0.0;
                }
                (None, Some(val)) => {
                    v1[i] = val;
                    v2[i] = val;
                }
                (Some(val), None) => {
                    v1[i] = val;
                    v2[i] = val;
                }
                (Some(a), Some(b)) => {
                    v1[i] = a;
                    v2[i] = b;
                }
            }
        }

        // Step 2: Hue interpolation adjustment (only for polar spaces with a hue channel)
        if let Some(hi) = hue_idx {
            if !both_none[hi] {
                let h1 = v1[hi].rem_euclid(360.0);
                let h2 = v2[hi].rem_euclid(360.0);
                let (adj1, adj2) = adjust_hue(h1, h2, hue_method);
                v1[hi] = adj1;
                v2[hi] = adj2;
            }
        }

        // Step 3: Premultiplied alpha interpolation
        let a1 = c1.alpha.unwrap_or(1.0);
        let a2 = c2.alpha.unwrap_or(1.0);

        let w1 = weight;
        let w2 = 1.0 - weight;

        let result_alpha = a1 * w1 + a2 * w2;

        // Premultiply non-hue, non-both-none channels by alpha
        let mut result_channels: [Option<f64>; 3] = [None; 3];

        for i in 0..3 {
            if both_none[i] {
                result_channels[i] = None;
                continue;
            }

            let is_hue = hue_idx == Some(i);

            if is_hue {
                // Hue is not premultiplied
                result_channels[i] = Some((v1[i] * w1 + v2[i] * w2).rem_euclid(360.0));
            } else {
                // Premultiplied alpha interpolation for non-hue channels
                let pm1 = v1[i] * a1;
                let pm2 = v2[i] * a2;
                let pm_result = pm1 * w1 + pm2 * w2;

                if result_alpha == 0.0 {
                    result_channels[i] = Some(0.0);
                } else {
                    result_channels[i] = Some(pm_result / result_alpha);
                }
            }
        }

        let result = Color {
            space,
            channels: result_channels,
            alpha: Some(result_alpha),
            format: ColorFormat::Infer,
        };

        // Convert back to original space
        if self.space != space {
            result.to_space(self.space)
        } else {
            result
        }
    }
}

// ---- HSLA getters ----
impl Color {
    /// Calculate hue (0-360 degrees)
    pub fn hue(&self) -> Number {
        if self.space == ColorSpace::Hsl {
            return Number(self.channels[0].unwrap_or(0.0));
        }

        let hsl = self.to_hsl_channels();
        Number(hsl[0]) % Number(360.0)
    }

    /// Calculate saturation (0-100%)
    pub fn saturation(&self) -> Number {
        if self.space == ColorSpace::Hsl {
            return Number(self.channels[1].unwrap_or(0.0));
        }

        let rgb = self.to_rgb_channels();
        let red = Number(rgb[0]) / Number(255.0);
        let green = Number(rgb[1]) / Number(255.0);
        let blue = Number(rgb[2]) / Number(255.0);

        let min = red.min(green.min(blue));
        let max = red.max(green.max(blue));

        if min == max {
            return Number::zero();
        }

        let delta = max - min;
        let sum = max + min;

        let s = delta
            / if sum > Number::one() {
                Number(2.0) - sum
            } else {
                sum
            };

        s.abs() * Number(100.0)
    }

    /// Calculate lightness (0-100%)
    pub fn lightness(&self) -> Number {
        if self.space == ColorSpace::Hsl {
            return Number(self.channels[2].unwrap_or(0.0));
        }

        let rgb = self.to_rgb_channels();
        let red = Number(rgb[0]) / Number(255.0);
        let green = Number(rgb[1]) / Number(255.0);
        let blue = Number(rgb[2]) / Number(255.0);
        let min = red.min(green.min(blue));
        let max = red.max(green.max(blue));
        ((min + max) / Number(2.0)) * Number(100.0)
    }

    pub fn as_hsla(&self) -> (Number, Number, Number, Number) {
        if self.space == ColorSpace::Hsl {
            return (
                Number(self.channels[0].unwrap_or(0.0)),
                Number(self.channels[1].unwrap_or(0.0)),
                Number(self.channels[2].unwrap_or(0.0)),
                self.alpha(),
            );
        }

        let rgb = self.to_rgb_channels();
        let red = Number(rgb[0]) / Number(255.0);
        let green = Number(rgb[1]) / Number(255.0);
        let blue = Number(rgb[2]) / Number(255.0);
        let min = red.min(green.min(blue));
        let max = red.max(green.max(blue));

        let lightness = (min + max) / Number(2.0);

        let saturation = if min == max {
            Number::zero()
        } else {
            let d = max - min;
            let mm = max + min;
            d / if mm > Number::one() {
                Number(2.0) - mm
            } else {
                mm
            }
        };

        let mut hue = if min == max {
            Number::zero()
        } else if blue == max {
            Number(4.0) + (red - green) / (max - min)
        } else if green == max {
            Number(2.0) + (blue - red) / (max - min)
        } else {
            (green - blue) / (max - min)
        };

        if hue.is_negative() {
            hue += Number(360.0);
        }

        hue *= Number(60.0);

        (
            hue % Number(360.0),
            saturation * Number(100.0),
            lightness * Number(100.0),
            self.alpha(),
        )
    }

    /// If this color was created from an HSL function call, preserve that format.
    fn hsl_format_if_preserved(&self) -> ColorFormat {
        match &self.format {
            ColorFormat::Hsl => ColorFormat::Hsl,
            _ => ColorFormat::Infer,
        }
    }

    pub fn adjust_hue(&self, degrees: Number) -> Self {
        let (hue, saturation, luminance, alpha) = self.as_hsla();
        let mut c = Color::from_hsla(hue + degrees, saturation, luminance, alpha);
        c.format = self.hsl_format_if_preserved();
        c
    }

    pub fn lighten(&self, amount: Number) -> Self {
        let (hue, saturation, luminance, alpha) = self.as_hsla();
        let mut c = Color::from_hsla(
            hue,
            saturation,
            (luminance + amount).clamp(0.0, 100.0),
            alpha,
        );
        c.format = self.hsl_format_if_preserved();
        c
    }

    pub fn darken(&self, amount: Number) -> Self {
        let (hue, saturation, luminance, alpha) = self.as_hsla();
        let mut c = Color::from_hsla(
            hue,
            saturation,
            (luminance - amount).clamp(0.0, 100.0),
            alpha,
        );
        c.format = self.hsl_format_if_preserved();
        c
    }

    pub fn saturate(&self, amount: Number) -> Self {
        let (hue, saturation, luminance, alpha) = self.as_hsla();
        let mut c = Color::from_hsla(
            hue,
            (saturation + amount).clamp(0.0, 100.0),
            luminance,
            alpha,
        );
        c.format = self.hsl_format_if_preserved();
        c
    }

    pub fn desaturate(&self, amount: Number) -> Self {
        let (hue, saturation, luminance, alpha) = self.as_hsla();
        let mut c = Color::from_hsla(
            hue,
            (saturation - amount).clamp(0.0, 100.0),
            luminance,
            alpha,
        );
        c.format = self.hsl_format_if_preserved();
        c
    }

    /// Remove all color, producing a grayscale equivalent.
    /// Legacy colors: desaturate in HSL.
    /// Modern colors: zero chroma in OKLch, preserving missing channels.
    pub fn grayscale(&self) -> Self {
        use crate::color::space::ColorSpace;

        if self.space.is_legacy() {
            // Legacy path: work in HSL, preserve missing channels
            let in_hsl = self.to_space(ColorSpace::Hsl);
            let gray_hsl = Color {
                space: ColorSpace::Hsl,
                channels: [in_hsl.channels[0], Some(0.0), in_hsl.channels[2]],
                alpha: in_hsl.alpha,
                format: self.hsl_format_if_preserved(),
            };
            if self.color_space() != ColorSpace::Hsl {
                gray_hsl.to_space(self.color_space())
            } else {
                gray_hsl
            }
        } else {
            // Modern path: zero chroma in OKLch, then convert back.
            // Preserve original hue value if already in OKLch; otherwise let
            // to_space handle powerless hue (sets to None).
            let in_oklch = self.to_space(ColorSpace::Oklch);
            let mut channels = in_oklch.channels;
            channels[1] = Some(0.0); // zero chroma
            let gray = Color {
                space: ColorSpace::Oklch,
                channels,
                alpha: in_oklch.alpha,
                format: ColorFormat::Infer,
            };
            if self.space == ColorSpace::Oklch {
                // Already in OKLch: preserve hue value as-is (powerless but explicit)
                gray
            } else {
                gray.to_space(self.space)
            }
        }
    }

    pub fn invert(&self, weight: Number) -> Self {
        if weight.is_zero() {
            return self.clone();
        }

        // For HSL colors, invert in HSL space to avoid
        // precision loss from HSL→RGB→invert→RGB→HSL round trips
        if self.space == ColorSpace::Hsl {
            return self.invert_in_space(self.space, weight);
        }

        let rgb = self.to_rgb_channels_raw();
        let red = 255.0 - rgb[0];
        let green = 255.0 - rgb[1];
        let blue = 255.0 - rgb[2];

        let format = self.hsl_format_if_preserved();

        let inverse = Color {
            space: ColorSpace::Rgb,
            channels: [Some(red), Some(green), Some(blue)],
            alpha: self.alpha,
            format: format.clone(),
        };

        if weight == Number::one() {
            return inverse;
        }

        let mut result = inverse.mix(self, weight);
        result.format = format;
        result
    }

    /// Invert a color in a given color space.
    ///
    /// Channel inversion rules:
    /// - Hue (polar): rotate by 180°
    /// - Chroma/saturation: unchanged (magnitude, not position)
    /// - HWB whiteness/blackness: swap with each other
    /// - All other channels: reflect around midpoint (max + min - value)
    pub fn invert_in_space(&self, space: ColorSpace, weight: Number) -> Self {
        let in_space = self.to_space_for_channel_access(space);

        let channels_def = space.channels();
        let mut inverted_channels: [Option<f64>; 3] = [None; 3];

        // HWB is special: whiteness and blackness swap
        if space == ColorSpace::Hwb {
            inverted_channels[0] = in_space.channels[0].map(|h| (h + 180.0) % 360.0);
            inverted_channels[1] = in_space.channels[2]; // w' = old b
            inverted_channels[2] = in_space.channels[1]; // b' = old w
        } else {
            for (i, ch_def) in channels_def.iter().enumerate() {
                let val = in_space.channels[i];
                inverted_channels[i] = val.map(|v| {
                    if ch_def.is_polar {
                        (v + 180.0) % 360.0
                    } else if ch_def.name == "chroma" || ch_def.name == "saturation" {
                        v
                    } else {
                        ch_def.max + ch_def.min - v
                    }
                });
            }
        }

        let inverse = Color {
            space,
            channels: inverted_channels,
            alpha: in_space.alpha,
            // Preserve the format when staying in the same space
            format: if space == self.color_space() {
                in_space.format.clone()
            } else {
                ColorFormat::Infer
            },
        };

        if weight == Number::one() {
            // Convert back to original space
            if space != self.color_space() {
                inverse.to_space(self.color_space())
            } else {
                inverse
            }
        } else {
            // Mix the inverse with the original, then convert back
            let mixed = inverse.mix_in_space(&in_space, weight, space);
            if space != self.color_space() {
                mixed.to_space(self.color_space())
            } else {
                mixed
            }
        }
    }

    pub fn complement(&self) -> Self {
        // Work in HSL space, preserving missing channels
        let in_hsl = self.to_space(ColorSpace::Hsl);
        let mut channels = in_hsl.channels;
        channels[0] = channels[0].map(|h| (h + 180.0).rem_euclid(360.0));
        let result = Color {
            space: ColorSpace::Hsl,
            channels,
            alpha: in_hsl.alpha,
            format: self.hsl_format_if_preserved(),
        };
        if self.color_space() != ColorSpace::Hsl {
            result.to_space(self.color_space())
        } else {
            result
        }
    }

    /// Complement a color in a given color space (rotate hue by 180 degrees).
    pub fn complement_in_space(&self, space: ColorSpace) -> Self {
        // Use powerless_missing to propagate None from analogous channels
        let in_space = self.to_space_powerless_missing(space);
        let hue_idx = space.hue_channel_index();

        if let Some(idx) = hue_idx {
            let mut channels = in_space.channels;
            channels[idx] = channels[idx].map(|h| (h + 180.0) % 360.0);
            let result = Color {
                space,
                channels,
                alpha: in_space.alpha,
                format: ColorFormat::Infer,
            };
            // Convert back, preserving missing channels
            if space != self.color_space() {
                result.to_space(self.color_space())
            } else {
                result
            }
        } else {
            // Non-polar space: no hue to rotate. Return unchanged.
            self.clone()
        }
    }
}

// ---- Alpha/opacity ----
impl Color {
    pub fn alpha(&self) -> Number {
        Number(self.alpha.unwrap_or(1.0))
    }

    /// Change `alpha` to value given
    pub fn with_alpha(&self, alpha: Number) -> Self {
        let rgb = self.to_rgb_channels_raw();
        Color::for_space(
            ColorSpace::Rgb,
            [
                Some(rgb[0].clamp(0.0, 255.0)),
                Some(rgb[1].clamp(0.0, 255.0)),
                Some(rgb[2].clamp(0.0, 255.0)),
            ],
            Some(alpha.clamp(0.0, 1.0).0),
            ColorFormat::Infer,
        )
    }

    pub fn fade_in(&self, amount: Number) -> Self {
        let rgb = self.to_rgb_channels_raw();
        Color::for_space(
            ColorSpace::Rgb,
            [
                Some(rgb[0].clamp(0.0, 255.0)),
                Some(rgb[1].clamp(0.0, 255.0)),
                Some(rgb[2].clamp(0.0, 255.0)),
            ],
            Some((self.alpha() + amount).clamp(0.0, 1.0).0),
            ColorFormat::Infer,
        )
    }

    pub fn fade_out(&self, amount: Number) -> Self {
        let rgb = self.to_rgb_channels_raw();
        Color::for_space(
            ColorSpace::Rgb,
            [
                Some(rgb[0].clamp(0.0, 255.0)),
                Some(rgb[1].clamp(0.0, 255.0)),
                Some(rgb[2].clamp(0.0, 255.0)),
            ],
            Some((self.alpha() - amount).clamp(0.0, 1.0).0),
            ColorFormat::Infer,
        )
    }
}

// ---- Other ----
impl Color {
    pub fn to_ie_hex_str(&self) -> String {
        format!(
            "#{:02X}{:02X}{:02X}{:02X}",
            fuzzy_round(self.alpha().0 * 255.0) as u8,
            self.red().0 as u8,
            self.green().0 as u8,
            self.blue().0 as u8
        )
    }
}

// ---- HWB getters ----
impl Color {
    pub fn whiteness(&self) -> Number {
        if self.space == ColorSpace::Hwb {
            // Read directly from HWB channels to avoid precision loss
            Number(self.channels[1].unwrap_or(0.0))
        } else {
            let rgb = self.to_rgb_channels_raw();
            (Number(rgb[0].min(rgb[1]).min(rgb[2])) / Number(255.0)) * Number(100.0)
        }
    }

    pub fn blackness(&self) -> Number {
        if self.space == ColorSpace::Hwb {
            // Read directly from HWB channels to avoid precision loss
            Number(self.channels[2].unwrap_or(0.0))
        } else {
            let rgb = self.to_rgb_channels_raw();
            (Number(1.0) - (Number(rgb[0].max(rgb[1]).max(rgb[2])) / Number(255.0))) * Number(100.0)
        }
    }
}

// ---- Color space conversion and query methods ----
impl Color {
    /// Convert this color to a different color space.
    pub fn to_space(&self, target: ColorSpace) -> Self {
        if self.space == target {
            let mut result = self.clone();
            // Ensure correct serialization format for to-space() results
            if target == ColorSpace::Hsl {
                result.format = ColorFormat::Hsl;
            }
            return result;
        }

        let c0 = self.channels[0].unwrap_or(0.0);
        let c1 = self.channels[1].unwrap_or(0.0);
        let c2 = self.channels[2].unwrap_or(0.0);

        let converted = conversion::convert([c0, c1, c2], self.space, target);

        // Propagate missing channels: if a source channel was None and the
        // target has an analogous channel, that target channel becomes None too.
        // Analogous channels can be at different indices (e.g. HSL hue=0, LCH hue=2).
        let new_channels = [
            if should_propagate_none(self.space, &self.channels, target, 0) {
                None
            } else {
                Some(converted[0])
            },
            if should_propagate_none(self.space, &self.channels, target, 1) {
                None
            } else {
                Some(converted[1])
            },
            if should_propagate_none(self.space, &self.channels, target, 2) {
                None
            } else {
                Some(converted[2])
            },
        ];

        let mut new_channels = new_channels;

        if target.is_legacy() {
            // For legacy targets, `none` from analogous source channels
            // is replaced with 0 instead of being propagated as `none`.
            for (i, ch) in new_channels.iter_mut().enumerate() {
                if should_replace_with_zero(self.space, &self.channels, target, i) {
                    *ch = Some(0.0);
                }
            }
        }

        let mut result = Color {
            space: target,
            channels: new_channels,
            alpha: self.alpha,
            format: ColorFormat::Infer,
        };

        // In modern (non-legacy) spaces, set powerless channels to none.
        // E.g. hue is powerless when chroma/saturation is 0.
        // Also set hue to none when chroma was propagated as None from analogous source.
        if !target.is_legacy() {
            for i in 0..3 {
                if result.channels[i].is_some()
                    && (result.is_channel_powerless(i) || result.is_hue_with_missing_chroma(i))
                {
                    result.channels[i] = None;
                }
            }

            // Lab: a and b are powerless when lightness is 0 or missing,
            // but only when converting from LCH or Lab itself.
            // This matches dart-sass, where Lab.convert() applies powerlessAB
            // only when called from LCH.convert() (polar→rectangular delegation).
            // Note: OKLab does NOT have this rule — dart-sass's OKLab converter
            // does not force a,b to None when lightness is 0.
            let apply_lab_powerless = matches!(
                (self.space, target),
                (ColorSpace::Lch, ColorSpace::Lab) | (ColorSpace::Lab, ColorSpace::Lab)
            );
            if apply_lab_powerless {
                let lightness_zero_or_missing = match result.channels[0] {
                    None => true,
                    Some(v) => fuzzy_is_zero(v),
                };
                if lightness_zero_or_missing {
                    result.channels[1] = None;
                    result.channels[2] = None;
                }
            }
        }

        // For legacy target spaces, always use HSL format for HSL/HWB targets.
        // For RGB targets, use HSL only when out of gamut.
        if target == ColorSpace::Hsl || target == ColorSpace::Hwb {
            result.format = ColorFormat::Hsl;
        } else if target == ColorSpace::Rgb {
            // Check if underlying sRGB values are significantly out of gamut.
            let srgb = if target == ColorSpace::Rgb {
                let ch = result.raw_channels();
                [
                    ch[0].unwrap_or(0.0) / 255.0,
                    ch[1].unwrap_or(0.0) / 255.0,
                    ch[2].unwrap_or(0.0) / 255.0,
                ]
            } else {
                // HWB → sRGB
                let ch = result.raw_channels();
                conversion::hwb_to_srgb(
                    ch[0].unwrap_or(0.0),
                    ch[1].unwrap_or(0.0),
                    ch[2].unwrap_or(0.0),
                )
            };

            let out_of_gamut = srgb.iter().any(|v| *v < -0.0001 || *v > 1.0001);

            if out_of_gamut {
                // Convert to HSL and store in HSL space for hsl() format.
                let hsl = conversion::srgb_to_hsl(srgb[0], srgb[1], srgb[2]);
                result.space = ColorSpace::Hsl;
                result.channels = [Some(hsl[0]), Some(hsl[1]), Some(hsl[2])];
                result.format = ColorFormat::Hsl;
            }
        }

        result
    }

    /// Convert this color to a different color space for programmatic channel
    /// access. Unlike `to_space()`, this never switches the internal
    /// representation to HSL for out-of-gamut RGB — it always stores channels
    /// in the requested target space. Used by `channel()`, `same()`, etc.
    pub fn to_space_for_channel_access(&self, target: ColorSpace) -> Self {
        if self.space == target {
            return self.clone();
        }

        let c0 = self.channels[0].unwrap_or(0.0);
        let c1 = self.channels[1].unwrap_or(0.0);
        let c2 = self.channels[2].unwrap_or(0.0);

        let converted = conversion::convert([c0, c1, c2], self.space, target);

        let new_channels = [
            if should_propagate_none(self.space, &self.channels, target, 0) {
                None
            } else {
                Some(converted[0])
            },
            if should_propagate_none(self.space, &self.channels, target, 1) {
                None
            } else {
                Some(converted[1])
            },
            if should_propagate_none(self.space, &self.channels, target, 2) {
                None
            } else {
                Some(converted[2])
            },
        ];

        let mut new_channels = new_channels;

        if target.is_legacy() {
            for (i, ch) in new_channels.iter_mut().enumerate() {
                if should_replace_with_zero(self.space, &self.channels, target, i) {
                    *ch = Some(0.0);
                }
            }
        }

        let format = if target == ColorSpace::Hsl || target == ColorSpace::Hwb {
            ColorFormat::Hsl
        } else {
            ColorFormat::Infer
        };

        Color {
            space: target,
            channels: new_channels,
            alpha: self.alpha,
            format,
        }
    }

    /// Convert to target space, setting powerless channels to None even in
    /// legacy spaces. Matches dart-sass's `toSpace(space, legacyMissing: true)`.
    /// Used by invert() and complement() with $space to detect powerless
    /// channels that become meaningless after conversion.
    pub fn to_space_powerless_missing(&self, target: ColorSpace) -> Self {
        if self.space == target {
            return self.clone();
        }

        // For legacy targets, we need custom conversion that preserves None
        // for analogous channels AND sets powerless channels to None.
        // The normal to_space() replaces analogous None with 0 for legacy.
        if target.is_legacy() {
            let c0 = self.channels[0].unwrap_or(0.0);
            let c1 = self.channels[1].unwrap_or(0.0);
            let c2 = self.channels[2].unwrap_or(0.0);

            let converted = conversion::convert([c0, c1, c2], self.space, target);

            // Propagate None from analogous source channels (like non-legacy does)
            let new_channels = [
                if should_propagate_none_for_legacy(self.space, &self.channels, target, 0) {
                    None
                } else {
                    Some(converted[0])
                },
                if should_propagate_none_for_legacy(self.space, &self.channels, target, 1) {
                    None
                } else {
                    Some(converted[1])
                },
                if should_propagate_none_for_legacy(self.space, &self.channels, target, 2) {
                    None
                } else {
                    Some(converted[2])
                },
            ];

            let mut result = Color {
                space: target,
                channels: new_channels,
                alpha: self.alpha,
                format: ColorFormat::Infer,
            };

            // Also set powerless channels to None.
            // A hue channel is powerless when chroma/saturation is 0, but also
            // when chroma/saturation was set to None by analogous propagation
            // (e.g., hsl(30deg none 40%) → lch: chroma=none makes hue powerless).
            for i in 0..3 {
                if result.channels[i].is_some()
                    && (result.is_channel_powerless(i) || result.is_hue_with_missing_chroma(i))
                {
                    result.channels[i] = None;
                }
            }

            if target == ColorSpace::Hsl || target == ColorSpace::Hwb {
                result.format = ColorFormat::Hsl;
            }

            result
        } else {
            // Non-legacy: to_space() already handles None propagation and powerless→None
            self.to_space(target)
        }
    }

    /// Whether a channel is missing (None/`none`).
    pub fn has_missing_channel(&self, index: usize) -> bool {
        self.channels.get(index).is_some_and(|c| c.is_none())
    }

    /// Whether alpha is missing.
    pub fn has_missing_alpha(&self) -> bool {
        self.alpha.is_none()
    }

    /// Return a copy with all missing channels replaced by 0.
    pub fn with_none_as_zero(&self) -> Self {
        Color {
            space: self.space,
            channels: [
                Some(self.channels[0].unwrap_or(0.0)),
                Some(self.channels[1].unwrap_or(0.0)),
                Some(self.channels[2].unwrap_or(0.0)),
            ],
            alpha: Some(self.alpha.unwrap_or(0.0)),
            format: self.format.clone(),
        }
    }

    /// Get a channel value, treating None as 0.
    pub fn channel_value(&self, index: usize) -> Number {
        Number(self.channels.get(index).and_then(|c| *c).unwrap_or(0.0))
    }

    /// Check if all channels are within the gamut bounds for this space.
    /// Perceptual spaces (lab, lch, oklab, oklch) are always considered in-gamut
    /// per the CSS Color 4 spec — they can represent colors beyond the visible gamut.
    pub fn is_in_gamut(&self) -> bool {
        if self.space.is_unbounded() {
            return true;
        }
        let channel_defs = self.space.channels();
        for (i, def) in channel_defs.iter().enumerate() {
            if let Some(val) = self.channels[i] {
                if !def.is_polar && (val < def.min || val > def.max) {
                    return false;
                }
            }
        }
        true
    }

    /// Check if a specific channel is "powerless" in this color.
    /// A channel is powerless when its value has no effect on the color's appearance.
    /// Examples: hue when saturation=0 in HSL, hue when chroma=0 in LCH/OKLch.
    pub fn is_channel_powerless(&self, index: usize) -> bool {
        match self.space {
            // HSL: hue (index 0) is powerless when saturation (index 1) is 0
            ColorSpace::Hsl => {
                index == 0 && matches!(self.channels[1], Some(v) if fuzzy_is_zero(v))
            }
            // HWB: hue (index 0) is powerless when whiteness + blackness >= 100
            ColorSpace::Hwb => {
                index == 0
                    && match (self.channels[1], self.channels[2]) {
                        (Some(w), Some(b)) => w + b >= 100.0,
                        _ => false,
                    }
            }
            // LCH: hue (index 2) powerless when chroma (index 1) is 0
            ColorSpace::Lch => {
                index == 2 && matches!(self.channels[1], Some(v) if fuzzy_is_zero(v))
            }
            // OKLch: hue (index 2) powerless when chroma (index 1) is 0
            ColorSpace::Oklch => {
                index == 2 && matches!(self.channels[1], Some(v) if fuzzy_is_zero(v))
            }
            _ => false,
        }
    }

    /// Check if a channel is a hue whose determining chroma/saturation is missing (None).
    /// This is distinct from powerless: powerless means chroma=0, this means chroma=None.
    fn is_hue_with_missing_chroma(&self, index: usize) -> bool {
        let channel_defs = self.space.channels();
        if !channel_defs[index].is_polar {
            return false;
        }
        match self.space {
            ColorSpace::Hsl => index == 0 && self.channels[1].is_none(),
            ColorSpace::Hwb => {
                index == 0 && (self.channels[1].is_none() || self.channels[2].is_none())
            }
            ColorSpace::Lch | ColorSpace::Oklch => index == 2 && self.channels[1].is_none(),
            _ => false,
        }
    }

    /// Return a copy with powerless channels set to none (missing).
    /// Used for error message display.
    pub fn with_powerless_as_missing(&self) -> Self {
        let mut result = self.clone();
        for i in 0..3 {
            if self.is_channel_powerless(i) {
                result.channels[i] = None;
            }
        }
        result
    }
}

// ---- Gamut mapping ----
impl Color {
    /// Clamp all channels to the gamut bounds of this color's space.
    pub fn to_gamut_clip(&self) -> Self {
        // Unbounded spaces (perceptual, XYZ) have no gamut limits
        if self.space.is_unbounded() {
            return self.clone();
        }
        let channel_defs = self.space.channels();
        let mut channels = self.channels;
        for i in 0..3 {
            if let Some(val) = channels[i] {
                if !channel_defs[i].is_polar {
                    channels[i] = Some(val.clamp(channel_defs[i].min, channel_defs[i].max));
                }
            }
        }
        Color {
            space: self.space,
            channels,
            alpha: self.alpha,
            format: self.format.clone(),
        }
    }

    /// CSS Color 4 local-MINDE gamut mapping algorithm.
    ///
    /// Ported from dart-sass `local_minde.dart`. Bisects on OKLch chroma using
    /// deltaEOK to find the closest perceptually-accurate in-gamut color.
    pub fn to_gamut_local_minde(&self) -> Self {
        if self.is_in_gamut() {
            return self.clone();
        }

        let origin = self.to_space_for_channel_access(ColorSpace::Oklch);
        let l = origin.channels[0].unwrap_or(0.0);
        let h = origin.channels[2];
        let alpha = origin.alpha;

        const JND: f64 = 0.02;
        const EPSILON: f64 = 0.0001;

        if l >= 1.0 {
            let white = Color::for_space(
                self.space,
                self.space.white_channels(),
                self.alpha,
                ColorFormat::Infer,
            );
            return white.to_gamut_clip();
        }
        if l <= 0.0 {
            let black = Color::for_space(
                self.space,
                self.space.black_channels(),
                self.alpha,
                ColorFormat::Infer,
            );
            return black.to_gamut_clip();
        }

        // Early check: if clipping is close enough perceptually, just clip
        let mut clipped = self.to_gamut_clip();
        if delta_e_ok(&clipped, self) < JND {
            return clipped;
        }

        let mut min = 0.0_f64;
        let mut max = origin.channels[1].unwrap_or(0.0);
        let mut min_in_gamut = true;

        while max - min > EPSILON {
            let chroma = (min + max) / 2.0;
            let current = Color::for_space(
                ColorSpace::Oklch,
                [Some(l), Some(chroma), h],
                alpha,
                ColorFormat::Infer,
            )
            .to_space_for_channel_access(self.space);

            if min_in_gamut && current.is_in_gamut() {
                min = chroma;
                continue;
            }

            clipped = current.to_gamut_clip();
            let e = delta_e_ok(&clipped, &current);

            if e < JND {
                if JND - e < EPSILON {
                    return clipped;
                }
                min_in_gamut = false;
                min = chroma;
            } else {
                max = chroma;
            }
        }
        clipped
    }
}

/// Calculate deltaEOK (Euclidean distance in OKLab space).
fn delta_e_ok(a: &Color, b: &Color) -> f64 {
    let a_oklab = a.to_space_for_channel_access(ColorSpace::Oklab);
    let b_oklab = b.to_space_for_channel_access(ColorSpace::Oklab);

    let dl = a_oklab.channels[0].unwrap_or(0.0) - b_oklab.channels[0].unwrap_or(0.0);
    let da = a_oklab.channels[1].unwrap_or(0.0) - b_oklab.channels[1].unwrap_or(0.0);
    let db = a_oklab.channels[2].unwrap_or(0.0) - b_oklab.channels[2].unwrap_or(0.0);

    (dl * dl + da * da + db * db).sqrt()
}

/// Channel analogy groups per CSS Color Level 4.
///
/// Two channels are "analogous" if they represent the same perceptual attribute.
/// When converting between spaces, a `none` (missing) value propagates from a
/// source channel to the analogous target channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ChannelAnalogy {
    RedX,   // RGB red ↔ XYZ x (index 0 in both families)
    GreenY, // RGB green ↔ XYZ y (index 1 in both families)
    BlueZ,  // RGB blue ↔ XYZ z (index 2 in both families)
    Hue,
    Lightness,
    Colorfulness, // chroma and saturation
    OpponentA,    // Lab a ↔ OKLab a
    OpponentB,    // Lab b ↔ OKLab b
}

/// Get the analogy group for channel `index` in `space`, if any.
///
/// Returns `None` for channels that have no analogous counterpart in other
/// spaces (e.g. HWB whiteness/blackness).
fn channel_analogy(space: ColorSpace, index: usize) -> Option<ChannelAnalogy> {
    use ChannelAnalogy::*;
    match space {
        // RGB-family: red=0, green=1, blue=2
        ColorSpace::Rgb
        | ColorSpace::SRgb
        | ColorSpace::SRgbLinear
        | ColorSpace::DisplayP3
        | ColorSpace::DisplayP3Linear
        | ColorSpace::A98Rgb
        | ColorSpace::ProphotoRgb
        | ColorSpace::Rec2020 => match index {
            0 => Some(RedX),
            1 => Some(GreenY),
            2 => Some(BlueZ),
            _ => None,
        },
        // HSL: hue=0, saturation=1, lightness=2
        ColorSpace::Hsl => match index {
            0 => Some(Hue),
            1 => Some(Colorfulness),
            2 => Some(Lightness),
            _ => None,
        },
        // HWB: hue=0, whiteness=1, blackness=2
        // whiteness and blackness have no analogous channels
        ColorSpace::Hwb => match index {
            0 => Some(Hue),
            _ => None,
        },
        // Lab: lightness=0, a=1, b=2
        ColorSpace::Lab => match index {
            0 => Some(Lightness),
            1 => Some(OpponentA),
            2 => Some(OpponentB),
            _ => None,
        },
        // LCH: lightness=0, chroma=1, hue=2
        ColorSpace::Lch => match index {
            0 => Some(Lightness),
            1 => Some(Colorfulness),
            2 => Some(Hue),
            _ => None,
        },
        // OKLab: lightness=0, a=1, b=2
        ColorSpace::Oklab => match index {
            0 => Some(Lightness),
            1 => Some(OpponentA),
            2 => Some(OpponentB),
            _ => None,
        },
        // OKLch: lightness=0, chroma=1, hue=2
        ColorSpace::Oklch => match index {
            0 => Some(Lightness),
            1 => Some(Colorfulness),
            2 => Some(Hue),
            _ => None,
        },
        // XYZ: x=0, y=1, z=2 — analogous to RGB red/green/blue
        ColorSpace::XyzD50 | ColorSpace::XyzD65 => match index {
            0 => Some(RedX),
            1 => Some(GreenY),
            2 => Some(BlueZ),
            _ => None,
        },
    }
}

/// Check whether any missing (None) channel in the source has an analogous
/// channel at `target_idx` in the target space.
///
/// Per dart-sass behavior, `none` is never propagated to legacy spaces
/// (RGB, HSL, HWB). This matches the Sass spec's treatment of legacy colors.
fn should_propagate_none(
    from: ColorSpace,
    from_channels: &[Option<f64>; 3],
    to: ColorSpace,
    to_idx: usize,
) -> bool {
    // Never propagate none to legacy color spaces
    if to.is_legacy() {
        return false;
    }

    should_propagate_none_for_legacy(from, from_channels, to, to_idx)
}

/// Like should_propagate_none but also works for legacy targets.
/// Used by to_space_powerless_missing() which needs legacyMissing: true behavior.
fn should_propagate_none_for_legacy(
    from: ColorSpace,
    from_channels: &[Option<f64>; 3],
    to: ColorSpace,
    to_idx: usize,
) -> bool {
    let target_type = match channel_analogy(to, to_idx) {
        Some(t) => t,
        None => return false,
    };

    for (i, ch) in from_channels.iter().enumerate() {
        if ch.is_none() {
            if let Some(source_type) = channel_analogy(from, i) {
                if source_type == target_type {
                    return true;
                }
            }
        }
    }
    false
}

/// For legacy target spaces: when a source channel is `none` and has an
/// analogous channel in the target, replace the target channel with 0.
/// This is dart-sass's behavior — legacy spaces don't support `none` but
/// still respect the semantic of "missing" by using 0.
fn should_replace_with_zero(
    from: ColorSpace,
    from_channels: &[Option<f64>; 3],
    to: ColorSpace,
    to_idx: usize,
) -> bool {
    let target_type = match channel_analogy(to, to_idx) {
        Some(t) => t,
        None => return false,
    };

    for (i, ch) in from_channels.iter().enumerate() {
        if ch.is_none() {
            if let Some(source_type) = channel_analogy(from, i) {
                if source_type == target_type {
                    return true;
                }
            }
        }
    }
    false
}

fn fuzzy_is_zero(v: f64) -> bool {
    v.abs() < 1e-10
}

/// Adjust two hue values for the given interpolation method.
/// Returns (h1, h2) adjusted so that linear interpolation produces the correct arc.
fn adjust_hue(h1: f64, h2: f64, method: HueInterpolationMethod) -> (f64, f64) {
    let diff = h2 - h1;
    match method {
        HueInterpolationMethod::Shorter => {
            if diff > 180.0 {
                (h1 + 360.0, h2)
            } else if diff < -180.0 {
                (h1, h2 + 360.0)
            } else {
                (h1, h2)
            }
        }
        HueInterpolationMethod::Longer => {
            if diff > 0.0 && diff < 180.0 {
                (h1, h2 + 360.0)
            } else if diff > -180.0 && diff <= 0.0 {
                (h1 + 360.0, h2)
            } else {
                (h1, h2)
            }
        }
        HueInterpolationMethod::Increasing => {
            if diff < 0.0 {
                (h1, h2 + 360.0)
            } else {
                (h1, h2)
            }
        }
        HueInterpolationMethod::Decreasing => {
            if diff > 0.0 {
                (h1 + 360.0, h2)
            } else {
                (h1, h2)
            }
        }
    }
}
