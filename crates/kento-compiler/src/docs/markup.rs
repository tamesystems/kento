//! Markup and `style` values for the docs catalog, safe by construction.
//!
//! [`Markup`] is finished HTML. It is only ever produced by [`El`], which escapes every text
//! node and attribute value, or by the one raw constructor, which takes a `&'static str` and
//! is used for hand-written SVG icons. Token text therefore cannot become markup.
//!
//! A `style` attribute is a [`Style`]: [`Prop`] is the closed list of properties the catalog
//! sets, and [`CssValue`] has no constructor from a string. Its constructors serialize typed
//! values (finite numbers, colors, shadow layers, keyword enums, quoted font-family names),
//! so no token value can end a declaration or start another one.
//!
//! JSON embedded in `<script>` is escaped separately, where the payload is written.

use crate::units::dimension_to_dp_with_base;
use kento_color::{ColorComponent, ColorValue};
use kento_core::{DimensionValue, FontFamilyValue, GradientStop, ShadowLayer, StrokeStyleKeyword};
use std::fmt::Write as _;

/// Escapes special HTML characters (`&`, `<`, `>`, `"`, `'`) to prevent markup injection.
///
/// U+0000 cannot be written in HTML (no character reference may name it, and a raw one is a
/// parse error that parsers drop or replace depending on where it sits), so it becomes
/// U+FFFD, which is what a conforming parser shows for it. The exact text stays available in
/// the JSON payload, where it is `\u0000`.
#[must_use]
pub fn html_escape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            '\0' => out.push('\u{FFFD}'),
            other => out.push(other),
        }
    }
    out
}

/// Finished HTML.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub(super) struct Markup(String);

impl Markup {
    /// The only way to write HTML that is not built by [`El`]: a string literal.
    const fn raw(html: String) -> Self {
        Self(html)
    }

    /// A hand-written SVG icon.
    pub(super) fn static_svg(svg: &'static str) -> Self {
        Self::raw(svg.to_owned())
    }

    /// An escaped text node.
    pub(super) fn text(text: &str) -> Self {
        Self(html_escape(text))
    }

    pub(super) fn push(&mut self, other: impl Into<Self>) {
        self.0.push_str(&other.into().0);
    }

    pub(super) fn as_str(&self) -> &str {
        &self.0
    }

    pub(super) fn into_string(self) -> String {
        self.0
    }
}

impl FromIterator<Markup> for Markup {
    fn from_iter<I: IntoIterator<Item = Self>>(iter: I) -> Self {
        let mut out = Self::default();
        for item in iter {
            out.push(item);
        }
        out
    }
}

impl From<El> for Markup {
    fn from(el: El) -> Self {
        el.finish()
    }
}

impl<M: Into<Self>> From<Option<M>> for Markup {
    fn from(maybe: Option<M>) -> Self {
        maybe.map_or_else(Self::default, Into::into)
    }
}

/// Starts an element. Tag and attribute names are literals; everything else is escaped.
pub(super) fn el(tag: &'static str) -> El {
    El {
        tag,
        void: false,
        attrs: String::new(),
        body: String::new(),
    }
}

/// A void element (`<wbr>`): it has no content and no end tag.
pub(super) fn void(tag: &'static str) -> Markup {
    El {
        void: true,
        ..el(tag)
    }
    .finish()
}

/// An element under construction.
#[derive(Debug, Clone)]
pub(super) struct El {
    tag: &'static str,
    void: bool,
    attrs: String,
    body: String,
}

impl El {
    pub(super) fn attr(mut self, name: &'static str, value: &str) -> Self {
        let _ = write!(self.attrs, " {name}=\"{}\"", html_escape(value));
        self
    }

    pub(super) fn class(self, class: &str) -> Self {
        self.attr("class", class)
    }

    /// A numeric attribute (SVG coordinates) with one decimal.
    pub(super) fn coord(self, name: &'static str, value: f64) -> Self {
        self.attr(name, &format!("{:.1}", finite(value)))
    }

