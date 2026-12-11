//! Strongly-typed representations of all 13 DTCG 2025.10 token types.

use kento_color::ColorValue;
use serde::{Deserialize, Serialize};
use std::fmt;

/// Units permitted by DTCG 2025.10 `dimension`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DimensionUnit {
    Px,
    Rem,
}

impl fmt::Display for DimensionUnit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Px => f.write_str("px"),
            Self::Rem => f.write_str("rem"),
        }
    }
}

/// DTCG 2025.10 `dimension` value.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DimensionValue {
    pub value: f64,
    pub unit: DimensionUnit,
}

impl fmt::Display for DimensionValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}{}", self.value, self.unit)
    }
}

/// Units permitted by DTCG 2025.10 `duration`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DurationUnit {
    Ms,
    S,
}

impl fmt::Display for DurationUnit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Ms => f.write_str("ms"),
            Self::S => f.write_str("s"),
        }
    }
}

/// DTCG 2025.10 `duration` value.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DurationValue {
    pub value: f64,
    pub unit: DurationUnit,
}

impl fmt::Display for DurationValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}{}", self.value, self.unit)
    }
}

/// DTCG 2025.10 `fontFamily` value (single font name or fallback stack).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum FontFamilyValue {
    Single(String),
    Stack(Vec<String>),
}

/// Named font weight keywords permitted by DTCG 2025.10 `fontWeight`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FontWeightKeyword {
    Thin,
    Hairline,
    ExtraLight,
    UltraLight,
    Light,
    Normal,
    Regular,
    Book,
    Medium,
    SemiBold,
    DemiBold,
    Bold,
    ExtraBold,
    UltraBold,
    Black,
    Heavy,
    ExtraBlack,
    UltraBlack,
}

impl FontWeightKeyword {
    /// Returns the numeric CSS font-weight equivalent (`100`..=`950`).
    #[must_use]
    pub const fn to_numeric(self) -> u16 {
        match self {
            Self::Thin | Self::Hairline => 100,
            Self::ExtraLight | Self::UltraLight => 200,
            Self::Light => 300,
            Self::Normal | Self::Regular | Self::Book => 400,
            Self::Medium => 500,
            Self::SemiBold | Self::DemiBold => 600,
            Self::Bold => 700,
            Self::ExtraBold | Self::UltraBold => 800,
            Self::Black | Self::Heavy => 900,
            Self::ExtraBlack | Self::UltraBlack => 950,
        }
    }
}

/// DTCG 2025.10 `fontWeight` value (`1..=1000` or named keyword).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum FontWeightValue {
    Numeric(u16),
    Named(FontWeightKeyword),
}

impl FontWeightValue {
    #[must_use]
    pub const fn to_numeric(self) -> u16 {
        match self {
            Self::Numeric(n) => n,
            Self::Named(k) => k.to_numeric(),
        }
    }
}

/// Standard stroke-style string keywords in DTCG 2025.10.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StrokeStyleKeyword {
    Solid,
    Dashed,
    Dotted,
    Double,
    Groove,
    Ridge,
    Outset,
    Inset,
}

impl fmt::Display for StrokeStyleKeyword {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            Self::Solid => "solid",
            Self::Dashed => "dashed",
            Self::Dotted => "dotted",
            Self::Double => "double",
            Self::Groove => "groove",
            Self::Ridge => "ridge",
            Self::Outset => "outset",
            Self::Inset => "inset",
        };
        f.write_str(s)
    }
}

/// SVG/DTCG line cap style for structured `strokeStyle` values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LineCap {
    Round,
    Butt,
    Square,
}

/// DTCG 2025.10 `strokeStyle` value (keyword or dashArray + lineCap object).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum StrokeStyleValue {
    Keyword(StrokeStyleKeyword),
    Object {
        #[serde(rename = "dashArray")]
        dash_array: Vec<DimensionValue>,
        #[serde(rename = "lineCap")]
        line_cap: LineCap,
    },
}

/// DTCG 2025.10 `border` composite value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BorderValue {
    pub color: ColorValue,
    pub width: DimensionValue,
    pub style: StrokeStyleValue,
}

const fn default_zero_duration() -> DurationValue {
    DurationValue {
        value: 0.0,
        unit: DurationUnit::Ms,
    }
}

const fn default_zero_dimension() -> DimensionValue {
    DimensionValue {
        value: 0.0,
        unit: DimensionUnit::Px,
    }
}

/// DTCG 2025.10 `transition` composite value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TransitionValue {
    pub duration: DurationValue,
    #[serde(default = "default_zero_duration")]
    pub delay: DurationValue,
    pub timing_function: [f64; 4],
}

/// A single layer of a DTCG 2025.10 `shadow` composite token.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ShadowLayer {
    pub color: ColorValue,
    pub offset_x: DimensionValue,
    pub offset_y: DimensionValue,
    pub blur: DimensionValue,
    #[serde(default = "default_zero_dimension")]
    pub spread: DimensionValue,
    #[serde(default)]
    pub inset: bool,
}

/// A single color stop of a DTCG 2025.10 `gradient` composite token.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GradientStop {
    pub color: ColorValue,
    pub position: f64,
}

/// DTCG 2025.10 `typography` composite token.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TypographyValue {
    pub font_family: FontFamilyValue,
    pub font_size: DimensionValue,
    pub font_weight: FontWeightValue,
    #[serde(default = "default_zero_dimension")]
    pub letter_spacing: DimensionValue,
    pub line_height: f64,
}

/// Canonical, validated typed value for any DTCG 2025.10 token.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "camelCase")]
pub enum TypedValue {
    Color(ColorValue),
    Dimension(DimensionValue),
    FontFamily(FontFamilyValue),
    FontWeight(FontWeightValue),
    Duration(DurationValue),
    CubicBezier([f64; 4]),
    Number(f64),
    StrokeStyle(StrokeStyleValue),
    Border(BorderValue),
    Transition(TransitionValue),
    Shadow(Vec<ShadowLayer>),
    Gradient(Vec<GradientStop>),
    Typography(TypographyValue),
}
