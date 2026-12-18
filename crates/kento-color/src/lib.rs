//! DTCG 2025.10 Color module types, validation, color-space conversions, and CSS serialization.

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// All 14 color spaces defined by the DTCG 2025.10 Color module.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ColorSpace {
    #[serde(rename = "srgb")]
    Srgb,
    #[serde(rename = "srgb-linear")]
    SrgbLinear,
    #[serde(rename = "hsl")]
    Hsl,
    #[serde(rename = "hwb")]
    Hwb,
    #[serde(rename = "lab")]
    Lab,
    #[serde(rename = "lch")]
    Lch,
    #[serde(rename = "oklab")]
    Oklab,
    #[serde(rename = "oklch")]
    Oklch,
    #[serde(rename = "display-p3")]
    DisplayP3,
    #[serde(rename = "a98-rgb")]
    A98Rgb,
    #[serde(rename = "prophoto-rgb")]
    ProphotoRgb,
    #[serde(rename = "rec2020")]
    Rec2020,
    #[serde(rename = "xyz-d50")]
    XyzD50,
    #[serde(rename = "xyz-d65")]
    XyzD65,
}

impl ColorSpace {
    /// Returns the canonical DTCG 2025.10 identifier string.
    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Srgb => "srgb",
            Self::SrgbLinear => "srgb-linear",
            Self::Hsl => "hsl",
            Self::Hwb => "hwb",
            Self::Lab => "lab",
            Self::Lch => "lch",
            Self::Oklab => "oklab",
            Self::Oklch => "oklch",
            Self::DisplayP3 => "display-p3",
            Self::A98Rgb => "a98-rgb",
            Self::ProphotoRgb => "prophoto-rgb",
            Self::Rec2020 => "rec2020",
            Self::XyzD50 => "xyz-d50",
            Self::XyzD65 => "xyz-d65",
        }
    }
}

/// A channel component in a DTCG color value (`number` or `"none"`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ColorComponent {
    Number(f64),
    None(NoneKeyword),
}

impl ColorComponent {
    /// Returns the numeric channel value, treating `"none"` as `0.0` per CSS Color 4.
    #[must_use]
    pub const fn as_f64_or_zero(self) -> f64 {
        match self {
            Self::Number(v) => v,
            Self::None(_) => 0.0,
        }
    }

    #[must_use]
    pub const fn is_none(self) -> bool {
        matches!(self, Self::None(_))
    }
}

/// The literal `"none"` keyword for missing/powerless color channels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NoneKeyword {
    #[serde(rename = "none")]
    None,
}

/// Structured DTCG 2025.10 color value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ColorValue {
    pub color_space: ColorSpace,
    pub components: [ColorComponent; 3],
    #[serde(default = "default_alpha")]
    pub alpha: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hex: Option<String>,
}

const fn default_alpha() -> f64 {
    1.0
}

#[derive(Debug, Error, PartialEq)]
pub enum ColorError {
    #[error("alpha channel must be a finite number between 0.0 and 1.0, got {0}")]
    AlphaOutOfRange(f64),
    #[error("color component at index {index} must be finite, got {value}")]
    NonFiniteComponent { index: usize, value: f64 },
    #[error("hex fallback must be a 6-digit '#rrggbb' string, got '{0}'")]
    InvalidHex(String),
    #[error("color space '{0}' conversion is not yet implemented")]
    UnsupportedConversion(&'static str),
}

impl ColorValue {
    /// Validates DTCG 2025.10 Color constraints.
    pub fn validate(&self) -> Result<(), ColorError> {
        if !self.alpha.is_finite() || !(0.0..=1.0).contains(&self.alpha) {
            return Err(ColorError::AlphaOutOfRange(self.alpha));
        }

        for (index, comp) in self.components.iter().enumerate() {
            if let ColorComponent::Number(value) = *comp
                && !value.is_finite()
            {
                return Err(ColorError::NonFiniteComponent { index, value });
            }
        }

        if let Some(hex) = &self.hex {
            let valid = hex.starts_with('#')
                && hex.len() == 7
                && hex[1..].bytes().all(|b| b.is_ascii_hexdigit());
            if !valid {
                return Err(ColorError::InvalidHex(hex.clone()));
            }
        }

        Ok(())
    }