    /// Adds the `style` attribute; an empty style adds nothing.
    pub(super) fn style(self, style: &Style) -> Self {
        if style.0.is_empty() {
            self
        } else {
            self.attr("style", &style.0)
        }
    }

    pub(super) fn text(mut self, text: &str) -> Self {
        self.body.push_str(&html_escape(text));
        self
    }

    pub(super) fn child(mut self, child: impl Into<Markup>) -> Self {
        self.body.push_str(&child.into().0);
        self
    }

    pub(super) fn finish(self) -> Markup {
        if self.void {
            return Markup(format!("<{}{}>", self.tag, self.attrs));
        }
        Markup(format!(
            "<{tag}{}>{}</{tag}>",
            self.attrs,
            self.body,
            tag = self.tag
        ))
    }
}

/// The properties the catalog sets in `style` attributes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Prop {
    Background,
    BoxShadow,
    Border,
    BorderRadius,
    BorderTopStyle,
    FontFamily,
    FontWeight,
    FontSize,
    LineHeight,
    LetterSpacing,
    Width,
    Height,
    Gap,
    Opacity,
    FlexGrow,
    AlignItems,
    MarginTop,
    /// `--blur`, read by the blur stage.
    Blur,
    /// `--motion-dur`, `--motion-delay`, `--motion-ease`: read by the motion previews.
    MotionDur,
    MotionDelay,
    MotionEase,
}

impl Prop {
    /// Every property name a generated `style` attribute may contain.
    #[cfg(test)]
    pub(super) const ALL: [Self; 21] = [
        Self::Background,
        Self::BoxShadow,
        Self::Border,
        Self::BorderRadius,
        Self::BorderTopStyle,
        Self::FontFamily,
        Self::FontWeight,
        Self::FontSize,
        Self::LineHeight,
        Self::LetterSpacing,
        Self::Width,
        Self::Height,
        Self::Gap,
        Self::Opacity,
        Self::FlexGrow,
        Self::AlignItems,
        Self::MarginTop,
        Self::Blur,
        Self::MotionDur,
        Self::MotionDelay,
        Self::MotionEase,
    ];

    pub(super) const fn name(self) -> &'static str {
        match self {
            Self::Background => "background",
            Self::BoxShadow => "box-shadow",
            Self::Border => "border",
            Self::BorderRadius => "border-radius",
            Self::BorderTopStyle => "border-top-style",
            Self::FontFamily => "font-family",
            Self::FontWeight => "font-weight",
            Self::FontSize => "font-size",
            Self::LineHeight => "line-height",
            Self::LetterSpacing => "letter-spacing",
            Self::Width => "width",
            Self::Height => "height",
            Self::Gap => "gap",
            Self::Opacity => "opacity",
            Self::FlexGrow => "flex-grow",
            Self::AlignItems => "align-items",
            Self::MarginTop => "margin-top",
            Self::Blur => "--blur",
            Self::MotionDur => "--motion-dur",
            Self::MotionDelay => "--motion-delay",
            Self::MotionEase => "--motion-ease",
        }
    }
}

/// The declarations of one `style` attribute.
#[derive(Debug, Clone, Default)]
pub(super) struct Style(String);

impl Style {
    pub(super) fn new() -> Self {
        Self::default()
    }

    pub(super) fn set(mut self, prop: Prop, value: &CssValue) -> Self {
        if !self.0.is_empty() {
            self.0.push(';');
        }
        let _ = write!(self.0, "{}:{}", prop.name(), value.0);
        self
    }
}

/// Fixed keywords the previews use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Keyword {
    /// `var(--accent)`, the catalog's own accent colour.
    Accent,
    Linear,
    Stretch,
    FlexStart,
    White,
    Black,
}

/// One CSS declaration value. There is deliberately no way to make one from a string.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct CssValue(String);

fn finite(value: f64) -> f64 {
    if value.is_finite() { value } else { 0.0 }
}

