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

    /// Converts the color into gamma-encoded sRGB `[r, g, b]` (0.0..=1.0, may be out of gamut).
    pub fn to_srgb(&self) -> Result<[f64; 3], ColorError> {
        self.validate()?;
        let [c0, c1, c2] = [
            self.components[0].as_f64_or_zero(),
            self.components[1].as_f64_or_zero(),
            self.components[2].as_f64_or_zero(),
        ];

        match self.color_space {
            ColorSpace::Srgb => Ok([c0, c1, c2]),
            ColorSpace::SrgbLinear => {
                Ok([linear_to_srgb(c0), linear_to_srgb(c1), linear_to_srgb(c2)])
            }
            ColorSpace::Hsl => Ok(hsl_to_srgb(c0, c1, c2)),
            ColorSpace::Hwb => Ok(hwb_to_srgb(c0, c1, c2)),
            ColorSpace::Oklab => Ok(oklab_to_srgb(c0, c1, c2)),
            ColorSpace::Oklch => {
                let h_rad = c2.to_radians();
                let a = c1 * h_rad.cos();
                let b = c1 * h_rad.sin();
                Ok(oklab_to_srgb(c0, a, b))
            }
            ColorSpace::XyzD65 => {
                let lin = xyz_d65_to_linear_srgb(c0, c1, c2);
                Ok([
                    linear_to_srgb(lin[0]),
                    linear_to_srgb(lin[1]),
                    linear_to_srgb(lin[2]),
                ])
            }
            other => Err(ColorError::UnsupportedConversion(other.as_str())),
        }
    }

    /// Converts the color into OKLCH `[L, C, H]` (with `L ∈ [0, 1]`, `C ≥ 0`, `H ∈ [0, 360)`).
    pub fn to_oklch(&self) -> Result<[f64; 3], ColorError> {
        self.validate()?;
        let [c0, c1, c2] = [
            self.components[0].as_f64_or_zero(),
            self.components[1].as_f64_or_zero(),
            self.components[2].as_f64_or_zero(),
        ];

        match self.color_space {
            ColorSpace::Oklch => Ok([c0, c1, c2.rem_euclid(360.0)]),
            ColorSpace::Oklab => Ok(oklab_to_oklch(c0, c1, c2)),
            _ => {
                let srgb = self.to_srgb()?;
                let oklab = srgb_to_oklab(srgb[0], srgb[1], srgb[2]);
                Ok(oklab_to_oklch(oklab[0], oklab[1], oklab[2]))
            }
        }
    }

    /// Formats a clamped 6-digit `#rrggbb` hex string (using explicit `hex` fallback when present).
    pub fn to_hex(&self) -> Result<String, ColorError> {
        self.validate()?;
        if let Some(hex) = &self.hex {
            return Ok(hex.clone());
        }
        let [r, g, b] = self.to_srgb()?;
        Ok(format!(
            "#{:02x}{:02x}{:02x}",
            float_to_u8(r),
            float_to_u8(g),
            float_to_u8(b)
        ))
    }

    /// Computes WCAG 2.1 relative luminance (`0.0` for black .. `1.0` for white).
    pub fn relative_luminance(&self) -> Result<f64, ColorError> {
        let [r, g, b] = self.to_srgb()?;
        let lr = srgb_to_linear(r.clamp(0.0, 1.0));
        let lg = srgb_to_linear(g.clamp(0.0, 1.0));
        let lb = srgb_to_linear(b.clamp(0.0, 1.0));
        Ok(0.2126 * lr + 0.7152 * lg + 0.0722 * lb)
    }

    /// Computes the WCAG 2.1 contrast ratio (`1.0` .. `21.0`) between two opaque colors.
    pub fn contrast_ratio(&self, other: &Self) -> Result<f64, ColorError> {
        let l1 = self.relative_luminance()?;
        let l2 = other.relative_luminance()?;
        let (lighter, darker) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
        Ok((lighter + 0.05) / (darker + 0.05))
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

fn xyz_d65_to_linear_srgb(x: f64, y: f64, z: f64) -> [f64; 3] {
    [
        3.240_969_941_904_521 * x - 1.537_383_177_570_093 * y - 0.498_610_760_293 * z,
        -0.969_243_636_280_87 * x + 1.875_967_501_507_72 * y + 0.041_555_057_407_175 * z,
        0.055_630_079_696_993 * x - 0.203_976_958_888_97 * y + 1.056_971_514_242_878 * z,
    ]
}

fn srgb_to_oklab(red: f64, green: f64, blue: f64) -> [f64; 3] {
    let lr = srgb_to_linear(red);
    let lg = srgb_to_linear(green);
    let lb = srgb_to_linear(blue);

    let l_cone = (0.412_221_470_8 * lr + 0.536_332_536_3 * lg + 0.051_445_992_9 * lb).cbrt();
    let m_cone = (0.211_903_498_2 * lr + 0.680_699_545_1 * lg + 0.107_396_956_6 * lb).cbrt();
    let s_cone = (0.088_302_461_9 * lr + 0.281_718_837_6 * lg + 0.629_978_700_5 * lb).cbrt();

    [
        0.210_454_255_3 * l_cone + 0.793_617_785 * m_cone - 0.004_072_046_8 * s_cone,
        1.977_998_495_1 * l_cone - 2.428_592_205 * m_cone + 0.450_593_709_9 * s_cone,
        0.025_904_037_1 * l_cone + 0.782_771_766_2 * m_cone - 0.808_675_766 * s_cone,
    ]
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