    /// Converts to gamma-encoded sRGB. Out-of-gamut channels may fall outside `[0, 1]`.
    pub fn to_srgb(&self) -> Result<[f64; 3], ColorError> {
        self.validate()?;
        let components = self.components.map(ColorComponent::as_f64_or_zero);
        let [c0, c1, c2] = components;

        let xyz_d65 = match self.color_space {
            ColorSpace::Srgb => return Ok(components),
            ColorSpace::SrgbLinear => return Ok(components.map(linear_to_srgb)),
            ColorSpace::Hsl => return Ok(hsl_to_srgb(c0, c1, c2)),
            ColorSpace::Hwb => return Ok(hwb_to_srgb(c0, c1, c2)),
            ColorSpace::Oklab => return Ok(oklab_to_srgb(c0, c1, c2)),
            ColorSpace::Oklch => {
                let [a, b] = polar_to_cartesian(c1, c2);
                return Ok(oklab_to_srgb(c0, a, b));
            }
            ColorSpace::DisplayP3 => transform(DISPLAY_P3_TO_XYZ, components.map(srgb_to_linear)),
            ColorSpace::A98Rgb => transform(
                A98_RGB_TO_XYZ,
                components.map(|c| signed_pow(c, 563.0 / 256.0)),
            ),
            ColorSpace::Rec2020 => transform(REC2020_TO_XYZ, components.map(rec2020_to_linear)),
            ColorSpace::ProphotoRgb => {
                let xyz_d50 =
                    transform(PROPHOTO_RGB_TO_XYZ_D50, components.map(prophoto_to_linear));
                transform(D50_TO_D65, xyz_d50)
            }
            ColorSpace::Lab => transform(D50_TO_D65, lab_to_xyz_d50(c0, c1, c2)),
            ColorSpace::Lch => {
                let [a, b] = polar_to_cartesian(c1, c2);
                transform(D50_TO_D65, lab_to_xyz_d50(c0, a, b))
            }
            ColorSpace::XyzD50 => transform(D50_TO_D65, components),
            ColorSpace::XyzD65 => components,
        };

        Ok(transform(XYZ_D65_TO_SRGB, xyz_d65).map(linear_to_srgb))
    }

    /// Returns whether all three converted sRGB channels are within `[0, 1]`.
    pub fn is_in_srgb_gamut(&self) -> Result<bool, ColorError> {
        Ok(srgb_in_gamut(self.to_srgb()?))
    }

    /// Maps to the sRGB gamut using CSS Color 4's OKLCH binary search with local MINDE.
    pub fn to_srgb_gamut_mapped(&self) -> Result<[f64; 3], ColorError> {
        let srgb = self.to_srgb()?;
        if srgb_in_gamut(srgb) {
            return Ok(srgb);
        }
        let oklch = self.native_oklch().unwrap_or_else(|| srgb_to_oklch(srgb));
        Ok(gamut_map_srgb(srgb, oklch))
    }

    /// Converts the color into OKLCH `[L, C, H]` (with `L ∈ [0, 1]`, `C ≥ 0`, `H ∈ [0, 360)`).
    pub fn to_oklch(&self) -> Result<[f64; 3], ColorError> {
        if let Some(oklch) = self.native_oklch() {
            self.validate()?;
            return Ok(oklch);
        }
        Ok(srgb_to_oklch(self.to_srgb()?))
    }

    /// Converts the color into perceptual `OKLab` `[L, a, b]`.
    pub fn to_oklab(&self) -> Result<[f64; 3], ColorError> {
        self.validate()?;
        let [c0, c1, c2] = self.components.map(ColorComponent::as_f64_or_zero);
        match self.color_space {
            ColorSpace::Oklab => Ok([c0, c1, c2]),
            ColorSpace::Oklch => {
                let [a, b] = polar_to_cartesian(c1, c2);
                Ok([c0, a, b])
            }
            _ => Ok(srgb_to_oklab(self.to_srgb()?)),
        }
    }

    /// Computes perceptual `OKLab` Euclidean distance (`ΔE_OK`) between two colors.
    pub fn delta_e_ok(&self, other: &Self) -> Result<f64, ColorError> {
        let [l1, a1, b1] = self.to_oklab()?;
        let [l2, a2, b2] = other.to_oklab()?;
        Ok(((l1 - l2).powi(2) + (a1 - a2).powi(2) + (b1 - b2).powi(2)).sqrt())
    }

    /// Computes perceptual `OKLab` distance including an alpha difference penalty so
    /// translucent colors match translucent tokens rather than opaque ones.
    pub fn perceptual_distance(&self, other: &Self) -> Result<f64, ColorError> {
        let de = self.delta_e_ok(other)?;
        let da = (self.alpha - other.alpha).abs() * 0.5;
        Ok(de + da)
    }

    /// Parses a CSS color literal (`#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`, `rgb()`, `rgba()`,
    /// `hsl()`, `hsla()`, `hwb()`, `oklch()`, `oklab()`, `lab()`, `lch()`, `color(...)`)
    /// into a structured DTCG 2025.10 [`ColorValue`].
    #[must_use]
    pub fn parse_css(input: &str) -> Option<Self> {
        parse_css_color(input)
    }

    fn native_oklch(&self) -> Option<[f64; 3]> {
        let [l, c1, c2] = self.components.map(ColorComponent::as_f64_or_zero);
        match self.color_space {
            ColorSpace::Oklch => Some([l, c1, c2.rem_euclid(360.0)]),
            ColorSpace::Oklab => Some(oklab_to_oklch(l, c1, c2)),
            _ => None,
        }
    }