impl CssValue {
    /// A number as written by `{}`, the shortest text that reads back as the same value.
    pub(super) fn number(value: f64) -> Self {
        Self(finite(value).to_string())
    }

    pub(super) fn px(value: f64) -> Self {
        Self(format!("{}px", finite(value)))
    }

    /// `px` with a fixed number of decimals.
    pub(super) fn px_fixed(value: f64, decimals: usize) -> Self {
        Self(format!("{:.decimals$}px", finite(value)))
    }

    pub(super) fn percent(value: f64) -> Self {
        Self(format!("{}%", finite(value)))
    }

    pub(super) fn percent_fixed(value: f64, decimals: usize) -> Self {
        Self(format!("{:.decimals$}%", finite(value)))
    }

    pub(super) fn ms(value: f64) -> Self {
        Self(format!("{}ms", finite(value)))
    }

    /// Whole milliseconds.
    pub(super) fn ms_whole(value: f64) -> Self {
        Self(format!("{:.0}ms", finite(value)))
    }

    /// A number with a fixed number of decimals.
    pub(super) fn number_fixed(value: f64, decimals: usize) -> Self {
        Self(format!("{:.decimals$}", finite(value)))
    }

    /// A number with up to `decimals` decimals and no trailing zeros, plus `unit`.
    fn trimmed(value: f64, decimals: usize, unit: &'static str) -> Self {
        let text = format!("{:.decimals$}", finite(value));
        let text = text.trim_end_matches('0').trim_end_matches('.');
        let text = if text == "-0" { "0" } else { text };
        Self(format!("{text}{unit}"))
    }

    /// `px` with up to two decimals and no trailing zeros (`56px`, `1.5px`).
    pub(super) fn px_trimmed(value: f64) -> Self {
        Self::trimmed(value, 2, "px")
    }

    /// A unitless number with up to two decimals and no trailing zeros.
    pub(super) fn number_trimmed(value: f64) -> Self {
        Self::trimmed(value, 2, "")
    }

    /// `em` with up to four decimals and no trailing zeros.
    pub(super) fn em_trimmed(value: f64) -> Self {
        Self::trimmed(value, 4, "em")
    }

    pub(super) fn weight(weight: u16) -> Self {
        Self(weight.to_string())
    }

    pub(super) fn keyword(keyword: Keyword) -> Self {
        Self(
            match keyword {
                Keyword::Accent => "var(--accent)",
                Keyword::Linear => "linear",
                Keyword::Stretch => "stretch",
                Keyword::FlexStart => "flex-start",
                Keyword::White => "#ffffff",
                Keyword::Black => "#000000",
            }
            .to_owned(),
        )
    }

    pub(super) fn stroke(style: StrokeStyleKeyword) -> Self {
        Self(style.to_string())
    }

    /// The color as CSS Color 4 text. `None` when a component is not a finite number.
    pub(super) fn color(color: &ColorValue) -> Option<Self> {
        let finite_parts = color.alpha.is_finite()
            && color.components.iter().all(|component| match component {
                ColorComponent::Number(n) => n.is_finite(),
                ColorComponent::None(_) => true,
            });
        if !finite_parts {
            return None;
        }
        // The hex fallback is the one string a color carries: it is written only when it is
        // exactly `#rrggbb`, otherwise the color is written from its components.
        let hex_ok = color.hex.as_deref().is_none_or(|hex| {
            hex.len() == 7
                && hex.starts_with('#')
                && hex[1..].bytes().all(|b| b.is_ascii_hexdigit())
        });
        Some(Self(if hex_ok {
            color.to_css()
        } else {
            ColorValue {
                hex: None,
                ..color.clone()
            }
            .to_css()
        }))
    }