    /// Formats a gamut-mapped 6-digit `#rrggbb` hex string (using explicit `hex` fallback when present).
    pub fn to_hex(&self) -> Result<String, ColorError> {
        if let Some(hex) = &self.hex {
            self.validate()?;
            return Ok(hex.clone());
        }
        let [r, g, b] = self.to_srgb_gamut_mapped()?;
        Ok(format!(
            "#{:02x}{:02x}{:02x}",
            float_to_u8(r),
            float_to_u8(g),
            float_to_u8(b)
        ))
    }

    /// Returns `true` when the color's alpha channel is effectively opaque (`1.0`).
    #[must_use]
    pub fn is_opaque(&self) -> bool {
        (self.alpha - 1.0).abs() < f64::EPSILON
    }

    /// Alpha-composites `self` (source) over `backdrop` (destination) using standard
    /// Porter-Duff `source-over` blending in gamut-mapped sRGB, matching how browsers,
    /// iOS, and Android paint translucent `#RRGGBBAA` / `alpha < 1` fills over surfaces.
    pub fn composite_over(&self, backdrop: &Self) -> Result<Self, ColorError> {
        let fg = self.to_srgb_gamut_mapped()?;
        let bg = backdrop.to_srgb_gamut_mapped()?;
        let sa = self.alpha.clamp(0.0, 1.0);
        let da = backdrop.alpha.clamp(0.0, 1.0);
        let out_a = (sa + da * (1.0 - sa)).clamp(0.0, 1.0);

        if out_a <= f64::EPSILON {
            return Ok(Self {
                color_space: ColorSpace::Srgb,
                components: [
                    ColorComponent::Number(0.0),
                    ColorComponent::Number(0.0),
                    ColorComponent::Number(0.0),
                ],
                alpha: 0.0,
                hex: None,
            });
        }

        let r = ((fg[0] * sa + bg[0] * da * (1.0 - sa)) / out_a).clamp(0.0, 1.0);
        let g = ((fg[1] * sa + bg[1] * da * (1.0 - sa)) / out_a).clamp(0.0, 1.0);
        let b = ((fg[2] * sa + bg[2] * da * (1.0 - sa)) / out_a).clamp(0.0, 1.0);
        let hex = if (out_a - 1.0).abs() < f64::EPSILON {
            Some(format!(
                "#{:02x}{:02x}{:02x}",
                float_to_u8(r),
                float_to_u8(g),
                float_to_u8(b)
            ))
        } else {
            None
        };

        Ok(Self {
            color_space: ColorSpace::Srgb,
            components: [
                ColorComponent::Number(r),
                ColorComponent::Number(g),
                ColorComponent::Number(b),
            ],
            alpha: out_a,
            hex,
        })
    }

    /// Computes WCAG relative luminance (`0.0` for black .. `1.0` for white).
    pub fn relative_luminance(&self) -> Result<f64, ColorError> {
        let [r, g, b] = self.to_srgb_gamut_mapped()?;
        let lr = srgb_to_linear(r);
        let lg = srgb_to_linear(g);
        let lb = srgb_to_linear(b);
        Ok(0.2126 * lr + 0.7152 * lg + 0.0722 * lb)
    }

    /// Computes the WCAG contrast ratio (`1.0` .. `21.0`) between two opaque colors.
    pub fn contrast_ratio(&self, other: &Self) -> Result<f64, ColorError> {
        let l1 = self.relative_luminance()?;
        let l2 = other.relative_luminance()?;
        let (lighter, darker) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
        Ok(((lighter + 0.05) / (darker + 0.05)).min(21.0))
    }

    /// Computes the WCAG contrast ratio of `self` (foreground) painted over `background`.
    ///
    /// When `self` is translucent (`alpha < 1.0`), it is first alpha-composited onto
    /// `background` via [`Self::composite_over`] before evaluating luminance contrast.
    pub fn contrast_ratio_over(&self, background: &Self) -> Result<f64, ColorError> {
        if self.is_opaque() {
            return self.contrast_ratio(background);
        }
        let composited = self.composite_over(background)?;
        composited.contrast_ratio(background)
    }