    /// `box-shadow` layers, written as the CSS targets write them, with every length in px:
    /// `rem` lengths are converted with the docs target's root font size, because the
    /// catalog page has a root font size of its own.
    pub(super) fn shadow(layers: &[ShadowLayer], rem_base: f64) -> Option<Self> {
        let px = |length: DimensionValue| {
            Some(dimension_to_dp_with_base(length, rem_base))
                .filter(|px| px.is_finite())
                .map(|px| Self::px(px).0)
        };
        let mut out = String::new();
        for layer in layers {
            if !out.is_empty() {
                out.push_str(", ");
            }
            if layer.inset {
                out.push_str("inset ");
            }
            let _ = write!(
                out,
                "{} {} {} {} {}",
                px(layer.offset_x)?,
                px(layer.offset_y)?,
                px(layer.blur)?,
                px(layer.spread)?,
                Self::color(&layer.color)?.0
            );
        }
        (!out.is_empty()).then_some(Self(out))
    }

    /// A `linear-gradient(...)` of the stops, written as the CSS targets write it.
    pub(super) fn gradient(stops: &[GradientStop]) -> Option<Self> {
        let mut parts = Vec::with_capacity(stops.len());
        for stop in stops {
            if !stop.position.is_finite() {
                return None;
            }
            parts.push(format!(
                "{} {}%",
                Self::color(&stop.color)?.0,
                stop.position * 100.0
            ));
        }
        (!parts.is_empty()).then(|| Self(format!("linear-gradient({})", parts.join(", "))))
    }

    /// The `border` shorthand.
    pub(super) fn border(width: &Self, style: StrokeStyleKeyword, color: &Self) -> Self {
        Self(format!("{} {style} {}", width.0, color.0))
    }

    /// `cubic-bezier(x1, y1, x2, y2)`. `None` when a control point is not finite.
    pub(super) fn cubic_bezier(points: [f64; 4]) -> Option<Self> {
        let [x1, y1, x2, y2] = points;
        points
            .iter()
            .all(|v| v.is_finite())
            .then(|| Self(format!("cubic-bezier({x1}, {y1}, {x2}, {y2})")))
    }

    /// A `font-family` list: every name a quoted CSS string, generic families as keywords.
    pub(super) fn font_families(families: &FontFamilyValue) -> Self {
        Self(css_font_family_list(families))
    }

    /// The value as it is written into a declaration (for notes that quote it).
    pub(super) fn as_str(&self) -> &str {
        &self.0
    }
}

/// Generic CSS font families, which must stay unquoted to keep their meaning.
const GENERIC_FONT_FAMILIES: &[&str] = &[
    "serif",
    "sans-serif",
    "monospace",
    "cursive",
    "fantasy",
    "system-ui",
    "ui-serif",
    "ui-sans-serif",
    "ui-monospace",
    "ui-rounded",
    "emoji",
    "math",
    "fangsong",
];

/// Serializes one family name as a CSS string, so no character in it (`;`, `}`, quotes)
/// can end the `font-family` declaration.
pub(super) fn css_font_family_name(name: &str) -> String {
    let trimmed = name.trim();
    let unquoted = trimmed
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .or_else(|| {
            trimmed
                .strip_prefix('\'')
                .and_then(|rest| rest.strip_suffix('\''))
        })
        .unwrap_or(trimmed);
    let lower = unquoted.to_ascii_lowercase();
    if GENERIC_FONT_FAMILIES.contains(&lower.as_str()) {
        return lower;
    }
    let mut out = String::with_capacity(unquoted.len() + 2);
    out.push('"');
    for ch in unquoted.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

pub(super) fn css_font_family_list(ff: &FontFamilyValue) -> String {
    match ff {
        FontFamilyValue::Single(s) => css_font_family_name(s),
        FontFamilyValue::Stack(v) => v
            .iter()
            .map(|name| css_font_family_name(name))
            .collect::<Vec<_>>()
            .join(", "),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_and_attributes_are_escaped_by_default() {
        let evil = "\"><script>alert(1)</script>'";
        let html = el("div")
            .class(evil)
            .attr("title", evil)
            .text(evil)
            .child(el("span").text("<b>"))
            .finish();
        assert_eq!(
            html.as_str(),
            "<div class=\"&quot;&gt;&lt;script&gt;alert(1)&lt;/script&gt;&#39;\" \
             title=\"&quot;&gt;&lt;script&gt;alert(1)&lt;/script&gt;&#39;\">\
             &quot;&gt;&lt;script&gt;alert(1)&lt;/script&gt;&#39;<span>&lt;b&gt;</span></div>"
        );
        assert_eq!(Markup::text("<i>").as_str(), "&lt;i&gt;");
    }

    #[test]
    fn styles_are_built_from_listed_properties_and_typed_values() {
        let style = Style::new()
            .set(Prop::Width, &CssValue::px_fixed(16.0, 0))
            .set(Prop::Opacity, &CssValue::number_fixed(0.4, 3))
            .set(Prop::Background, &CssValue::keyword(Keyword::Accent));
        let html = el("span").style(&style).finish();
        assert_eq!(
            html.as_str(),
            "<span style=\"width:16px;opacity:0.400;background:var(--accent)\"></span>"
        );
        assert_eq!(el("i").style(&Style::new()).finish().as_str(), "<i></i>");
        // Numbers that are not finite are written as zero, never as text.
        assert_eq!(CssValue::px(f64::NAN).as_str(), "0px");
        assert_eq!(CssValue::percent(f64::INFINITY).as_str(), "0%");
        assert_eq!(CssValue::px_trimmed(1.50).as_str(), "1.5px");
        assert_eq!(CssValue::em_trimmed(-0.025).as_str(), "-0.025em");
        assert_eq!(CssValue::number_trimmed(-0.001).as_str(), "0");
        let names: Vec<&str> = Prop::ALL.iter().map(|prop| prop.name()).collect();
        let mut unique = names.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), names.len());
    }

    #[test]
    fn a_color_never_carries_a_string_into_a_style() {
        let mut color = ColorValue::parse_css("#2563eb").expect("hex");
        assert_eq!(CssValue::color(&color).unwrap().as_str(), color.to_css());
        // A hex fallback that is not `#rrggbb` is not written.
        color.hex = Some("red;position:fixed;inset:0".to_owned());
        let css = CssValue::color(&color).unwrap();
        assert!(css.as_str().starts_with("color(srgb "), "{}", css.as_str());
        assert!(!css.as_str().contains(';'), "{}", css.as_str());
        color.alpha = f64::NAN;
        assert!(CssValue::color(&color).is_none());
        assert!(CssValue::cubic_bezier([0.2, f64::NAN, 0.0, 1.0]).is_none());
        assert_eq!(
            CssValue::cubic_bezier([0.2, 0.0, 0.0, 1.0])
                .unwrap()
                .as_str(),
            "cubic-bezier(0.2, 0, 0, 1)"
        );
        assert!(CssValue::shadow(&[], 16.0).is_none());
        assert!(CssValue::gradient(&[]).is_none());
    }

    #[test]
    fn font_family_names_are_serialized_as_css_strings() {
        assert_eq!(css_font_family_name("Inter"), "\"Inter\"");
        assert_eq!(css_font_family_name("Helvetica Neue"), "\"Helvetica Neue\"");
        assert_eq!(
            css_font_family_name("\"Helvetica Neue\""),
            "\"Helvetica Neue\""
        );
        assert_eq!(css_font_family_name("Sans-Serif"), "sans-serif");
        assert_eq!(css_font_family_name("system-ui"), "system-ui");
        assert_eq!(
            css_font_family_name("x;position:fixed;inset:0"),
            "\"x;position:fixed;inset:0\""
        );
        assert_eq!(css_font_family_name("a\"b\\c\nd"), "\"a\\\"b\\\\c d\"");
        let stack = FontFamilyValue::Stack(vec![
            "Inter".to_owned(),
            "x;color:red".to_owned(),
            "sans-serif".to_owned(),
        ]);
        assert_eq!(
            css_font_family_list(&stack),
            "\"Inter\", \"x;color:red\", sans-serif"
        );
    }
}