    /// Formats the color into a CSS Color 4 representation.
    #[must_use]
    pub fn to_css(&self) -> String {
        if let Some(hex) = &self.hex
            && (self.alpha - 1.0).abs() < f64::EPSILON
            && self.color_space == ColorSpace::Srgb
        {
            return hex.clone();
        }

        let fmt_comp = |c: ColorComponent| match c {
            ColorComponent::Number(n) => format!("{n}"),
            ColorComponent::None(_) => "none".to_owned(),
        };

        let c0 = fmt_comp(self.components[0]);
        let c1 = fmt_comp(self.components[1]);
        let c2 = fmt_comp(self.components[2]);

        let alpha_suffix = if (self.alpha - 1.0).abs() < f64::EPSILON {
            String::new()
        } else {
            format!(" / {}", self.alpha)
        };

        match self.color_space {
            ColorSpace::Oklch => format!("oklch({c0} {c1} {c2}{alpha_suffix})"),
            ColorSpace::Oklab => format!("oklab({c0} {c1} {c2}{alpha_suffix})"),
            ColorSpace::Lab => format!("lab({c0} {c1} {c2}{alpha_suffix})"),
            ColorSpace::Lch => format!("lch({c0} {c1} {c2}{alpha_suffix})"),
            ColorSpace::Hsl => format!("hsl({c0} {c1}% {c2}%{alpha_suffix})"),
            ColorSpace::Hwb => format!("hwb({c0} {c1}% {c2}%{alpha_suffix})"),
            space => format!("color({} {c0} {c1} {c2}{alpha_suffix})", space.as_str()),
        }
    }
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn float_to_u8(v: f64) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn srgb_to_linear(c: f64) -> f64 {
    let sign = c.signum();
    let abs = c.abs();
    if abs <= 0.04045 {
        c / 12.92
    } else {
        sign * ((abs + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(c: f64) -> f64 {
    let sign = c.signum();
    let abs = c.abs();
    if abs <= 0.003_130_8 {
        12.92 * c
    } else {
        sign * (1.055 * abs.powf(1.0 / 2.4) - 0.055)
    }
}

// CSS Color 4 conversion matrices, in row-major order.
const DISPLAY_P3_TO_XYZ: [[f64; 3]; 3] = [
    [
        608_311.0 / 1_250_200.0,
        189_793.0 / 714_400.0,
        198_249.0 / 1_000_160.0,
    ],
    [
        35_783.0 / 156_275.0,
        247_089.0 / 357_200.0,
        198_249.0 / 2_500_400.0,
    ],
    [0.0, 32_229.0 / 714_400.0, 5_220_557.0 / 5_000_800.0],
];

const A98_RGB_TO_XYZ: [[f64; 3]; 3] = [
    [
        573_536.0 / 994_567.0,
        263_643.0 / 1_420_810.0,
        187_206.0 / 994_567.0,
    ],
    [
        591_459.0 / 1_989_134.0,
        6_239_551.0 / 9_945_670.0,
        374_412.0 / 4_972_835.0,
    ],
    [
        53_769.0 / 1_989_134.0,
        351_524.0 / 4_972_835.0,
        4_929_758.0 / 4_972_835.0,
    ],
];

const REC2020_TO_XYZ: [[f64; 3]; 3] = [
    [
        63_426_534.0 / 99_577_255.0,
        20_160_776.0 / 139_408_157.0,
        47_086_771.0 / 278_816_314.0,
    ],
    [
        26_158_966.0 / 99_577_255.0,
        472_592_308.0 / 697_040_785.0,
        8_267_143.0 / 139_408_157.0,
    ],
    [
        0.0,
        19_567_812.0 / 697_040_785.0,
        295_819_943.0 / 278_816_314.0,
    ],
];

const PROPHOTO_RGB_TO_XYZ_D50: [[f64; 3]; 3] = [
    [
        0.797_766_644_900_642_3,
        0.135_181_297_400_533_08,
        0.031_347_734_128_392_2,
    ],
    [
        0.288_074_828_819_401_3,
        0.711_835_234_241_873,
        0.000_089_936_938_725_64,
    ],
    [0.0, 0.0, 0.825_104_602_510_460_2],
];

const D50_WHITE: [f64; 3] = [0.3457 / 0.3585, 1.0, (1.0 - 0.3457 - 0.3585) / 0.3585];

/// Bradford chromatic adaptation from D50 to the sRGB (D65) white point.
const D50_TO_D65: [[f64; 3]; 3] = [
    [
        0.955_473_421_488_075,
        -0.023_098_454_948_764_71,
        0.063_259_243_200_570_72,
    ],
    [
        -0.028_369_709_333_863_7,
        1.009_995_398_081_304_1,
        0.021_041_441_191_917_323,
    ],
    [
        0.012_314_014_864_481_998,
        -0.020_507_649_298_898_964,
        1.330_365_926_242_124,
    ],
];

const XYZ_D65_TO_SRGB: [[f64; 3]; 3] = [
    [12_831.0 / 3_959.0, -329.0 / 214.0, -1_974.0 / 3_959.0],
    [
        -851_781.0 / 878_810.0,
        1_648_619.0 / 878_810.0,
        36_519.0 / 878_810.0,
    ],
    [705.0 / 12_673.0, -2_585.0 / 12_673.0, 705.0 / 667.0],
];

fn transform(matrix: [[f64; 3]; 3], [x, y, z]: [f64; 3]) -> [f64; 3] {
    matrix.map(|[a, b, c]| a * x + b * y + c * z)
}

fn signed_pow(value: f64, exponent: f64) -> f64 {
    value.abs().powf(exponent).copysign(value)
}

fn prophoto_to_linear(value: f64) -> f64 {
    if value.abs() <= 16.0 / 512.0 {
        value / 16.0
    } else {
        signed_pow(value, 1.8)
    }
}

fn rec2020_to_linear(value: f64) -> f64 {
    // Invert the BT.2020-2 transfer curve used by CSS Color 4 in 2025.
    const ALPHA: f64 = 1.099_296_826_809_44;
    const BETA: f64 = 0.018_053_968_510_807;
    if value.abs() < 4.5 * BETA {
        value / 4.5
    } else {
        ((value.abs() + (ALPHA - 1.0)) / ALPHA)
            .powf(1.0 / 0.45)
            .copysign(value)
    }
}

fn lab_to_xyz_d50(lightness: f64, a: f64, b: f64) -> [f64; 3] {
    let fy = (lightness + 16.0) / 116.0;
    let f = [fy + a / 500.0, fy, fy - b / 200.0];
    std::array::from_fn(|i| {
        let coordinate = if f[i] > 6.0 / 29.0 {
            f[i].powi(3)
        } else {
            (116.0 * f[i] - 16.0) / (24_389.0 / 27.0)
        };
        D50_WHITE[i] * coordinate
    })
}

fn polar_to_cartesian(chroma: f64, hue: f64) -> [f64; 2] {
    let (sin, cos) = hue.rem_euclid(360.0).to_radians().sin_cos();
    [chroma * cos, chroma * sin]
}

fn srgb_in_gamut(srgb: [f64; 3]) -> bool {
    srgb.into_iter()
        .all(|channel| (0.0..=1.0).contains(&channel))
}

fn clip_srgb(srgb: [f64; 3]) -> [f64; 3] {
    srgb.map(|channel| {
        // Extended-range conversions can overflow for extreme finite inputs.
        if channel.is_nan() {
            0.0
        } else {
            channel.clamp(0.0, 1.0)
        }
    })
}

fn gamut_map_srgb(srgb: [f64; 3], [lightness, chroma, hue]: [f64; 3]) -> [f64; 3] {
    const JND: f64 = 0.02;
    const EPSILON: f64 = 0.0001;
    const ROUNDING_EPSILON: f64 = 1e-9;

    let clipped = clip_srgb(srgb);
    if srgb
        .into_iter()
        .all(|channel| (-ROUNDING_EPSILON..=1.0 + ROUNDING_EPSILON).contains(&channel))
    {
        return clipped;
    }
    if lightness >= 1.0 {
        return [1.0; 3];
    }
    if lightness <= 0.0 {
        return [0.0; 3];
    }

    if !lightness.is_finite() || !hue.is_finite() {
        return clipped;
    }

    let [a, b] = polar_to_cartesian(chroma, hue);
    if delta_e_ok([lightness, a, b], clipped) < JND {
        return clipped;
    }

    let mut min = 0.0;
    // The sRGB gamut and its just-noticeable neighborhood have chroma below 1.
    let mut max = chroma.abs().min(1.0);
    let mut best = clip_srgb(oklab_to_srgb(lightness, 0.0, 0.0));
    let mut min_in_gamut = true;
    while max - min > EPSILON {
        let mid = f64::midpoint(min, max);
        let [a, b] = polar_to_cartesian(mid.copysign(chroma), hue);
        let candidate = oklab_to_srgb(lightness, a, b);
        if min_in_gamut && srgb_in_gamut(candidate) {
            min = mid;
            best = candidate;
            continue;
        }
        let clipped = clip_srgb(candidate);
        let delta = delta_e_ok([lightness, a, b], clipped);
        if delta < JND {
            if JND - delta < EPSILON {
                return clipped;
            }
            min_in_gamut = false;
            min = mid;
            best = clipped;
        } else {
            max = mid;
        }
    }
    best
}

fn delta_e_ok([l, a, b]: [f64; 3], srgb: [f64; 3]) -> f64 {
    let [other_l, other_a, other_b] = srgb_to_oklab(srgb);
    ((l - other_l).powi(2) + (a - other_a).powi(2) + (b - other_b).powi(2)).sqrt()
}

fn srgb_to_oklab(srgb: [f64; 3]) -> [f64; 3] {
    let [lr, lg, lb] = srgb.map(srgb_to_linear);

    let l_cone = (0.412_221_470_8 * lr + 0.536_332_536_3 * lg + 0.051_445_992_9 * lb).cbrt();
    let m_cone = (0.211_903_498_2 * lr + 0.680_699_545_1 * lg + 0.107_396_956_6 * lb).cbrt();
    let s_cone = (0.088_302_461_9 * lr + 0.281_718_837_6 * lg + 0.629_978_700_5 * lb).cbrt();

    [
        0.210_454_255_3 * l_cone + 0.793_617_785 * m_cone - 0.004_072_046_8 * s_cone,
        1.977_998_495_1 * l_cone - 2.428_592_205 * m_cone + 0.450_593_709_9 * s_cone,
        0.025_904_037_1 * l_cone + 0.782_771_766_2 * m_cone - 0.808_675_766 * s_cone,
    ]
}

fn srgb_to_oklch(srgb: [f64; 3]) -> [f64; 3] {
    let [l, a, b] = srgb_to_oklab(srgb);
    oklab_to_oklch(l, a, b)
}

fn oklab_to_srgb(l_in: f64, a_in: f64, b_in: f64) -> [f64; 3] {
    let l_cone = (l_in + 0.396_337_777_4 * a_in + 0.215_803_757_3 * b_in).powi(3);
    let m_cone = (l_in - 0.105_561_345_8 * a_in - 0.063_854_172_8 * b_in).powi(3);
    let s_cone = (l_in - 0.089_484_177_5 * a_in - 1.291_485_548 * b_in).powi(3);

    let lr = 4.076_741_662_1 * l_cone - 3.307_711_591_3 * m_cone + 0.230_969_929_2 * s_cone;
    let lg = -1.268_438_004_6 * l_cone + 2.609_757_401_1 * m_cone - 0.341_319_396_5 * s_cone;
    let lb = -0.004_196_086_3 * l_cone - 0.703_418_614_7 * m_cone + 1.707_614_701 * s_cone;

    [linear_to_srgb(lr), linear_to_srgb(lg), linear_to_srgb(lb)]
}

fn oklab_to_oklch(lightness: f64, a_axis: f64, b_axis: f64) -> [f64; 3] {
    let chroma = a_axis.hypot(b_axis);
    let hue = b_axis.atan2(a_axis).to_degrees().rem_euclid(360.0);
    [lightness, chroma, hue]
}

fn hsl_to_srgb(h_deg: f64, s_pct: f64, l_pct: f64) -> [f64; 3] {
    let hue = h_deg.rem_euclid(360.0);
    let sat = s_pct / 100.0;
    let lit = l_pct / 100.0;

    let channel = |offset: f64| {
        let sector = (offset + hue / 30.0) % 12.0;
        let amp = sat * lit.min(1.0 - lit);
        lit - amp * (sector - 3.0).min(9.0 - sector).clamp(-1.0, 1.0)
    };
    [channel(0.0), channel(8.0), channel(4.0)]
}

fn hwb_to_srgb(h_deg: f64, w_pct: f64, b_pct: f64) -> [f64; 3] {
    let w = w_pct / 100.0;
    let b = b_pct / 100.0;
    if w + b >= 1.0 {
        let gray = w / (w + b);
        return [gray, gray, gray];
    }
    let rgb = hsl_to_srgb(h_deg, 100.0, 50.0);
    let scale = 1.0 - w - b;
    [rgb[0] * scale + w, rgb[1] * scale + w, rgb[2] * scale + w]
}

fn parse_css_color(input: &str) -> Option<ColorValue> {
    let s = input.trim();
    if let Some(hex) = s.strip_prefix('#') {
        return parse_hex_color(hex);
    }

    let open = s.find('(')?;
    if !s.ends_with(')') {
        return None;
    }
    let func = s[..open].trim().to_ascii_lowercase();
    let args = s[open + 1..s.len() - 1].trim();

    match func.as_str() {
        "rgb" | "rgba" => parse_rgb_fn(args),
        "hsl" | "hsla" => parse_hsl_fn(args),
        "hwb" => parse_hwb_fn(args),
        "oklch" => parse_oklch_fn(args),
        "oklab" => parse_oklab_fn(args),
        "lab" => parse_lab_fn(args),
        "lch" => parse_lch_fn(args),
        "color" => parse_color_fn(args),
        _ => None,
    }
}

fn parse_hex_color(hex: &str) -> Option<ColorValue> {
    let bytes = hex.as_bytes();
    // Only ASCII hex digits: the pairs below are sliced by byte, and `from_str_radix`
    // would also accept a sign.
    if !bytes.iter().all(u8::is_ascii_hexdigit) {
        return None;
    }
    let (r, g, b, a) = match bytes.len() {
        3 => {
            let r = parse_hex_nibble(bytes[0])? * 17;
            let g = parse_hex_nibble(bytes[1])? * 17;
            let b = parse_hex_nibble(bytes[2])? * 17;
            (r, g, b, 255u8)
        }
        4 => {
            let r = parse_hex_nibble(bytes[0])? * 17;
            let g = parse_hex_nibble(bytes[1])? * 17;
            let b = parse_hex_nibble(bytes[2])? * 17;
            let a = parse_hex_nibble(bytes[3])? * 17;
            (r, g, b, a)
        }
        6 => (
            u8::from_str_radix(&hex[0..2], 16).ok()?,
            u8::from_str_radix(&hex[2..4], 16).ok()?,
            u8::from_str_radix(&hex[4..6], 16).ok()?,
            255u8,
        ),
        8 => (
            u8::from_str_radix(&hex[0..2], 16).ok()?,
            u8::from_str_radix(&hex[2..4], 16).ok()?,
            u8::from_str_radix(&hex[4..6], 16).ok()?,
            u8::from_str_radix(&hex[6..8], 16).ok()?,
        ),
        _ => return None,
    };

    let alpha = f64::from(a) / 255.0;
    let canonical_hex = if a == 255 {
        Some(format!("#{r:02x}{g:02x}{b:02x}"))
    } else {
        None
    };

    Some(ColorValue {
        color_space: ColorSpace::Srgb,
        components: [
            ColorComponent::Number(f64::from(r) / 255.0),
            ColorComponent::Number(f64::from(g) / 255.0),
            ColorComponent::Number(f64::from(b) / 255.0),
        ],
        alpha,
        hex: canonical_hex,
    })
}

fn parse_hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn split_channels_and_alpha(args: &str) -> Option<(Vec<&str>, Option<&str>)> {
    if let Some((left, right)) = args.split_once('/') {
        let channels: Vec<&str> = left
            .split(|c: char| c.is_ascii_whitespace() || c == ',')
            .filter(|t| !t.is_empty())
            .collect();
        let alpha = right.trim();
        if alpha.is_empty() {
            return None;
        }
        Some((channels, Some(alpha)))
    } else if args.contains(',') {
        let parts: Vec<&str> = args.split(',').map(str::trim).collect();
        if parts.len() == 4 {
            Some((parts[..3].to_vec(), Some(parts[3])))
        } else {
            Some((parts, None))
        }
    } else {
        let parts: Vec<&str> = args.split_ascii_whitespace().collect();
        if parts.len() == 4 {
            Some((parts[..3].to_vec(), Some(parts[3])))
        } else {
            Some((parts, None))
        }
    }
}

fn parse_alpha(raw: Option<&str>) -> Option<f64> {
    let Some(s) = raw else {
        return Some(1.0);
    };
    let s = s.trim();
    let val = if let Some(pct) = s.strip_suffix('%') {
        pct.trim().parse::<f64>().ok()? / 100.0
    } else {
        s.parse::<f64>().ok()?
    };
    if !val.is_finite() {
        return None;
    }
    Some(val.clamp(0.0, 1.0))
}

fn parse_component(raw: &str, pct_scale: f64) -> Option<ColorComponent> {
    let s = raw.trim();
    if s.eq_ignore_ascii_case("none") {
        return Some(ColorComponent::None(NoneKeyword::None));
    }
    let val = if let Some(pct) = s.strip_suffix('%') {
        pct.trim().parse::<f64>().ok()? / 100.0 * pct_scale
    } else {
        s.parse::<f64>().ok()?
    };
    val.is_finite().then_some(ColorComponent::Number(val))
}

fn parse_hue_component(raw: &str) -> Option<ColorComponent> {
    let s = raw.trim();
    if s.eq_ignore_ascii_case("none") {
        return Some(ColorComponent::None(NoneKeyword::None));
    }
    let lower = s.to_ascii_lowercase();
    let deg = if let Some(v) = lower.strip_suffix("deg") {
        v.trim().parse::<f64>().ok()?
    } else if let Some(v) = lower.strip_suffix("rad") {
        v.trim().parse::<f64>().ok()?.to_degrees()
    } else if let Some(v) = lower.strip_suffix("grad") {
        v.trim().parse::<f64>().ok()? * 0.9
    } else if let Some(v) = lower.strip_suffix("turn") {
        v.trim().parse::<f64>().ok()? * 360.0
    } else {
        lower.parse::<f64>().ok()?
    };
    deg.is_finite()
        .then_some(ColorComponent::Number(deg.rem_euclid(360.0)))
}

fn parse_rgb_fn(args: &str) -> Option<ColorValue> {
    let (ch, alpha_raw) = split_channels_and_alpha(args)?;
    if ch.len() != 3 {
        return None;
    }
    let parse_chan = |raw: &str| -> Option<ColorComponent> {
        let s = raw.trim();
        if s.eq_ignore_ascii_case("none") {
            return Some(ColorComponent::None(NoneKeyword::None));
        }
        let val = if let Some(pct) = s.strip_suffix('%') {
            pct.trim().parse::<f64>().ok()? / 100.0
        } else {
            s.parse::<f64>().ok()? / 255.0
        };
        val.is_finite()
            .then_some(ColorComponent::Number(val.clamp(0.0, 1.0)))
    };
    let r = parse_chan(ch[0])?;
    let g = parse_chan(ch[1])?;
    let b = parse_chan(ch[2])?;
    let alpha = parse_alpha(alpha_raw)?;
    let hex = if (alpha - 1.0).abs() < f64::EPSILON {
        Some(format!(
            "#{:02x}{:02x}{:02x}",
            float_to_u8(r.as_f64_or_zero()),
            float_to_u8(g.as_f64_or_zero()),
            float_to_u8(b.as_f64_or_zero())
        ))
    } else {
        None
    };
    Some(ColorValue {
        color_space: ColorSpace::Srgb,
        components: [r, g, b],
        alpha,
        hex,
    })
}

fn parse_hsl_fn(args: &str) -> Option<ColorValue> {
    let (ch, alpha_raw) = split_channels_and_alpha(args)?;
    if ch.len() != 3 {
        return None;
    }
    let h = parse_hue_component(ch[0])?;
    let s = parse_component(ch[1], 100.0)?;
    let l = parse_component(ch[2], 100.0)?;
    let alpha = parse_alpha(alpha_raw)?;
    Some(ColorValue {
        color_space: ColorSpace::Hsl,
        components: [h, s, l],
        alpha,
        hex: None,
    })
}

fn parse_hwb_fn(args: &str) -> Option<ColorValue> {
    let (ch, alpha_raw) = split_channels_and_alpha(args)?;
    if ch.len() != 3 {
        return None;
    }
    let h = parse_hue_component(ch[0])?;
    let w = parse_component(ch[1], 100.0)?;
    let b = parse_component(ch[2], 100.0)?;
    let alpha = parse_alpha(alpha_raw)?;
    Some(ColorValue {
        color_space: ColorSpace::Hwb,
        components: [h, w, b],
        alpha,
        hex: None,
    })
}

fn parse_oklch_fn(args: &str) -> Option<ColorValue> {
    let (ch, alpha_raw) = split_channels_and_alpha(args)?;
    if ch.len() != 3 {
        return None;
    }
    let l = parse_component(ch[0], 1.0)?;
    let c = parse_component(ch[1], 0.4)?;
    let h = parse_hue_component(ch[2])?;
    let alpha = parse_alpha(alpha_raw)?;
    Some(ColorValue {
        color_space: ColorSpace::Oklch,
        components: [l, c, h],
        alpha,
        hex: None,
    })
}

fn parse_oklab_fn(args: &str) -> Option<ColorValue> {
    let (ch, alpha_raw) = split_channels_and_alpha(args)?;
    if ch.len() != 3 {
        return None;
    }
    let l = parse_component(ch[0], 1.0)?;
    let a = parse_component(ch[1], 0.4)?;
    let b = parse_component(ch[2], 0.4)?;
    let alpha = parse_alpha(alpha_raw)?;
    Some(ColorValue {
        color_space: ColorSpace::Oklab,
        components: [l, a, b],
        alpha,
        hex: None,
    })
}

fn parse_lab_fn(args: &str) -> Option<ColorValue> {
    let (ch, alpha_raw) = split_channels_and_alpha(args)?;
    if ch.len() != 3 {
        return None;
    }
    let l = parse_component(ch[0], 100.0)?;
    let a = parse_component(ch[1], 125.0)?;
    let b = parse_component(ch[2], 125.0)?;
    let alpha = parse_alpha(alpha_raw)?;
    Some(ColorValue {
        color_space: ColorSpace::Lab,
        components: [l, a, b],
        alpha,
        hex: None,
    })
}

fn parse_lch_fn(args: &str) -> Option<ColorValue> {
    let (ch, alpha_raw) = split_channels_and_alpha(args)?;
    if ch.len() != 3 {
        return None;
    }
    let l = parse_component(ch[0], 100.0)?;
    let c = parse_component(ch[1], 150.0)?;
    let h = parse_hue_component(ch[2])?;
    let alpha = parse_alpha(alpha_raw)?;
    Some(ColorValue {
        color_space: ColorSpace::Lch,
        components: [l, c, h],
        alpha,
        hex: None,
    })
}

fn parse_color_fn(args: &str) -> Option<ColorValue> {
    let (ch, alpha_raw) = split_channels_and_alpha(args)?;
    if ch.len() != 4 {
        return None;
    }
    let space = match ch[0].to_ascii_lowercase().as_str() {
        "srgb" => ColorSpace::Srgb,
        "srgb-linear" => ColorSpace::SrgbLinear,
        "display-p3" => ColorSpace::DisplayP3,
        "a98-rgb" => ColorSpace::A98Rgb,
        "prophoto-rgb" => ColorSpace::ProphotoRgb,
        "rec2020" => ColorSpace::Rec2020,
        "xyz-d50" => ColorSpace::XyzD50,
        "xyz" | "xyz-d65" => ColorSpace::XyzD65,
        _ => return None,
    };
    let c0 = parse_component(ch[1], 1.0)?;
    let c1 = parse_component(ch[2], 1.0)?;
    let c2 = parse_component(ch[3], 1.0)?;
    let alpha = parse_alpha(alpha_raw)?;
    Some(ColorValue {
        color_space: space,
        components: [c0, c1, c2],
        alpha,
        hex: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_colors_are_ascii_hex_digits_only() {
        // Six and eight bytes after `#`, with a multibyte character inside: these used to be
        // sliced in the middle of the character.
        for text in ["#a色bc", "#a色bcde", "#色色", "#ab色c", "#é1234", "#12é456"] {
            assert!(ColorValue::parse_css(text).is_none(), "{text}");
        }
        // A sign is not a hex digit either.
        for text in ["#+f+f+f", "#+f+f+f+f", "#-1-1-1", "#12 456"] {
            assert!(ColorValue::parse_css(text).is_none(), "{text}");
        }
        for (text, hex) in [
            ("#16a34a", "#16a34a"),
            ("#16A34AFF", "#16a34a"),
            ("#fff", "#ffffff"),
        ] {
            let color = ColorValue::parse_css(text).expect(text);
            assert_eq!(color.hex.as_deref(), Some(hex), "{text}");
        }
        let translucent = ColorValue::parse_css("#00000080").expect("8 digits");
        assert!((translucent.alpha - 128.0 / 255.0).abs() < 1e-9);
    }
}
