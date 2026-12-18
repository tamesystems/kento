//! Token previews: one typed model, drawn at two sizes.
//!
//! [`prepare`] turns a resolved token into a [`Preview`] once, from its typed value and its
//! role. [`layout`] draws that preview for the table row or for the inspector; the limits of
//! each size (how wide a bar may get, where a blur stops) live there and nowhere else. The
//! page script never computes a preview: it clones what was drawn here.

use super::markup::{CssValue, El, Keyword, Markup, Prop, Style, el};
use crate::units::{dimension_to_dp_with_base, duration_to_ms};
use kento_color::{ColorComponent, ColorSpace, ColorValue};
use kento_core::{
    LineCap, StrokeStyleKeyword, StrokeStyleValue, TokenRole, TokenType, TypedValue,
    TypographyValue,
};
use kento_resolver::ResolvedToken;
use std::fmt::Write as _;

/// What can be drawn for a token. Each variant holds exactly what its drawing needs.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Preview {
    Color {
        fill: CssValue,
        /// WCAG contrast against white and black, composited when translucent.
        contrast_white: Option<f64>,
        contrast_black: Option<f64>,
    },
    Gradient {
        fill: CssValue,
    },
    Shadow {
        shadow: CssValue,
    },
    Dimension {
        px: f64,
        role: TokenRole,
    },
    Border {
        width_px: f64,
        style: StrokeStyleKeyword,
        color: CssValue,
        /// Detail CSS cannot express (custom `dashArray` / `lineCap`).
        note: Option<String>,
    },
    Stroke {
        style: StrokeStyleKeyword,
        note: Option<String>,
    },
    Typography(Specimen),
    FontFamily {
        families: CssValue,
    },
    FontWeight {
        weight: u16,
    },
    Number {
        value: f64,
        role: TokenRole,
    },
    Duration {
        ms: f64,
    },
    Curve {
        curve: Curve,
    },
    Transition {
        duration_ms: f64,
        delay_ms: f64,
        curve: Curve,
    },
    /// A value that did not parse, or has no type: shown as text, never drawn.
    Text,
}

/// A `cubic-bezier` whose control points are all finite.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Curve {
    points: [f64; 4],
    css: CssValue,
}

impl Curve {
    fn of(points: [f64; 4]) -> Option<Self> {
        CssValue::cubic_bezier(points).map(|css| Self { points, css })
    }
}

/// A `typography` token as its specimen is drawn.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Specimen {
    families: CssValue,
    weight: u16,
    /// The real font size in px (a size that is not positive falls back to 16).
    size_px: f64,
    /// Tracking relative to the font size, so it stays truthful when the size is capped.
    spacing_em: f64,
    line_height: f64,
    /// `size 56px · line 1.05 · tracking -1.4px · weight 700`, from the token's own values.
    summary: String,
}

/// Largest font size the inspector specimen is drawn at.
const SPECIMEN_MAX_PX: f64 = 64.0;

impl Specimen {
    fn of(t: &TypographyValue, rem_base: f64) -> Self {
        let size_px = dimension_to_dp_with_base(t.font_size, rem_base);
        let size_px = if size_px.is_finite() && size_px > 0.0 {
            size_px
        } else {
            16.0
        };
        let spacing_px = dimension_to_dp_with_base(t.letter_spacing, rem_base);
        let spacing_em = if spacing_px.is_finite() {
            (spacing_px / size_px).clamp(-0.5, 2.0)
        } else {
            0.0
        };
        let line_height = if t.line_height.is_finite() && t.line_height > 0.0 {
            t.line_height.clamp(0.5, 4.0)
        } else {
            1.2
        };
        let weight = t.font_weight.to_numeric();
        Self {
            families: CssValue::font_families(&t.font_family),
            weight,
            size_px,
            spacing_em,
            line_height,
            summary: format!(
                "size {} · line {} · tracking {} · weight {weight}",
                t.font_size, t.line_height, t.letter_spacing
            ),
        }
    }

    /// The size the inspector draws the specimen at.
    fn shown_px(&self) -> f64 {
        self.size_px.clamp(8.0, SPECIMEN_MAX_PX)
    }

    /// The inspector specimen's declarations.
    fn style(&self) -> Style {
        Style::new()
            .set(Prop::FontFamily, &self.families)
            .set(Prop::FontWeight, &CssValue::weight(self.weight))
            .set(Prop::FontSize, &CssValue::px_trimmed(self.shown_px()))
            .set(
                Prop::LineHeight,
                &CssValue::number_trimmed(self.line_height),
            )
            .set(Prop::LetterSpacing, &CssValue::em_trimmed(self.spacing_em))
    }

    /// The summary, saying so when the specimen is not drawn at its real size.
    fn meta(&self) -> String {
        let mut meta = self.summary.clone();
        if (self.shown_px() - self.size_px).abs() > f64::EPSILON {
            let _ = write!(
                meta,
                " · drawn at {}",
                CssValue::px_trimmed(self.shown_px()).as_str()
            );
        }
        meta
    }

    /// Font size in px, shown beside the fixed-size row specimen.
    fn size_label(&self) -> String {
        CssValue::number_trimmed(self.size_px).as_str().to_owned()
    }
}

const fn solid_srgb(r: f64, g: f64, b: f64) -> ColorValue {
    ColorValue {
        color_space: ColorSpace::Srgb,
        components: [
            ColorComponent::Number(r),
            ColorComponent::Number(g),
            ColorComponent::Number(b),
        ],
        alpha: 1.0,
        hex: None,
    }
}

/// CSS keyword plus a note for the parts CSS borders cannot express.
fn stroke_style_parts(style: &StrokeStyleValue) -> (StrokeStyleKeyword, Option<String>) {
    match style {
        StrokeStyleValue::Keyword(k) => (*k, None),
        StrokeStyleValue::Object {
            dash_array,
            line_cap,
        } => {
            let dashes = dash_array
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(" ");
            let cap = match line_cap {
                LineCap::Round => "round",
                LineCap::Butt => "butt",
                LineCap::Square => "square",
            };
            (
                StrokeStyleKeyword::Dashed,
                Some(format!(
                    "dashArray {dashes} · {cap} cap (CSS output falls back to dashed)"
                )),
            )
        }
    }
}

/// The preview of a resolved token. `rem_base` is the docs target's root font size.
pub(super) fn prepare(tok: &ResolvedToken, rem_base: f64) -> Preview {
    let Some(typed) = &tok.typed else {
        return prepare_unparsed(tok);
    };
    let drawn = match typed {
        TypedValue::Color(c) => CssValue::color(c).map(|fill| Preview::Color {
            fill,
            contrast_white: c.contrast_ratio_over(&solid_srgb(1.0, 1.0, 1.0)).ok(),
            contrast_black: c.contrast_ratio_over(&solid_srgb(0.0, 0.0, 0.0)).ok(),
        }),
        TypedValue::Gradient(stops) => {
            CssValue::gradient(stops).map(|fill| Preview::Gradient { fill })
        }
        TypedValue::Shadow(layers) => {
            CssValue::shadow(layers, rem_base).map(|shadow| Preview::Shadow { shadow })
        }
        TypedValue::Dimension(d) => Some(Preview::Dimension {
            px: dimension_to_dp_with_base(*d, rem_base),
            role: tok.role,
        }),
        TypedValue::Border(b) => {
            let (style, note) = stroke_style_parts(&b.style);
            let width_px = dimension_to_dp_with_base(b.width, rem_base);
            CssValue::color(&b.color)
                .filter(|_| width_px.is_finite())
                .map(|color| Preview::Border {
                    width_px,
                    style,
                    color,
                    note,
                })
        }
        TypedValue::StrokeStyle(style) => {
            let (style, note) = stroke_style_parts(style);
            Some(Preview::Stroke { style, note })
        }
        TypedValue::Typography(t) => Some(Preview::Typography(Specimen::of(t, rem_base))),
        TypedValue::FontFamily(ff) => Some(Preview::FontFamily {
            families: CssValue::font_families(ff),
        }),
        TypedValue::FontWeight(fw) => Some(Preview::FontWeight {
            weight: fw.to_numeric(),
        }),
        TypedValue::Number(n) => Some(Preview::Number {
            value: *n,
            role: tok.role,
        }),
        TypedValue::Duration(d) => Some(duration_to_ms(*d))
            .filter(|ms| ms.is_finite())
            .map(|ms| Preview::Duration { ms }),
        TypedValue::CubicBezier(points) => Curve::of(*points).map(|curve| Preview::Curve { curve }),
        TypedValue::Transition(t) => {
            let duration_ms = duration_to_ms(t.duration);
            let delay_ms = duration_to_ms(t.delay);
            Curve::of(t.timing_function)
                .filter(|_| duration_ms.is_finite() && delay_ms.is_finite())
                .map(|curve| Preview::Transition {
                    duration_ms,
                    delay_ms,
                    curve,
                })
        }
    };
    drawn.unwrap_or(Preview::Text)
}

/// A value that did not validate (lenient builds keep it as written).
fn prepare_unparsed(tok: &ResolvedToken) -> Preview {
    match tok.token_type {
        // A color written as a CSS string is parsed into a color first; the string itself
        // is never drawn.
        Some(TokenType::Color) => tok
            .value
            .as_str()
            .and_then(ColorValue::parse_css)
            .and_then(|color| CssValue::color(&color))
            .map_or(Preview::Text, |fill| Preview::Color {
                fill,
                contrast_white: None,
                contrast_black: None,
            }),
        // The inspector still presents it as a number, with nothing drawn.
        Some(TokenType::Number) => Preview::Number {
            value: f64::NAN,
            role: TokenRole::Unknown,
        },
        _ => Preview::Text,
    }
}

/// How a `dimension` is drawn, from its role. DTCG has no blur, radius, font-size,
/// letter-spacing, stroke-width or breakpoint type; every other dimension is a length bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DimensionKind {
    Blur,
    Radius,
    FontSize,
    LetterSpacing,
    BorderWidth,
    Breakpoint,
    Bar,
}

impl DimensionKind {
    pub(super) const fn of(role: TokenRole) -> Self {
        match role {
            TokenRole::Blur => Self::Blur,
            TokenRole::Radius => Self::Radius,
            TokenRole::FontSize => Self::FontSize,
            TokenRole::LetterSpacing => Self::LetterSpacing,
            TokenRole::BorderWidth => Self::BorderWidth,
            TokenRole::Breakpoint => Self::Breakpoint,
            _ => Self::Bar,
        }
    }
}

/// How a `number` is drawn, from its role.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum NumberKind {
    LineHeight,
    Opacity,
    OpacityPercent,
    ZIndex,
    FontWeight,
    Plain,
}

impl NumberKind {
    pub(super) const fn of(role: TokenRole) -> Self {
        match role {
            TokenRole::LineHeight => Self::LineHeight,
            TokenRole::Opacity => Self::Opacity,
            TokenRole::OpacityPercent => Self::OpacityPercent,
            TokenRole::ZIndex => Self::ZIndex,
            TokenRole::FontWeight => Self::FontWeight,
            _ => Self::Plain,
        }
    }
}

/// Every z-index token of one context, highest first: the inspector ranks a token in it.
#[derive(Debug, Clone, Default)]
pub(super) struct ZStack(Vec<ZLayer>);

#[derive(Debug, Clone)]
struct ZLayer {
    path: String,
    label: String,
    value: f64,
}

/// Layers listed around the inspected one.
const Z_WINDOW: usize = 7;

impl ZStack {
    /// `tokens` are `(path, displayed value, preview)` of one context.
    pub(super) fn of<'a>(tokens: impl Iterator<Item = (&'a str, &'a str, &'a Preview)>) -> Self {
        let mut layers: Vec<ZLayer> = tokens
            .filter_map(|(path, label, preview)| match preview {
                Preview::Number { value, role }
                    if NumberKind::of(*role) == NumberKind::ZIndex && value.is_finite() =>
                {
                    Some(ZLayer {
                        path: path.to_owned(),
                        label: label.to_owned(),
                        value: *value,
                    })
                }
                _ => None,
            })
            .collect();
        // Highest first. Equal values (`-0` and `0` are equal) are ordered by path without
        // regard to case, then lowercase before uppercase, as the page's `localeCompare` did
        // for plain names, but without depending on a locale.
        let lowercase_first = |path: &str| -> String {
            path.chars()
                .map(|c| {
                    if c.is_lowercase() {
                        c.to_ascii_uppercase()
                    } else {
                        c.to_ascii_lowercase()
                    }
                })
                .collect()
        };
        layers.sort_by(|a, b| {
            b.value
                .partial_cmp(&a.value)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.path.to_lowercase().cmp(&b.path.to_lowercase()))
                .then_with(|| lowercase_first(&a.path).cmp(&lowercase_first(&b.path)))
                .then_with(|| a.path.cmp(&b.path))
        });
        Self(layers)
    }
}

/// Where a preview is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Size {
    /// The preview cell of a table row.
    Row,
    /// The card at the top of the inspector.
    Inspector,
}

/// The token a preview is drawn for.
#[derive(Debug, Clone, Copy)]
pub(super) struct Shown<'a> {
    pub(super) path: &'a str,
    /// The value as text (the CSS value), for titles and notes.
    pub(super) label: &'a str,
    pub(super) stack: &'a ZStack,
}

/// Draws `preview` at `size`.
pub(super) fn layout(preview: &Preview, size: Size, shown: Shown<'_>) -> Markup {
    match size {
        Size::Row => row(preview, shown.label),
        Size::Inspector => inspector(preview, shown),
    }
}

/// The swatch fill of a color card; `None` when the color cannot be drawn.
pub(super) fn card_fill(preview: &Preview) -> Option<Style> {
    match preview {
        Preview::Color { fill, .. } => Some(Style::new().set(Prop::Background, fill)),
        _ => None,
    }
}

/// Contrast against white, for the color card's WCAG chip.
pub(super) const fn contrast_on_white(preview: &Preview) -> Option<f64> {
    match preview {
        Preview::Color { contrast_white, .. } => *contrast_white,
        _ => None,
    }
}

// ── Shared pieces ───────────────────────────────────────────────────────────────────────

/// Duration used to demo a `cubicBezier` token, which has no duration of its own.
const BEZIER_DEMO_MS: f64 = 700.0;
/// Viewport width that fills the breakpoint track.
const BREAKPOINT_REFERENCE_PX: f64 = 1920.0;
/// Upper bound for radii written into `border-radius`; the browser reduces oversized radii
/// to a pill, so "full" values such as `9999px` stay meaningful.
const RADIUS_MAX_PX: f64 = 9999.0;

fn div(class: &str) -> El {
    el("div").class(class)
}

fn span(class: &str) -> El {
    el("span").class(class)
}

/// Alpha in `0..=1` for an opacity-like number token.
fn opacity_alpha(kind: NumberKind, value: f64) -> f64 {
    if kind == NumberKind::OpacityPercent {
        (value / 100.0).clamp(0.0, 1.0)
    } else {
        value.clamp(0.0, 1.0)
    }
}

/// Position of a duration on a 10ms..10s log scale (percent), so 150ms, 500ms and 4s stay
/// distinguishable. Zero and invalid durations are empty.
fn duration_scale_pct(ms: f64) -> f64 {
    if !ms.is_finite() || ms <= 0.0 {
        return 0.0;
    }
    ((ms / 10.0).log10() / 3.0 * 100.0).clamp(3.0, 100.0)
}

/// Vertical range the curve actually covers, always including the `0..=1` progress band.
fn bezier_y_extent(y1: f64, y2: f64) -> (f64, f64) {
    let (mut lo, mut hi) = (0.0_f64, 1.0_f64);
    for step in 0..=48_u8 {
        let t = f64::from(step) / 48.0;
        let u = 1.0 - t;
        let y = (3.0 * u * u * t).mul_add(y1, (3.0 * u * t * t).mul_add(y2, t * t * t));
        lo = lo.min(y);
        hi = hi.max(y);
    }
    (lo, hi)
}

/// Draws the easing curve fitted to its real vertical extent, so overshoot and
/// anticipation keep their shape instead of being clamped flat. When the curve leaves the
/// `0..=1` band, dashed guides mark where 0 and 1 sit.
fn bezier_svg(points: [f64; 4]) -> Markup {
    let [x1, y1, x2, y2] = points.map(|v| if v.is_finite() { v } else { 0.0 });
    let (y1, y2) = (y1.clamp(-20.0, 20.0), y2.clamp(-20.0, 20.0));
    let (lo, hi) = bezier_y_extent(y1, y2);
    let span = (hi - lo).max(f64::EPSILON);
    let sx = |x: f64| 6.0 + x.clamp(0.0, 1.0) * 40.0;
    let sy = |y: f64| 22.0 - (y - lo) / span * 18.0;
    let (cx1, cy1, cx2, cy2) = (sx(x1), sy(y1), sx(x2), sy(y2));
    let (y_start, y_end) = (sy(0.0), sy(1.0));
    let stroke = |line: El| line.attr("stroke", "currentColor");
    let guide = |y: f64| {
        stroke(
            el("line")
                .attr("x1", "2")
                .coord("y1", y)
                .attr("x2", "50")
                .coord("y2", y),
        )
        .attr("stroke-opacity", "0.32")
        .attr("stroke-width", "0.6")
        .attr("stroke-dasharray", "2 2")
    };
    let handle = |x: &str, y: f64, cx: f64, cy: f64| {
        stroke(
            el("line")
                .attr("x1", x)
                .coord("y1", y)
                .coord("x2", cx)
                .coord("y2", cy),
        )
        .attr("stroke-opacity", "0.28")
        .attr("stroke-width", "1")
    };
    let point = |cx: f64, cy: f64| {
        el("circle")
            .coord("cx", cx)
            .coord("cy", cy)
            .attr("r", "1.8")
            .attr("fill", "var(--accent)")
    };
    let mut svg = el("svg")
        .class("curve-svg")
        .attr("viewBox", "0 0 52 26")
        .attr("fill", "none")
        .attr("aria-hidden", "true");
    if lo < -1e-6 || hi > 1.0 + 1e-6 {
        svg = svg.child(guide(y_start)).child(guide(y_end));
    }
    svg.child(handle("6", y_start, cx1, cy1))
        .child(handle("46", y_end, cx2, cy2))
        .child(
            el("path")
                .attr(
                    "d",
                    &format!(
                        "M 6 {y_start:.1} C {cx1:.1} {cy1:.1}, {cx2:.1} {cy2:.1}, 46 {y_end:.1}"
                    ),
                )
                .attr("stroke", "var(--accent)")
                .attr("stroke-width", "2")
                .attr("stroke-linecap", "round"),
        )
        .child(point(cx1, cy1))
        .child(point(cx2, cy2))
        .finish()
}

/// The `--motion-*` properties that drive a motion preview.
fn motion_vars(duration: &CssValue, delay: &CssValue, ease: &CssValue) -> Style {
    Style::new()
        .set(Prop::MotionDur, duration)
        .set(Prop::MotionDelay, delay)
        .set(Prop::MotionEase, ease)
}

// ── Table row ───────────────────────────────────────────────────────────────────────────

/// Widest border drawn in a table row; thicker borders would fill the 20px sample box.
const ROW_BORDER_MAX_PX: f64 = 8.0;
/// Longest plain dimension bar in a table row; longer values get an overflow marker.
const ROW_BAR_MAX_PX: f64 = 64.0;
/// Blur radii are scaled by this factor in the table row so the small inline stage (4px
/// stripes) reads the same as the inspector stage (14px stripes) at the true value.
const ROW_BLUR_SCALE: f64 = 0.3;
/// Upper bound for the scaled row blur; beyond this the stage is already a flat wash.
const ROW_BLUR_MAX_PX: f64 = 12.0;
/// Largest font size a row specimen is drawn at.
const ROW_FONT_MAX_PX: f64 = 22.0;
/// Thickest stroke-width line in a row.
const ROW_STROKE_MAX_PX: f64 = 20.0;

/// Text-only preview used whenever a value cannot be drawn safely or meaningfully.
fn text_pill(label: &str) -> Markup {
    span("num-pill").attr("title", label).text(label).finish()
}

/// Marker appended when a preview had to stop short of the real value.
fn overflow_mark(shown: bool) -> Option<El> {
    shown.then(|| {
        span("dim-over")
            .attr("title", "Larger than the preview can show")
            .attr("aria-hidden", "true")
            .text("+")
    })
}

fn row(preview: &Preview, label: &str) -> Markup {
    match preview {
        Preview::Text => text_pill(label),
        Preview::Color { fill, .. } | Preview::Gradient { fill } => div("mini-swatch")
            .child(el("span").style(&Style::new().set(Prop::Background, fill)))
            .finish(),
        Preview::Shadow { shadow } => div("shadow-stage")
            .child(div("shadow-preview").style(&Style::new().set(Prop::BoxShadow, shadow)))
            .finish(),
        Preview::Border {
            width_px,
            style,
            color,
            ..
        } => {
            let width = CssValue::px_fixed(width_px.clamp(0.0, ROW_BORDER_MAX_PX), 1);
            span("typo-row")
                .child(
                    div("border-stage")
                        .attr("title", &format!("Border {label}"))
                        .child(
                            div("border-preview").style(
                                &Style::new()
                                    .set(Prop::Border, &CssValue::border(&width, *style, color)),
                            ),
                        ),
                )
                .child(overflow_mark(*width_px > ROW_BORDER_MAX_PX))
                .finish()
        }
        Preview::Stroke { style, .. } => div("stroke-preview")
            .attr("title", &format!("Stroke {label}"))
            .child(
                el("span")
                    .style(&Style::new().set(Prop::BorderTopStyle, &CssValue::stroke(*style))),
            )
            .finish(),
        Preview::Typography(specimen) => row_specimen(
            Style::new()
                .set(Prop::FontFamily, &specimen.families)
                .set(Prop::FontWeight, &CssValue::weight(specimen.weight)),
            Some(&specimen.size_label()),
        ),
        Preview::FontFamily { families } => {
            row_specimen(Style::new().set(Prop::FontFamily, families), None)
        }
        Preview::FontWeight { weight } => row_specimen(
            Style::new().set(Prop::FontWeight, &CssValue::weight(*weight)),
            None,
        ),
        Preview::Curve { curve } => row_curve(curve, BEZIER_DEMO_MS, 0.0, label),
        Preview::Transition {
            duration_ms,
            delay_ms,
            curve,
        } => row_curve(curve, *duration_ms, *delay_ms, label),
        Preview::Duration { ms } => div("motion-inline")
            .style(&motion_vars(
                &CssValue::ms_whole(ms.max(1.0)),
                &CssValue::ms_whole(0.0),
                &CssValue::keyword(Keyword::Linear),
            ))
            .attr(
                "title",
                &format!("{label} on a 10ms–10s log scale · hover row to preview"),
            )
            .child(
                div("motion-rail")
                    .child(span("motion-fill").style(&Style::new().set(
                        Prop::Width,
                        &CssValue::percent_fixed(duration_scale_pct(*ms).clamp(0.0, 100.0), 0),
                    )))
                    .child(span("motion-dot")),
            )
            .finish(),
        Preview::Number { value, role } => row_number(*value, NumberKind::of(*role), label),
        Preview::Dimension { px, role } => row_dimension(*px, DimensionKind::of(*role), label),
    }
}

/// The fixed-size `Aa` specimen, with the real font size beside it when there is one.
fn row_specimen(style: Style, size_label: Option<&str>) -> Markup {
    span("typo-row")
        .child(
            span("typo-specimen")
                .style(&style.set(Prop::FontSize, &CssValue::px_fixed(15.0, 0)))
                .text("Aa"),
        )
        .child(size_label.map(|label| {
            span("typo-size")
                .attr("title", "Font size in px")
                .text(label)
        }))
        .finish()
}

fn row_curve(curve: &Curve, duration_ms: f64, delay_ms: f64, label: &str) -> Markup {
    div("bezier-inline")
        .style(&motion_vars(
            &CssValue::ms_whole(duration_ms.max(1.0)),
            &CssValue::ms_whole(delay_ms.max(0.0)),
            &curve.css,
        ))
        .attr("title", &format!("Hover row to preview {label}"))
        .child(bezier_svg(curve.points))
        .child(div("motion-rail motion-rail-sm").child(span("motion-dot")))
        .finish()
}

const Z_ICON_ABOVE: &str = "<svg width=\"14\" height=\"14\" viewBox=\"0 0 16 16\" fill=\"none\" aria-hidden=\"true\">\
<path d=\"M8 2.2 14 5.5 8 8.8 2 5.5 8 2.2Z\" fill=\"var(--accent)\" fill-opacity=\"0.28\" stroke=\"var(--accent)\" stroke-width=\"1.2\" stroke-linejoin=\"round\"/>\
<path d=\"M2.5 8.6 8 11.6 13.5 8.6\" stroke=\"currentColor\" stroke-opacity=\"0.55\" stroke-width=\"1.2\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>\
<path d=\"M2.5 11.4 8 14.3 13.5 11.4\" stroke=\"currentColor\" stroke-opacity=\"0.35\" stroke-width=\"1.2\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>\
</svg>";
const Z_ICON_BELOW: &str = "<svg width=\"14\" height=\"14\" viewBox=\"0 0 16 16\" fill=\"none\" aria-hidden=\"true\">\
<path d=\"M8 2.2 14 5.5 8 8.8 2 5.5 8 2.2Z\" fill=\"currentColor\" fill-opacity=\"0.28\" stroke=\"currentColor\" stroke-width=\"1.2\" stroke-linejoin=\"round\"/>\
<path d=\"M2.5 8.6 8 11.6 13.5 8.6\" stroke=\"currentColor\" stroke-opacity=\"0.55\" stroke-width=\"1.2\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>\
<path d=\"M2.5 11.4 8 14.3 13.5 11.4\" stroke=\"var(--accent)\" stroke-opacity=\"1\" stroke-width=\"1.2\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>\
</svg>";

fn row_number(value: f64, kind: NumberKind, label: &str) -> Markup {
    if !value.is_finite() {
        return text_pill(label);
    }
    match kind {
        NumberKind::LineHeight => {
            // Map line-height ratio (typically 1.0..2.2) to a clear visual bar gap (2px..7px)
            let gap = ((value - 0.9) * 4.5).clamp(1.5, 7.5);
            let line = |width: f64| {
                el("span").style(&Style::new().set(Prop::Width, &CssValue::percent(width)))
            };
            div("lh-preview")
                .style(&Style::new().set(Prop::Gap, &CssValue::px_fixed(gap, 1)))
                .attr("title", &format!("Line height {label}"))
                .child(line(78.0))
                .child(line(100.0))
                .child(line(62.0))
                .finish()
        }
        NumberKind::Opacity | NumberKind::OpacityPercent => div("mini-swatch")
            .attr("title", &format!("Opacity {label}"))
            .child(
                el("span").style(
                    &Style::new()
                        .set(Prop::Background, &CssValue::keyword(Keyword::Accent))
                        .set(
                            Prop::Opacity,
                            &CssValue::number_fixed(opacity_alpha(kind, value), 3),
                        ),
                ),
            )
            .finish(),
        NumberKind::FontWeight => span("typo-row")
            .child(
                span("typo-specimen")
                    .style(
                        &Style::new()
                            .set(Prop::FontWeight, &CssValue::number_fixed(value, 0))
                            .set(Prop::FontSize, &CssValue::px_fixed(15.0, 0)),
                    )
                    .attr("title", &format!("Font weight {label}"))
                    .text("Aa"),
            )
            .finish(),
        // The accent diamond marks where the layer sits: on top, or under the page for
        // negative values.
        NumberKind::ZIndex => div("z-preview")
            .attr("title", &format!("z-index {label}"))
            .child(Markup::static_svg(if value < 0.0 {
                Z_ICON_BELOW
            } else {
                Z_ICON_ABOVE
            }))
            .child(el("span").text(label))
            .finish(),
        NumberKind::Plain => text_pill(label),
    }
}

fn row_dimension(px: f64, kind: DimensionKind, label: &str) -> Markup {
    // Only finite numbers derived from the typed value ever reach a `style` attribute here;
    // the CSS value is used for titles only.
    let finite_px = Some(px).filter(|px| px.is_finite());
    match kind {
        DimensionKind::Blur => {
            let blur = (finite_px.unwrap_or(0.0) * ROW_BLUR_SCALE).clamp(0.0, ROW_BLUR_MAX_PX);
            div("blur-stage")
                .style(&Style::new().set(Prop::Blur, &CssValue::px_fixed(blur, 1)))
                .attr("title", &format!("Blur {label} (scaled preview)"))
                .child(div("blur-pane"))
                .finish()
        }
        DimensionKind::Radius => {
            let radius = finite_px.unwrap_or(0.0).clamp(0.0, RADIUS_MAX_PX);
            div("radius-preview")
                .style(&Style::new().set(Prop::BorderRadius, &CssValue::px_fixed(radius, 1)))
                .attr("title", &format!("Radius {label}"))
                .finish()
        }
        DimensionKind::FontSize => finite_px.filter(|px| *px > 0.0).map_or_else(
            || text_pill(label),
            |px| {
                span("typo-row")
                    .attr("title", &format!("Font size {label}"))
                    .child(
                        span("typo-specimen")
                            .style(&Style::new().set(
                                Prop::FontSize,
                                &CssValue::px_fixed(px.clamp(8.0, ROW_FONT_MAX_PX), 1),
                            ))
                            .text("Aa"),
                    )
                    .child(overflow_mark(px > ROW_FONT_MAX_PX))
                    .finish()
            },
        ),
        DimensionKind::LetterSpacing => finite_px.map_or_else(
            || text_pill(label),
            |px| {
                span("ls-specimen")
                    .style(&Style::new().set(
                        Prop::LetterSpacing,
                        &CssValue::px_fixed(px.clamp(-3.0, 10.0), 2),
                    ))
                    .attr("title", &format!("Letter spacing {label}"))
                    .text("Abc")
                    .finish()
            },
        ),
        DimensionKind::BorderWidth => finite_px.filter(|px| *px >= 0.0).map_or_else(
            || text_pill(label),
            |px| {
                let title = format!("Stroke width {label}");
                if px == 0.0 {
                    return div("bw-preview is-zero")
                        .attr("title", &title)
                        .child(el("span"))
                        .finish();
                }
                div("bw-preview")
                    .attr("title", &title)
                    .child(el("span").style(&Style::new().set(
                        Prop::Height,
                        &CssValue::px_fixed(px.clamp(0.5, ROW_STROKE_MAX_PX), 1),
                    )))
                    .child(overflow_mark(px > ROW_STROKE_MAX_PX))
                    .finish()
            },
        ),
        DimensionKind::Breakpoint => {
            finite_px.filter(|px| *px >= 0.0).map_or_else(
                || text_pill(label),
                |px| {
                    let pct = (px / BREAKPOINT_REFERENCE_PX * 100.0).clamp(0.0, 100.0);
                    div("bp-preview")
                        .attr(
                            "title",
                            &format!("{label} of a {BREAKPOINT_REFERENCE_PX:.0}px viewport"),
                        )
                        .child(div("bp-track").child(el("span").style(
                            &Style::new().set(Prop::Width, &CssValue::percent_fixed(pct, 1)),
                        )))
                        .child(overflow_mark(px > BREAKPOINT_REFERENCE_PX))
                        .finish()
                },
            )
        }
        DimensionKind::Bar => finite_px.map_or_else(|| text_pill(label), row_bar),
    }
}

/// Plain length bar at true scale. Zero is an empty tick, negative values are hatched, and
/// values past [`ROW_BAR_MAX_PX`] fade out with an overflow marker instead of all looking
/// like the maximum.
fn row_bar(px: f64) -> Markup {
    if px == 0.0 {
        return div("dim-ruler").child(div("dim-bar is-zero")).finish();
    }
    let magnitude = px.abs();
    let capped = magnitude > ROW_BAR_MAX_PX;
    let mut class = String::from("dim-bar");
    if px < 0.0 {
        class.push_str(" is-negative");
    }
    if capped {
        class.push_str(" is-capped");
    }
    div("dim-ruler")
        .child(div(&class).style(&Style::new().set(
            Prop::Width,
            &CssValue::px_fixed(magnitude.clamp(2.0, ROW_BAR_MAX_PX), 0),
        )))
        .child(overflow_mark(capped))
        .finish()
}

// ── Inspector ───────────────────────────────────────────────────────────────────────────

/// Largest blur the inspector stage applies.
const INSPECTOR_BLUR_MAX_PX: f64 = 400.0;
/// Radius from which the inspector sample reads as a pill.
const INSPECTOR_PILL_PX: f64 = 48.0;
/// Largest font size the inspector draws a `fontSize` dimension at.
const INSPECTOR_FONT_MAX_PX: f64 = 72.0;
/// Thickest stroke-width line in the inspector.
const INSPECTOR_STROKE_MAX_PX: f64 = 48.0;
/// Widest border drawn in the inspector.
const INSPECTOR_BORDER_MAX_PX: f64 = 32.0;
/// Longest plain dimension bar in the inspector.
const INSPECTOR_BAR_MAX_PX: f64 = 220.0;

fn card() -> El {
    div("inspector-preview-card")
}

/// A card with one centred stage: the drawing and a note under it.
fn staged(stage_style: &Style, body: impl Into<Markup>, note: &str) -> Markup {
    card()
        .child(
            div("inspector-preview-stage")
                .style(stage_style)
                .child(body)
                .child(div("preview-note").text(note)),
        )
        .finish()
}

fn stretch() -> Style {
    Style::new().set(Prop::AlignItems, &CssValue::keyword(Keyword::Stretch))
}

fn flex_start() -> Style {
    Style::new().set(Prop::AlignItems, &CssValue::keyword(Keyword::FlexStart))
}

/// Text-only card for values that cannot be drawn.
fn text_card(label: &str) -> Markup {
    card()
        .child(div("inspector-preview-stage").child(el("code").class("preview-code").text(label)))
        .finish()
}

/// ` · drawn at 48px` when the drawing is not at the real value.
fn drawn_at(shown: f64, real: f64) -> String {
    if (shown - real).abs() > 0.0 {
        format!(" · drawn at {shown}px")
    } else {
        String::new()
    }
}

fn fmt_ms(ms: f64) -> String {
    let trim = |text: String| {
        let text = text.trim_end_matches('0').trim_end_matches('.');
        if text == "-0" {
            "0".to_owned()
        } else {
            text.to_owned()
        }
    };
    if ms >= 1000.0 {
        format!("{}s", trim(fixed_half_up(ms / 1000.0, 2)))
    } else {
        format!("{}ms", trim(fixed_half_up(ms, 1)))
    }
}

/// `value` with `decimals` decimals, an exact half rounding up (`1.25` is `1.3`), where
/// `{:.1}` rounds it to even (`1.2`).
fn fixed_half_up(value: f64, decimals: usize) -> String {
    let rounded = format!("{value:.decimals$}");
    // The exact decimal expansion shows whether the value is a tie.
    let exact = format!("{value:.40}");
    let Some((whole, fraction)) = exact.split_once('.') else {
        return rounded;
    };
    let (kept, rest) = fraction.split_at(decimals);
    let tie = rest.starts_with('5') && rest[1..].bytes().all(|digit| digit == b'0');
    let Ok(digits) = format!("{whole}{kept}").parse::<u128>() else {
        return rounded;
    };
    if !tie || value < 0.0 {
        return rounded;
    }
    let digits = format!("{:0width$}", digits + 1, width = decimals + 1);
    let (whole, kept) = digits.split_at(digits.len() - decimals);
    if kept.is_empty() {
        whole.to_owned()
    } else {
        format!("{whole}.{kept}")
    }
}

fn contrast_badge(ratio: Option<f64>) -> Option<El> {
    let ratio = ratio?;
    Some(if ratio >= 7.0 {
        span("badge badge-pass").text("AAA")
    } else if ratio >= 4.5 {
        span("badge badge-pass").text("AA")
    } else if ratio >= 3.0 {
        span("badge badge-dep")
            .attr("title", "Passes WCAG AA for large text only (3:1)")
            .text("AA Large")
    } else {
        span("badge badge-fail").text("Fail")
    })
}

fn contrast_cell(surface: &str, dot: Keyword, ratio: Option<f64>) -> El {
    div("contrast-cell")
        .child(
            div("contrast-head")
                .child(
                    span("contrast-surf")
                        .child(
                            span("surf-dot").style(
                                &Style::new().set(Prop::Background, &CssValue::keyword(dot)),
                            ),
                        )
                        .text(surface),
                )
                .child(contrast_badge(ratio)),
        )
        .child(
            div("contrast-ratio")
                .text(&ratio.map_or_else(|| "—".to_owned(), |r| format!("{r:.2}:1"))),
        )
}

fn swatch(style: &Style) -> El {
    div("inspector-swatch").child(el("div").style(style))
}

fn inspector(preview: &Preview, shown: Shown<'_>) -> Markup {
    let label = shown.label;
    match preview {
        Preview::Text => text_card(label),
        Preview::Color {
            fill,
            contrast_white,
            contrast_black,
        } => card()
            .child(swatch(&Style::new().set(Prop::Background, fill)))
            .child(
                div("contrast-grid")
                    .child(contrast_cell("Light", Keyword::White, *contrast_white))
                    .child(contrast_cell("Dark", Keyword::Black, *contrast_black)),
            )
            .finish(),
        Preview::Gradient { fill } => card()
            .child(swatch(&Style::new().set(Prop::Background, fill)))
            .child(div("preview-note preview-note-pad").text(label))
            .finish(),
        Preview::Shadow { shadow } => inspector_shadow(shadow),
        Preview::Border {
            width_px,
            style,
            color,
            note,
        } => inspector_border(*width_px, *style, color, note.as_deref()),
        Preview::Stroke { style, note } => staged(
            &Style::new(),
            div("stroke-preview stroke-preview-lg").child(
                el("span")
                    .style(&Style::new().set(Prop::BorderTopStyle, &CssValue::stroke(*style))),
            ),
            &format!(
                "border-style: {label}{}",
                note.as_deref()
                    .map_or_else(String::new, |note| format!(" · {note}"))
            ),
        ),
        Preview::Typography(specimen) => staged(
            &stretch(),
            div("typo-sample")
                .style(&specimen.style())
                .text("The quick brown fox jumps over the lazy dog 0123456789"),
            &specimen.meta(),
        ),
        Preview::FontFamily { families } => {
            inspector_fox(Style::new().set(Prop::FontFamily, families), None)
        }
        Preview::FontWeight { weight } => inspector_fox(
            Style::new().set(Prop::FontWeight, &CssValue::weight(*weight)),
            None,
        ),
        Preview::Duration { ms } => inspector_motion(&Motion::Duration(*ms), label),
        Preview::Curve { curve } => inspector_motion(&Motion::Curve(curve), label),
        Preview::Transition {
            duration_ms,
            delay_ms,
            curve,
        } => inspector_motion(&Motion::Transition(*duration_ms, *delay_ms, curve), label),
        Preview::Number { value, role } => inspector_number(*value, NumberKind::of(*role), shown),
        Preview::Dimension { px, role } => {
            inspector_dimension(*px, DimensionKind::of(*role), label)
        }
    }
}

fn inspector_shadow(shadow: &CssValue) -> Markup {
    let surface = |class: &str, caption: &str| {
        div(class)
            .child(div("shadow-card").style(&Style::new().set(Prop::BoxShadow, shadow)))
            .child(el("span").text(caption))
    };
    card()
        .child(
            div("shadow-surfaces")
                .child(surface("shadow-surface shadow-surface-light", "on light"))
                .child(surface("shadow-surface shadow-surface-dark", "on dark")),
        )
        .finish()
}

fn inspector_border(
    width_px: f64,
    style: StrokeStyleKeyword,
    color: &CssValue,
    note: Option<&str>,
) -> Markup {
    let width = width_px.clamp(0.0, INSPECTOR_BORDER_MAX_PX);
    let scaled = drawn_at(width, width_px);
    let part = |name: &str, value: &str| {
        el("span")
            .text(&format!("{name} "))
            .child(el("b").text(value))
    };
    let mut out = card()
        .child(div("border-stage border-stage-lg").child(
            div("border-preview border-preview-lg").style(&Style::new().set(
                Prop::Border,
                &CssValue::border(&CssValue::px(width), style, color),
            )),
        ))
        .child(
            div("preview-parts")
                .child(part("width", &format!("{width_px}px")))
                .child(part("style", &style.to_string()))
                .child(part("color", color.as_str())),
        );
    if note.is_some() || !scaled.is_empty() {
        out = out.child(
            div("preview-note preview-note-pad").text(&format!("{}{scaled}", note.unwrap_or(""))),
        );
    }
    out.finish()
}

/// One line of sample text in the given font, with an optional note.
fn inspector_fox(style: Style, note: Option<&str>) -> Markup {
    let sample = el("div")
        .style(&style.set(Prop::FontSize, &CssValue::px_fixed(20.0, 0)))
        .text("The quick brown fox 0123");
    let mut stage = div("inspector-preview-stage")
        .style(&flex_start())
        .child(sample);
    if let Some(note) = note {
        stage = stage.child(div("preview-note").text(note));
    }
    card().child(stage).finish()
}

fn inspector_dimension(px: f64, kind: DimensionKind, label: &str) -> Markup {
    let plain = Style::new();
    match kind {
        DimensionKind::Blur => {
            let blur = if px.is_finite() {
                px.clamp(0.0, INSPECTOR_BLUR_MAX_PX)
            } else {
                0.0
            };
            return card()
                .child(
                    div("blur-stage blur-stage-lg")
                        .style(&Style::new().set(Prop::Blur, &CssValue::px(blur)))
                        .child(div("blur-pane")),
                )
                .child(
                    div("preview-caption")
                        .child(el("span").text("sharp"))
                        .child(el("span").text(&format!("blur({label})"))),
                )
                .finish();
        }
        DimensionKind::Radius => {
            let radius = if px.is_finite() {
                px.clamp(0.0, RADIUS_MAX_PX)
            } else {
                0.0
            };
            let shape = if radius >= INSPECTOR_PILL_PX {
                " (pill)"
            } else {
                ""
            };
            return staged(
                &plain,
                div("radius-preview radius-preview-lg")
                    .style(&Style::new().set(Prop::BorderRadius, &CssValue::px(radius))),
                &format!("border-radius: {label}{shape}"),
            );
        }
        _ => {}
    }
    if !px.is_finite() {
        return text_card(label);
    }
    match kind {
        DimensionKind::FontSize if px > 0.0 => {
            let shown = px.clamp(8.0, INSPECTOR_FONT_MAX_PX);
            staged(
                &plain,
                div("fs-sample")
                    .style(&Style::new().set(Prop::FontSize, &CssValue::px(shown)))
                    .text("Aa"),
                &format!("font-size: {label}{}", drawn_at(shown, px)),
            )
        }
        DimensionKind::LetterSpacing => {
            let spacing = px.clamp(-8.0, 40.0);
            let mut body = Markup::from(
                div("ls-sample")
                    .style(&Style::new().set(Prop::LetterSpacing, &CssValue::px(spacing)))
                    .text("Letter spacing"),
            );
            body.push(div("ls-sample ls-ref").text("Letter spacing"));
            staged(
                &plain,
                body,
                &format!(
                    "letter-spacing: {label}{} · muted line = 0",
                    drawn_at(spacing, px)
                ),
            )
        }
        DimensionKind::BorderWidth if px >= 0.0 => {
            let height = px.clamp(0.0, INSPECTOR_STROKE_MAX_PX);
            let line = if px == 0.0 {
                div("bw-preview bw-preview-lg is-zero").child(el("span"))
            } else {
                div("bw-preview bw-preview-lg")
                    .child(el("span").style(&Style::new().set(Prop::Height, &CssValue::px(height))))
            };
            staged(
                &plain,
                line,
                &format!("stroke width: {label}{}", drawn_at(height, px)),
            )
        }
        DimensionKind::Breakpoint if px >= 0.0 => inspector_breakpoint(px, label),
        _ => inspector_bar(px, label),
    }
}

fn inspector_breakpoint(px: f64, label: &str) -> Markup {
    let pct = (px / BREAKPOINT_REFERENCE_PX * 100.0).clamp(0.0, 100.0);
    let over = if px > BREAKPOINT_REFERENCE_PX {
        " · wider than the 1920px reference"
    } else {
        ""
    };
    let tick = |text: &str| el("span").text(text);
    staged(
        &Style::new(),
        div("bp-preview bp-preview-lg")
            .child(
                div("bp-track").child(
                    el("span").style(&Style::new().set(Prop::Width, &CssValue::percent(pct))),
                ),
            )
            .child(
                div("bp-ticks")
                    .child(tick("0"))
                    .child(tick("640"))
                    .child(tick("1280"))
                    .child(tick("1920px")),
            ),
        &format!("viewport width: {label}{over}"),
    )
}

/// Plain length bar: zero is an empty tick, negative values are hatched, and values past
/// [`INSPECTOR_BAR_MAX_PX`] say where the bar stops.
fn inspector_bar(px: f64, label: &str) -> Markup {
    let magnitude = px.abs();
    let capped = magnitude > INSPECTOR_BAR_MAX_PX;
    let mut class = String::from("dim-bar dim-bar-lg");
    let mut notes = vec![label.to_owned()];
    if px == 0.0 {
        class.push_str(" is-zero");
    }
    if px < 0.0 {
        class.push_str(" is-negative");
        notes.push("negative".to_owned());
    }
    if capped {
        class.push_str(" is-capped");
        notes.push(format!("bar stops at {INSPECTOR_BAR_MAX_PX}px"));
    }
    let width = if px == 0.0 {
        Style::new()
    } else {
        Style::new().set(
            Prop::Width,
            &CssValue::px(magnitude.clamp(2.0, INSPECTOR_BAR_MAX_PX)),
        )
    };
    staged(
        &Style::new(),
        div("dim-ruler")
            .child(div(&class).style(&width))
            .child(capped.then(|| span("dim-over").attr("aria-hidden", "true").text("+"))),
        &notes.join(" · "),
    )
}

fn inspector_number(value: f64, kind: NumberKind, shown: Shown<'_>) -> Markup {
    let label = shown.label;
    if value.is_finite() {
        match kind {
            NumberKind::LineHeight => {
                return staged(
                    &stretch(),
                    div("lh-specimen-box").child(
                        el("p")
                            .style(&Style::new().set(Prop::LineHeight, &CssValue::number(value)))
                            .text(
                                "Design tokens align spacing, rhythm, and typographic cadence \
                                 across every platform.",
                            ),
                    ),
                    &format!("line-height: {label}"),
                );
            }
            NumberKind::Opacity | NumberKind::OpacityPercent => {
                let alpha = opacity_alpha(kind, value);
                return card()
                    .child(swatch(
                        &Style::new()
                            .set(Prop::Background, &CssValue::keyword(Keyword::Accent))
                            .set(Prop::Opacity, &CssValue::number(alpha)),
                    ))
                    .child(
                        div("preview-note preview-note-pad")
                            .text(&format!("{}% opacity ({label})", (alpha * 100.0).round())),
                    )
                    .finish();
            }
            NumberKind::FontWeight => {
                return inspector_fox(
                    Style::new().set(
                        Prop::FontWeight,
                        &CssValue::number(value.round().clamp(1.0, 1000.0)),
                    ),
                    Some(&format!("font-weight: {label}")),
                );
            }
            NumberKind::ZIndex => return inspector_z_index(value, shown),
            NumberKind::Plain => {}
        }
    }
    staged(
        &Style::new(),
        div("num-hero").text(label),
        "unitless number",
    )
}

/// Ranks the token among every z-index token of its context.
fn inspector_z_index(value: f64, shown: Shown<'_>) -> Markup {
    let all = &shown.stack.0;
    let index = all
        .iter()
        .position(|layer| layer.path == shown.path)
        .unwrap_or(0);
    let start = index
        .saturating_sub(3)
        .min(all.len().saturating_sub(Z_WINDOW));
    let end = (start + Z_WINDOW).min(all.len());
    let more = |count: usize, side: &str| {
        (count > 0).then(|| div("z-more").text(&format!("+{count} {side}")))
    };
    let mut list = div("z-list").child(more(start, "above"));
    for layer in &all[start..end] {
        let mut class = String::from("z-item");
        if layer.path == shown.path {
            class.push_str(" current");
        }
        if layer.value < 0.0 {
            class.push_str(" below");
        }
        list = list.child(
            div(&class)
                .child(span("z-item-name").text(&layer.path))
                .child(el("span").text(&layer.label)),
        );
    }
    list = list.child(more(all.len() - end, "below"));
    staged(
        &stretch(),
        list,
        &format!(
            "z-index: {} · {} of {} from the top{}",
            shown.label,
            index + 1,
            all.len(),
            if value < 0.0 {
                " · behind the page"
            } else {
                ""
            }
        ),
    )
}

enum Motion<'a> {
    Duration(f64),
    Curve(&'a Curve),
    /// Duration, delay, curve.
    Transition(f64, f64, &'a Curve),
}

/// The animated stage. The page script plays it from the `--motion-*` properties set here.
fn inspector_motion(motion: &Motion<'_>, label: &str) -> Markup {
    let (kind, real_ms, delay_ms, curve) = match motion {
        Motion::Duration(ms) => ("duration", Some(ms.max(0.0)), 0.0, None),
        Motion::Curve(curve) => ("cubicBezier", None, 0.0, Some(*curve)),
        Motion::Transition(ms, delay, curve) => (
            "transition",
            Some(ms.max(0.0)),
            delay.max(0.0),
            Some(*curve),
        ),
    };
    let duration_ms = real_ms.unwrap_or(BEZIER_DEMO_MS).max(1.0);
    let duration_label = real_ms.map_or_else(|| format!("demo {BEZIER_DEMO_MS}ms"), fmt_ms);
    let linear = CssValue::keyword(Keyword::Linear);
    let ease = curve.map_or(&linear, |curve| &curve.css);
    let lane_head = |left: &str, right: &str| {
        div("motion-lane-head")
            .child(el("span").text(left))
            .child(el("span").text(right))
    };

    let mut lanes = div("motion-lanes")
        .attr("id", "insp-motion-lanes")
        .attr("title", "Click to replay animation")
        .child(
            div("motion-lane")
                .child(lane_head(
                    "Token preview",
                    curve.map_or(duration_label.as_str(), |curve| curve.css.as_str()),
                ))
                .child(
                    div("motion-stage-track")
                        .attr("id", "insp-motion-track")
                        .child(span("motion-live-fill").attr("id", "insp-motion-fill"))
                        .child(span("motion-live-dot").attr("id", "insp-motion-dot")),
                ),
        );
    if curve.is_some() {
        lanes = lanes.child(
            div("motion-lane")
                .child(lane_head("Linear reference", &duration_label))
                .child(
                    div("motion-stage-track motion-stage-track-ghost")
                        .child(span("motion-ghost-dot").attr("id", "insp-motion-ghost")),
                ),
        );
    }

    let mut stage = div("motion-stage")
        .attr("id", "insp-motion-stage")
        .attr("data-motion-kind", kind)
        .style(&motion_vars(
            &CssValue::ms(duration_ms),
            &CssValue::ms(delay_ms),
            ease,
        ));
    if let Some(curve) = curve {
        stage = stage.child(div("inspector-curve-wrap").child(bezier_svg(curve.points)));
    }
    stage = stage.child(lanes);
    stage = stage.child(motion_facts(motion, &duration_label, duration_ms, delay_ms));
    stage = stage.child(
        div("motion-controls")
            .child(span("motion-spec").text(label))
            .child(
                el("button")
                    .attr("type", "button")
                    .class("replay-btn")
                    .attr("id", "insp-motion-replay")
                    .text("▶ Replay"),
            ),
    );
    card().child(stage).finish()
}

/// What a motion preview says under its lanes: a transition's duration and delay (to
/// scale when there is a delay), or where a duration sits on the log scale.
fn motion_facts(
    motion: &Motion<'_>,
    duration_label: &str,
    duration_ms: f64,
    delay_ms: f64,
) -> Markup {
    match motion {
        Motion::Transition(..) => {
            let fact = |name: &str, value: &str| {
                el("span")
                    .text(&format!("{name} "))
                    .child(el("b").text(value))
            };
            let mut facts = Markup::from(
                div("motion-meta")
                    .child(fact("duration", duration_label))
                    .child(fact("delay", &fmt_ms(delay_ms))),
            );
            if delay_ms > 0.0 {
                let part = |class: &str, grow: f64| {
                    span(class).style(&Style::new().set(Prop::FlexGrow, &CssValue::number(grow)))
                };
                facts.push(
                    div("motion-timeline")
                        .attr("title", "Delay, then duration, to scale")
                        .child(part("motion-timeline-delay", delay_ms))
                        .child(part("motion-timeline-run", duration_ms)),
                );
            }
            facts
        }
        Motion::Duration(ms) => {
            let tick = |text: &str| el("span").text(text);
            Markup::from(
                div("dur-scale")
                    .attr("title", "Logarithmic scale")
                    .child(
                        div("dur-scale-track").child(el("span").style(&Style::new().set(
                            Prop::Width,
                            &CssValue::percent(duration_scale_pct(*ms).clamp(0.0, 100.0)),
                        ))),
                    )
                    .child(
                        div("dur-scale-ticks")
                            .child(tick("10ms"))
                            .child(tick("100ms"))
                            .child(tick("1s"))
                            .child(tick("10s")),
                    ),
            )
        }
        Motion::Curve(_) => Markup::default(),
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use kento_core::TokenPath;
    use std::collections::BTreeMap;

    /// Resolves a DTCG document leniently, as `kento build --lenient` does.
    pub(in crate::docs) fn resolve(json: &str) -> BTreeMap<TokenPath, ResolvedToken> {
        let parsed = kento_parser::parse_str(json, None);
        kento_resolver::resolve_graph(&parsed.graph, false).tokens
    }

    /// The resolved token `t` of `{"t": {"$type": ..., "$value": ...}}`.
    fn token(token_type: &str, value: &str) -> ResolvedToken {
        let json = format!(r#"{{"t":{{"$type":"{token_type}","$value":{value}}}}}"#);
        resolve(&json)
            .into_values()
            .next()
            .expect("one resolved token")
    }

    /// The role the resolver gives a token of `token_type` at `path`.
    fn role_at(path: &str, token_type: TokenType, number: Option<f64>) -> TokenRole {
        let facts = kento_core::role::RoleFacts {
            path,
            token_type: Some(token_type),
            extensions: &BTreeMap::new(),
            number,
        };
        kento_core::role::classify(&facts, None).0
    }

    fn dimension_kind(path: &str) -> DimensionKind {
        DimensionKind::of(role_at(path, TokenType::Dimension, None))
    }

    fn number_kind(path: &str, value: f64) -> NumberKind {
        NumberKind::of(role_at(path, TokenType::Number, Some(value)))
    }

    fn draw(preview: &Preview, size: Size, path: &str, label: &str, stack: &ZStack) -> String {
        layout(preview, size, Shown { path, label, stack }).into_string()
    }

    fn row_of(preview: &Preview, label: &str) -> String {
        draw(preview, Size::Row, "probe.token", label, &ZStack::default())
    }

    fn inspector_of(preview: &Preview, label: &str) -> String {
        draw(
            preview,
            Size::Inspector,
            "probe.token",
            label,
            &ZStack::default(),
        )
    }

    fn dimension(path: &str, px: f64) -> Preview {
        Preview::Dimension {
            px,
            role: role_at(path, TokenType::Dimension, None),
        }
    }

    fn dimension_row(path: &str, label: &str, px: f64) -> String {
        row_of(&dimension(path, px), label)
    }

    fn dimension_card(path: &str, label: &str, px: f64) -> String {
        inspector_of(&dimension(path, px), label)
    }

    #[test]
    fn classifies_blur_paths_by_segment() {
        for path in [
            "blur.frosted",
            "effect.blur.sm",
            "effect.backdrop-blur.lg",
            "backdropBlur.md",
            "backdrop_blur.md",
            "Blur.lg",
        ] {
            assert_eq!(dimension_kind(path), DimensionKind::Blur, "{path}");
        }
    }

    #[test]
    fn classifies_radius_paths_by_segment() {
        for path in [
            "radius.md",
            "radii.full",
            "rounded.lg",
            "shape.corner.large",
            "border.radius.sm",
            "border-radius.sm",
            "borderRadius.sm",
            "button.cornerRadius",
        ] {
            assert_eq!(dimension_kind(path), DimensionKind::Radius, "{path}");
        }
    }

    #[test]
    fn keeps_other_dimensions_plain() {
        for path in [
            "space.4",
            "size.icon.md",
            "size.container.xl",
            "color.blurple.size",
            "radiused.md",
            "blurry.md",
            "font.family.rounded-sans",
            "trackingId.width",
            "screenshot.size",
            "spacing.fontsizer",
        ] {
            assert_eq!(dimension_kind(path), DimensionKind::Bar, "{path}");
        }
    }

    #[test]
    fn blur_inline_preview_scales_the_effect() {
        let frosted = dimension_row("blur.frosted", "32px", 32.0);
        assert!(frosted.contains("class=\"blur-stage\""), "{frosted}");
        assert!(frosted.contains("style=\"--blur:9.6px\""), "{frosted}");
        assert!(frosted.contains("class=\"blur-pane\""), "{frosted}");
        assert!(!frosted.contains("dim-bar"), "{frosted}");

        let soft = dimension_row("blur.soft", "2px", 2.0);
        assert!(soft.contains("style=\"--blur:0.6px\""), "{soft}");

        let huge = dimension_row("blur.max", "400px", 400.0);
        assert!(huge.contains("style=\"--blur:12.0px\""), "{huge}");

        // The inspector applies the real radius, up to its own limit.
        let card = dimension_card("blur.frosted", "32px", 32.0);
        assert!(card.contains("blur-stage blur-stage-lg"), "{card}");
        assert!(card.contains("style=\"--blur:32px\""), "{card}");
        assert!(card.contains("<span>blur(32px)</span>"), "{card}");
        let card = dimension_card("blur.absurd", "900px", 900.0);
        assert!(card.contains("style=\"--blur:400px\""), "{card}");
    }

    #[test]
    fn radius_inline_preview_uses_real_border_radius() {
        let md = dimension_row("radius.md", "8px", 8.0);
        assert!(md.contains("class=\"radius-preview\""), "{md}");
        assert!(md.contains("style=\"border-radius:8.0px\""), "{md}");
        assert!(!md.contains("dim-bar"), "{md}");

        let full = dimension_row("radius.full", "9999px", 9999.0);
        assert!(full.contains("style=\"border-radius:9999.0px\""), "{full}");

        let absurd = dimension_row("radius.absurd", "1e9px", 1e9);
        assert!(
            absurd.contains("style=\"border-radius:9999.0px\""),
            "{absurd}"
        );

        let card = dimension_card("radius.md", "8px", 8.0);
        assert!(card.contains("style=\"border-radius:8px\""), "{card}");
        assert!(card.contains(">border-radius: 8px</div>"), "{card}");
        let card = dimension_card("radius.full", "9999px", 9999.0);
        assert!(
            card.contains(">border-radius: 9999px (pill)</div>"),
            "{card}"
        );
    }

    #[test]
    fn plain_dimension_inline_preview_keeps_the_bar() {
        assert_eq!(
            dimension_row("space.4", "16px", 16.0),
            "<div class=\"dim-ruler\"><div class=\"dim-bar\" style=\"width:16px\"></div></div>"
        );
    }

    #[test]
    fn classifies_typographic_stroke_and_breakpoint_dimensions() {
        use DimensionKind::{Blur, BorderWidth, Breakpoint, FontSize, LetterSpacing, Radius};
        for (path, kind) in [
            ("font.size.xs", FontSize),
            ("fontSize.lg", FontSize),
            ("typography.font-size.body", FontSize),
            // `rounded-sans` is a size name here, not a radius.
            ("font.size.rounded-sans", FontSize),
            ("font.letterSpacing.tight", LetterSpacing),
            ("letter-spacing.wide", LetterSpacing),
            ("text.tracking.caps", LetterSpacing),
            ("borderWidth.thin", BorderWidth),
            ("border.width.md", BorderWidth),
            ("button.stroke-width", BorderWidth),
            ("breakpoint.md", Breakpoint),
            ("screens.lg", Breakpoint),
            ("border.radius.sm", Radius),
            ("font.size.blur", Blur),
        ] {
            assert_eq!(dimension_kind(path), kind, "{path}");
        }
    }

    #[test]
    fn purpose_dimension_previews_replace_the_width_bar() {
        let size = dimension_row("font.size.display", "48px", 48.0);
        assert!(size.contains("style=\"font-size:22.0px\""), "{size}");
        assert!(size.contains("dim-over"), "{size}");
        assert!(!size.contains("dim-bar"), "{size}");

        let tight = dimension_row("font.letterSpacing.tight", "-0.5px", -0.5);
        assert!(
            tight.contains("style=\"letter-spacing:-0.50px\""),
            "{tight}"
        );

        let thin = dimension_row("borderWidth.thin", "1px", 1.0);
        assert!(thin.contains("class=\"bw-preview\""), "{thin}");
        assert!(thin.contains("style=\"height:1.0px\""), "{thin}");
        let none = dimension_row("borderWidth.none", "0px", 0.0);
        assert!(none.contains("bw-preview is-zero"), "{none}");

        let sm = dimension_row("breakpoint.sm", "640px", 640.0);
        assert!(sm.contains("style=\"width:33.3%\""), "{sm}");
        let xl = dimension_row("breakpoint.xl", "1440px", 1440.0);
        assert!(xl.contains("style=\"width:75.0%\""), "{xl}");
    }

    #[test]
    fn each_size_keeps_its_own_limits() {
        // Font size: 22px in a row, 72px in the inspector, both saying so when capped.
        let card = dimension_card("font.size.display", "48px", 48.0);
        assert!(card.contains("style=\"font-size:48px\""), "{card}");
        assert!(card.contains(">font-size: 48px</div>"), "{card}");
        let card = dimension_card("font.size.poster", "120px", 120.0);
        assert!(card.contains("style=\"font-size:72px\""), "{card}");
        assert!(card.contains("font-size: 120px · drawn at 72px"), "{card}");

        // Letter spacing: -3..10 in a row, -8..40 in the inspector.
        let row = dimension_row("font.letterSpacing.absurd", "60px", 60.0);
        assert!(row.contains("style=\"letter-spacing:10.00px\""), "{row}");
        let card = dimension_card("font.letterSpacing.absurd", "60px", 60.0);
        assert!(card.contains("style=\"letter-spacing:40px\""), "{card}");
        assert!(card.contains("drawn at 40px · muted line = 0"), "{card}");

        // Stroke width: 20px in a row, 48px in the inspector.
        let row = dimension_row("borderWidth.absurd", "60px", 60.0);
        assert!(row.contains("style=\"height:20.0px\""), "{row}");
        assert!(row.contains("dim-over"), "{row}");
        let card = dimension_card("borderWidth.absurd", "60px", 60.0);
        assert!(card.contains("style=\"height:48px\""), "{card}");
        assert!(
            card.contains("stroke width: 60px · drawn at 48px"),
            "{card}"
        );
        let card = dimension_card("borderWidth.none", "0px", 0.0);
        assert!(card.contains("bw-preview bw-preview-lg is-zero"), "{card}");

        // Breakpoints stop at the reference viewport in both.
        let row = dimension_row("breakpoint.huge", "2560px", 2560.0);
        assert!(row.contains("style=\"width:100.0%\""), "{row}");
        assert!(row.contains("dim-over"), "{row}");
        let card = dimension_card("breakpoint.huge", "2560px", 2560.0);
        assert!(card.contains("style=\"width:100%\""), "{card}");
        assert!(card.contains("wider than the 1920px reference"), "{card}");

        // The plain bar: 64px in a row, 220px in the inspector.
        let card = dimension_card("space.huge", "400px", 400.0);
        assert!(card.contains("dim-bar dim-bar-lg is-capped"), "{card}");
        assert!(card.contains("style=\"width:220px\""), "{card}");
        assert!(card.contains(">400px · bar stops at 220px</div>"), "{card}");
        let card = dimension_card("space.16", "64px", 64.0);
        assert!(card.contains("style=\"width:64px\""), "{card}");
        assert!(!card.contains("is-capped"), "{card}");
        let card = dimension_card("space.neg", "-8px", -8.0);
        assert!(card.contains("dim-bar dim-bar-lg is-negative"), "{card}");
        assert!(card.contains(">-8px · negative</div>"), "{card}");
        let card = dimension_card("space.0", "0px", 0.0);
        assert!(card.contains("dim-bar dim-bar-lg is-zero"), "{card}");
        assert!(!card.contains("style="), "{card}");
    }

    #[test]
    fn dimension_bar_distinguishes_zero_negative_and_oversized_values() {
        let zero = dimension_row("space.0", "0px", 0.0);
        assert!(zero.contains("dim-bar is-zero"), "{zero}");
        assert!(!zero.contains("style="), "{zero}");

        let negative = dimension_row("space.neg", "-8px", -8.0);
        assert!(negative.contains("dim-bar is-negative"), "{negative}");
        assert!(negative.contains("style=\"width:8px\""), "{negative}");

        let at_cap = dimension_row("space.16", "64px", 64.0);
        assert!(at_cap.contains("style=\"width:64px\""), "{at_cap}");
        assert!(!at_cap.contains("is-capped"), "{at_cap}");

        let over = dimension_row("space.huge", "400px", 400.0);
        assert!(over.contains("dim-bar is-capped"), "{over}");
        assert!(over.contains("style=\"width:64px\""), "{over}");
        assert!(over.contains("dim-over"), "{over}");

        let sub = dimension_row("space.hair", "0.5px", 0.5);
        assert!(sub.contains("style=\"width:2px\""), "{sub}");
    }

    #[test]
    fn dimensions_follow_the_rem_base() {
        let rem = token("dimension", r#"{"value":1.5,"unit":"rem"}"#);
        assert_eq!(
            prepare(&rem, 16.0),
            Preview::Dimension {
                px: 24.0,
                role: TokenRole::Unknown
            }
        );
        assert_eq!(
            prepare(&rem, 10.0),
            Preview::Dimension {
                px: 15.0,
                role: TokenRole::Unknown
            }
        );
    }

    #[test]
    fn unparsed_dimension_falls_back_to_text() {
        // `em` is not a DTCG unit: lenient builds keep the token without a typed value.
        let tok = token("dimension", r#"{"value":2,"unit":"em"}"#);
        assert!(tok.typed.is_none());
        let preview = prepare(&tok, 16.0);
        assert_eq!(preview, Preview::Text);
        let html = row_of(&preview, "2em");
        assert_eq!(html, "<span class=\"num-pill\" title=\"2em\">2em</span>");
        let card = inspector_of(&preview, "2em");
        assert!(
            card.contains("<code class=\"preview-code\">2em</code>"),
            "{card}"
        );
        assert!(!card.contains("style="), "{card}");
    }

    #[test]
    fn unsafe_values_never_reach_a_style_attribute() {
        let evil = "red;position:fixed;inset:0;background:red";
        for token_type in [
            "color",
            "gradient",
            "shadow",
            "border",
            "strokeStyle",
            "typography",
            "fontWeight",
            "duration",
            "cubicBezier",
            "transition",
            "dimension",
            "number",
        ] {
            // A value that did not parse (lenient mode) has no typed value.
            let tok = token(token_type, &format!("\"{evil}\""));
            let preview = prepare(&tok, 16.0);
            let html = row_of(&preview, evil);
            assert!(!html.contains("style="), "{token_type}: {html}");
            assert!(html.contains("class=\"num-pill\""), "{token_type}: {html}");
            let card = inspector_of(&preview, evil);
            assert!(!card.contains("style="), "{token_type}: {card}");
            assert!(card_fill(&preview).is_none(), "{token_type}");
        }
        // Any string is a valid font family name: it is drawn, as one quoted CSS string.
        let family = prepare(&token("fontFamily", &format!("\"{evil}\"")), 16.0);
        let html = row_of(&family, evil);
        assert!(
            html.contains(&format!(
                "style=\"font-family:&quot;{evil}&quot;;font-size:15px\""
            )),
            "{html}"
        );
        // A token with no `$type` at all.
        let untyped = resolve(&format!(r#"{{"t":{{"$value":"{evil}"}}}}"#))
            .into_values()
            .next()
            .expect("token");
        assert_eq!(prepare(&untyped, 16.0), Preview::Text);
    }

    #[test]
    fn safe_color_and_shadow_values_are_previewed() {
        let color = token(
            "color",
            r##"{"colorSpace":"srgb","components":[0.145,0.388,0.922],"hex":"#2563EB"}"##,
        );
        let html = row_of(&prepare(&color, 16.0), "#2563EB");
        assert!(html.contains("style=\"background:#2563EB\""), "{html}");

        let shadow = token(
            "shadow",
            r#"{"color":{"colorSpace":"srgb","components":[0,0,0],"alpha":0.12},
                "offsetX":{"value":0,"unit":"px"},"offsetY":{"value":2,"unit":"px"},
                "blur":{"value":8,"unit":"px"},"spread":{"value":0,"unit":"px"}}"#,
        );
        let css = crate::format_css_value(&shadow);
        let preview = prepare(&shadow, 16.0);
        let html = row_of(&preview, &css);
        assert!(html.contains("class=\"shadow-stage\""), "{html}");
        // The drawn shadow is exactly what the CSS targets emit.
        assert!(
            html.contains(&format!("style=\"box-shadow:{css}\"")),
            "{html}"
        );
        assert!(html.contains("box-shadow:0px 2px 8px"), "{html}");
        let card = inspector_of(&preview, &css);
        assert_eq!(
            card.matches(&format!("box-shadow:{css}")).count(),
            2,
            "{card}"
        );
    }

    #[test]
    fn a_color_written_as_a_css_string_is_parsed_before_it_is_drawn() {
        // Legacy string colors do not validate; lenient builds keep them untyped.
        let hex = token("color", "\"#16a34a\"");
        assert!(hex.typed.is_none());
        let preview = prepare(&hex, 16.0);
        let html = row_of(&preview, "#16a34a");
        assert!(html.contains("class=\"mini-swatch\""), "{html}");
        assert!(html.contains("style=\"background:"), "{html}");
        // No contrast is claimed for a value that was not validated.
        let card = inspector_of(&preview, "#16a34a");
        assert_eq!(card.matches("contrast-ratio\">—<").count(), 2, "{card}");
        // Anything the color parser does not read is text.
        for text in ["rebeccapurple", "red;position:fixed", "var(--x)"] {
            let tok = token("color", &format!("\"{text}\""));
            assert_eq!(prepare(&tok, 16.0), Preview::Text, "{text}");
        }
    }

    #[test]
    fn border_preview_uses_structured_parts_and_caps_the_width() {
        let thick = token(
            "border",
            r##"{"color":{"colorSpace":"srgb","components":[0.09,0.64,0.29],"hex":"#16a34a"},
                "width":{"value":24,"unit":"px"},"style":"solid"}"##,
        );
        let preview = prepare(&thick, 16.0);
        let html = row_of(&preview, "24px solid #16a34a");
        assert!(html.contains("class=\"border-stage\""), "{html}");
        assert!(
            html.contains("style=\"border:8.0px solid #16a34a\""),
            "{html}"
        );
        assert!(html.contains("dim-over"), "{html}");
        assert!(!html.contains("shadow-preview"), "{html}");
        // The inspector draws up to 32px and names each part.
        let card = inspector_of(&preview, "24px solid #16a34a");
        assert!(
            card.contains("style=\"border:24px solid #16a34a\""),
            "{card}"
        );
        assert!(card.contains("<span>width <b>24px</b></span>"), "{card}");
        assert!(card.contains("<span>style <b>solid</b></span>"), "{card}");
        assert!(card.contains("<span>color <b>#16a34a</b></span>"), "{card}");
        assert!(!card.contains("preview-note"), "{card}");

        let thin = token(
            "border",
            r#"{"color":{"colorSpace":"srgb","components":[1,1,1],"alpha":0.2},
                "width":{"value":1,"unit":"px"},"style":"dashed"}"#,
        );
        let html = row_of(&prepare(&thin, 16.0), "1px dashed");
        assert!(
            html.contains("style=\"border:1.0px dashed color(srgb 1 1 1 / 0.2)\""),
            "{html}"
        );
        assert!(!html.contains("dim-over"), "{html}");

        let huge = token(
            "border",
            r#"{"color":{"colorSpace":"srgb","components":[1,0,0]},
                "width":{"value":48,"unit":"px"},
                "style":{"dashArray":[{"value":8,"unit":"px"},{"value":2,"unit":"px"}],"lineCap":"round"}}"#,
        );
        let card = inspector_of(&prepare(&huge, 16.0), "48px dashed");
        assert!(card.contains("style=\"border:32px dashed "), "{card}");
        assert!(card.contains("<span>width <b>48px</b></span>"), "{card}");
        assert!(
            card.contains("round cap (CSS output falls back to dashed) · drawn at 32px</div>"),
            "{card}"
        );
    }

    #[test]
    fn stroke_style_object_keeps_its_dash_detail() {
        let keyword = serde_json::from_str::<StrokeStyleValue>("\"dotted\"").unwrap();
        assert_eq!(
            stroke_style_parts(&keyword),
            (StrokeStyleKeyword::Dotted, None)
        );

        let object = serde_json::from_str::<StrokeStyleValue>(
            r#"{"dashArray":[{"value":8,"unit":"px"},{"value":2,"unit":"px"}],"lineCap":"round"}"#,
        )
        .unwrap();
        let (style, note) = stroke_style_parts(&object);
        assert_eq!(style, StrokeStyleKeyword::Dashed);
        let note = note.unwrap();
        assert!(note.contains("8px 2px"), "{note}");
        assert!(note.contains("round cap"), "{note}");

        let preview = Preview::Stroke {
            style,
            note: Some(note),
        };
        let row = row_of(&preview, "dashed");
        assert!(row.contains("style=\"border-top-style:dashed\""), "{row}");
        let card = inspector_of(&preview, "dashed");
        assert!(card.contains("stroke-preview stroke-preview-lg"), "{card}");
        assert!(
            card.contains(">border-style: dashed · dashArray 8px 2px · round cap"),
            "{card}"
        );
    }

    #[test]
    fn typography_specimen_keeps_size_leading_and_tracking() {
        let display = serde_json::from_str::<TypographyValue>(
            r#"{"fontFamily":["Georgia","serif"],"fontSize":{"value":56,"unit":"px"},
                "fontWeight":700,"letterSpacing":{"value":-1.4,"unit":"px"},"lineHeight":1.05}"#,
        )
        .unwrap();
        let specimen = Specimen::of(&display, 16.0);
        let card = inspector_of(&Preview::Typography(specimen.clone()), "");
        assert!(
            card.contains(
                "style=\"font-family:&quot;Georgia&quot;, serif;font-weight:700;font-size:56px;line-height:1.05;letter-spacing:-0.025em\""
            ),
            "{card}"
        );
        assert_eq!(specimen.size_label(), "56");
        assert_eq!(
            specimen.meta(),
            "size 56px · line 1.05 · tracking -1.4px · weight 700"
        );
        // The row specimen has a fixed size, with the real one beside it.
        let row = row_of(&Preview::Typography(specimen), "");
        assert!(
            row.contains(
                "style=\"font-family:&quot;Georgia&quot;, serif;font-weight:700;font-size:15px\""
            ),
            "{row}"
        );
        assert!(row.contains("title=\"Font size in px\">56</span>"), "{row}");

        let huge = serde_json::from_str::<TypographyValue>(
            r#"{"fontFamily":"x;color:red","fontSize":{"value":10,"unit":"rem"},
                "fontWeight":"bold","lineHeight":1}"#,
        )
        .unwrap();
        let specimen = Specimen::of(&huge, 16.0);
        let card = inspector_of(&Preview::Typography(specimen.clone()), "");
        assert!(
            card.contains("style=\"font-family:&quot;x;color:red&quot;;"),
            "{card}"
        );
        assert!(card.contains("font-size:64px"), "{card}");
        assert!(
            specimen.meta().ends_with("drawn at 64px"),
            "{}",
            specimen.meta()
        );
        assert_eq!(specimen.size_label(), "160");
        // The size follows the docs target's root font size.
        assert_eq!(Specimen::of(&huge, 10.0).size_label(), "100");
    }

    #[test]
    fn number_kinds_match_whole_words_only() {
        use NumberKind::{FontWeight, LineHeight, Opacity, OpacityPercent, Plain, ZIndex};
        for (path, value, kind) in [
            ("font.lineHeight.body", 1.5, LineHeight),
            ("typography.line-height.tight", 1.2, LineHeight),
            ("font.line.height.tight", 1.2, LineHeight),
            ("text.leading.snug", 1.3, LineHeight),
            ("heading.bodyLineHeight", 1.1, LineHeight),
            ("opacity.disabled", 0.4, Opacity),
            ("button.disabledOpacity", 0.4, Opacity),
            ("overlay.alpha", 0.6, Opacity),
            ("opacity.50", 50.0, OpacityPercent),
            ("opacity.100", 100.0, OpacityPercent),
            ("zIndex.modal", 1400.0, ZIndex),
            ("z-index.toast", 1700.0, ZIndex),
            ("z.dropdown", 1000.0, ZIndex),
            ("font.weight.bold", 700.0, FontWeight),
            ("fontWeight.light", 300.0, FontWeight),
            // Substrings must not match.
            ("heading.misleading-count", 3.0, Plain),
            ("alphabet.ratio", 0.5, Plain),
            ("grid.zebra", 2.0, Plain),
            ("axis.z", 2.0, Plain),
            ("scale.golden", 1.618, Plain),
            // Out-of-range values keep the plain number.
            ("opacity.weird", 250.0, Plain),
            ("overlay.alpha", 50.0, Plain),
            ("font.weight.none", 0.0, Plain),
        ] {
            assert_eq!(number_kind(path, value), kind, "{path} = {value}");
        }
        assert!((opacity_alpha(OpacityPercent, 50.0) - 0.5).abs() < f64::EPSILON);
        assert!((opacity_alpha(Opacity, 0.38) - 0.38).abs() < f64::EPSILON);
    }

    #[test]
    fn number_previews_follow_the_role_at_both_sizes() {
        let number = |path: &str, value: f64| Preview::Number {
            value,
            role: role_at(path, TokenType::Number, Some(value)),
        };
        let row = row_of(&number("font.lineHeight.body", 1.5), "1.5");
        assert!(
            row.contains("class=\"lh-preview\" style=\"gap:2.7px\""),
            "{row}"
        );
        let card = inspector_of(&number("font.lineHeight.body", 1.5), "1.5");
        assert!(card.contains("<p style=\"line-height:1.5\">"), "{card}");

        let row = row_of(&number("opacity.50", 50.0), "50");
        assert!(
            row.contains("style=\"background:var(--accent);opacity:0.500\""),
            "{row}"
        );
        let card = inspector_of(&number("opacity.50", 50.0), "50");
        assert!(
            card.contains("style=\"background:var(--accent);opacity:0.5\""),
            "{card}"
        );
        assert!(card.contains(">50% opacity (50)</div>"), "{card}");

        let row = row_of(&number("font.weight.bold", 700.0), "700");
        assert!(
            row.contains("style=\"font-weight:700;font-size:15px\""),
            "{row}"
        );
        let card = inspector_of(&number("font.weight.bold", 700.0), "700");
        assert!(
            card.contains("style=\"font-weight:700;font-size:20px\""),
            "{card}"
        );
        assert!(card.contains(">font-weight: 700</div>"), "{card}");

        // A plain number, and one that is not finite, are text in a row and a figure in
        // the inspector.
        for preview in [
            number("scale.golden", 1.618),
            Preview::Number {
                value: f64::NAN,
                role: TokenRole::ZIndex,
            },
        ] {
            let row = row_of(&preview, "1.618");
            assert_eq!(row, "<span class=\"num-pill\" title=\"1.618\">1.618</span>");
            let card = inspector_of(&preview, "1.618");
            assert!(
                card.contains("<div class=\"num-hero\">1.618</div>"),
                "{card}"
            );
            assert!(card.contains(">unitless number</div>"), "{card}");
        }
        // A `number` whose value did not parse keeps the inspector figure.
        let unparsed = token("number", "\"1;color:red\"");
        let card = inspector_of(&prepare(&unparsed, 16.0), "1;color:red");
        assert!(
            card.contains("<div class=\"num-hero\">1;color:red</div>"),
            "{card}"
        );
    }

    #[test]
    fn z_index_is_ranked_among_the_layers_of_its_context() {
        let layers: Vec<(String, String, Preview)> = [
            ("z.below", -1.0),
            ("z.base", 0.0),
            ("z.raised", 10.0),
            ("z.dropdown", 1000.0),
            ("z.sticky", 1100.0),
            ("z.overlay", 1300.0),
            ("z.modal", 1400.0),
            ("z.popover", 1500.0),
            ("z.toast", 1700.0),
            ("z.tooltip", 1800.0),
        ]
        .into_iter()
        .map(|(path, value)| {
            (
                path.to_owned(),
                value.to_string(),
                Preview::Number {
                    value,
                    role: TokenRole::ZIndex,
                },
            )
        })
        .collect();
        // Other tokens are not layers.
        let other = Preview::Number {
            value: 5000.0,
            role: TokenRole::Unknown,
        };
        let stack = ZStack::of(
            layers
                .iter()
                .map(|(path, label, preview)| (path.as_str(), label.as_str(), preview))
                .chain([("scale.big", "5000", &other)]),
        );
        let card = |path: &str| {
            let (_, label, preview) = layers.iter().find(|(p, ..)| p == path).expect("layer");
            draw(preview, Size::Inspector, path, label, &stack)
        };
        let names = |html: &str| -> Vec<String> {
            html.split("z-item-name\">")
                .skip(1)
                .map(|rest| rest.split('<').next().unwrap_or_default().to_owned())
                .collect()
        };

        // The top layer: a window of seven from the top, three hidden below.
        let top = card("z.tooltip");
        assert_eq!(names(&top).len(), 7, "{top}");
        assert_eq!(names(&top)[0], "z.tooltip");
        assert!(!top.contains("above</div>"), "{top}");
        assert!(
            top.contains("<div class=\"z-more\">+3 below</div>"),
            "{top}"
        );
        assert!(
            top.contains("z-index: 1800 · 1 of 10 from the top</div>"),
            "{top}"
        );
        assert!(
            top.contains(
                "<div class=\"z-item current\"><span class=\"z-item-name\">z.tooltip</span>"
            ),
            "{top}"
        );

        // A middle layer sits fourth in its window.
        let middle = card("z.overlay");
        assert_eq!(names(&middle)[3], "z.overlay", "{middle}");
        assert!(
            middle.contains("<div class=\"z-more\">+1 above</div>"),
            "{middle}"
        );
        assert!(
            middle.contains("<div class=\"z-more\">+2 below</div>"),
            "{middle}"
        );

        // The bottom layer is behind the page.
        let bottom = card("z.below");
        assert_eq!(names(&bottom).last().map(String::as_str), Some("z.below"));
        assert!(
            bottom.contains("<div class=\"z-more\">+3 above</div>"),
            "{bottom}"
        );
        assert!(!bottom.contains("below</div>"), "{bottom}");
        assert!(bottom.contains("z-item current below"), "{bottom}");
        assert!(
            bottom.contains("10 of 10 from the top · behind the page</div>"),
            "{bottom}"
        );
        assert!(!bottom.contains("scale.big"), "{bottom}");

        // The row icon marks the side of the page the layer is on.
        let (_, _, below) = &layers[0];
        assert!(row_of(below, "-1").contains(Z_ICON_BELOW));
        let (_, _, above) = &layers[9];
        assert!(row_of(above, "1800").contains(Z_ICON_ABOVE));
    }

    #[test]
    fn tied_z_index_layers_are_ordered_the_way_locale_compare_ordered_them() {
        let layer = |value: f64| Preview::Number {
            value,
            role: TokenRole::ZIndex,
        };
        let (one, zero, minus_zero) = (layer(1.0), layer(0.0), layer(-0.0));
        let stack = ZStack::of(
            [
                ("zIndex.Zoo", "1", &one),
                ("zIndex.apple", "1", &one),
                ("zIndex.Apple", "1", &one),
                ("zIndex.mango", "1", &one),
                // `-0` and `0` are the same layer height.
                ("zIndex.b", "-0", &minus_zero),
                ("zIndex.a", "0", &zero),
                ("zIndex.c", "-0", &minus_zero),
            ]
            .into_iter(),
        );
        let order: Vec<&str> = stack.0.iter().map(|layer| layer.path.as_str()).collect();
        assert_eq!(
            order,
            [
                "zIndex.apple",
                "zIndex.Apple",
                "zIndex.mango",
                "zIndex.Zoo",
                "zIndex.a",
                "zIndex.b",
                "zIndex.c"
            ]
        );
        let card = draw(&one, Size::Inspector, "zIndex.apple", "1", &stack);
        assert!(card.contains("z-index: 1 · 1 of 7 from the top"), "{card}");
    }

    #[test]
    fn time_labels_round_an_exact_half_up() {
        // Exact halves, which `{:.1}` would round to even.
        assert_eq!(fmt_ms(1.25), "1.3ms");
        assert_eq!(fmt_ms(0.25), "0.3ms");
        assert_eq!(fmt_ms(0.75), "0.8ms");
        assert_eq!(fmt_ms(999.95), "1000ms");
        assert_eq!(fmt_ms(1125.0), "1.13s");
        assert_eq!(fmt_ms(1005.0), "1s");
        assert_eq!(fmt_ms(2375.0), "2.38s");
        // Not halves: 1.15 is stored just below, 1.35 just above.
        assert_eq!(fmt_ms(1.15), "1.1ms");
        assert_eq!(fmt_ms(1.35), "1.4ms");
        assert_eq!(fmt_ms(0.0), "0ms");
        assert_eq!(fmt_ms(150.0), "150ms");
        assert_eq!(fmt_ms(9.95), "9.9ms");
        assert_eq!(fmt_ms(99.5), "99.5ms");
        assert_eq!(fmt_ms(1200.0), "1.2s");
        assert_eq!(fixed_half_up(0.5, 0), "1");
        assert_eq!(fixed_half_up(9.5, 0), "10");
        assert_eq!(fixed_half_up(0.05, 1), "0.1");
    }

    #[test]
    fn bezier_curve_is_fitted_instead_of_clamped() {
        let (lo, hi) = bezier_y_extent(0.0, 1.0);
        assert!(lo.abs() < 1e-9 && (hi - 1.0).abs() < 1e-9);
        let plain = bezier_svg([0.2, 0.0, 0.0, 1.0]).into_string();
        assert!(!plain.contains("stroke-dasharray"), "{plain}");
        assert!(
            plain.contains("M 6 22.0 C 14.0 22.0, 6.0 4.0, 46 4.0"),
            "{plain}"
        );

        // Overshoot: the curve rises past 1, so the end point sits below the top edge
        // and guides mark the 0..1 band.
        let (lo, hi) = bezier_y_extent(1.56, 1.0);
        assert!(lo.abs() < 1e-9 && hi > 1.05, "{lo} {hi}");
        let overshoot = bezier_svg([0.34, 1.56, 0.64, 1.0]).into_string();
        assert!(overshoot.contains("stroke-dasharray"), "{overshoot}");
        assert!(!overshoot.contains("46 4.0\""), "{overshoot}");

        // Anticipation dips below 0.
        let (lo, _) = bezier_y_extent(-0.6, 1.8);
        assert!(lo < -0.05, "{lo}");

        // Non-finite input still yields finite coordinates.
        let broken = bezier_svg([f64::NAN, f64::INFINITY, 0.5, 1.0]).into_string();
        assert!(
            !broken.contains("NaN") && !broken.contains("inf"),
            "{broken}"
        );
        // And a curve with a non-finite point is never drawn in the first place.
        assert!(Curve::of([f64::NAN, 0.0, 0.5, 1.0]).is_none());
    }

    #[test]
    fn duration_scale_is_logarithmic_and_keeps_values_distinct() {
        assert!(duration_scale_pct(0.0).abs() < f64::EPSILON);
        assert!(duration_scale_pct(f64::NAN).abs() < f64::EPSILON);
        assert!((duration_scale_pct(100.0) - 100.0 / 3.0).abs() < 1e-9);
        assert!((duration_scale_pct(1000.0) - 200.0 / 3.0).abs() < 1e-9);
        assert!((duration_scale_pct(10_000.0) - 100.0).abs() < 1e-9);
        assert!((duration_scale_pct(60_000.0) - 100.0).abs() < 1e-9);
        let steps = [50.0, 150.0, 500.0, 1000.0, 4000.0].map(duration_scale_pct);
        assert!(steps.windows(2).all(|w| w[0] < w[1]), "{steps:?}");

        let slow = prepare(&token("duration", r#"{"value":4,"unit":"s"}"#), 16.0);
        assert_eq!(slow, Preview::Duration { ms: 4000.0 });
        let html = row_of(&slow, "4s");
        assert!(html.contains("--motion-dur:4000ms"), "{html}");
        assert!(html.contains("style=\"width:87%\""), "{html}");
    }

    #[test]
    fn motion_timing_is_set_once_as_custom_properties() {
        let vars = |html: &str| -> String {
            let start = html.find("--motion-dur").expect("motion properties");
            html[start..]
                .split('"')
                .next()
                .unwrap_or_default()
                .to_owned()
        };
        // A duration plays linearly, with no reference lane.
        let fast = Preview::Duration { ms: 150.0 };
        let card = inspector_of(&fast, "150ms");
        assert_eq!(
            vars(&card),
            "--motion-dur:150ms;--motion-delay:0ms;--motion-ease:linear"
        );
        assert!(card.contains("data-motion-kind=\"duration\""), "{card}");
        assert!(
            card.contains("<span>Token preview</span><span>150ms</span>"),
            "{card}"
        );
        assert!(!card.contains("Linear reference"), "{card}");
        assert!(card.contains("dur-scale"), "{card}");
        // Zero still animates (1ms) and has an empty scale.
        let instant = Preview::Duration { ms: 0.0 };
        let card = inspector_of(&instant, "0ms");
        assert!(vars(&card).starts_with("--motion-dur:1ms;"), "{card}");
        assert!(card.contains("<span style=\"width:0%\">"), "{card}");
        assert!(vars(&row_of(&instant, "0ms")).starts_with("--motion-dur:1ms;"));
        // Seconds are labelled as seconds.
        let card = inspector_of(&Preview::Duration { ms: 1200.0 }, "1.2s");
        assert!(
            card.contains("<span>Token preview</span><span>1.2s</span>"),
            "{card}"
        );

        // A curve has no duration of its own: both sizes use the demo duration.
        let curve = Curve::of([0.34, 1.56, 0.64, 1.0]).expect("finite curve");
        let ease = Preview::Curve {
            curve: curve.clone(),
        };
        let expected =
            "--motion-dur:700ms;--motion-delay:0ms;--motion-ease:cubic-bezier(0.34, 1.56, 0.64, 1)";
        assert_eq!(vars(&row_of(&ease, "")), expected);
        let card = inspector_of(&ease, "cubic-bezier(0.34, 1.56, 0.64, 1)");
        assert_eq!(vars(&card), expected);
        assert!(card.contains("data-motion-kind=\"cubicBezier\""), "{card}");
        assert!(
            card.contains("<span>Linear reference</span><span>demo 700ms</span>"),
            "{card}"
        );
        assert!(!card.contains("motion-meta"), "{card}");

        // A transition keeps its duration and delay, and shows them to scale.
        let delayed = Preview::Transition {
            duration_ms: 600.0,
            delay_ms: 300.0,
            curve: curve.clone(),
        };
        let expected = "--motion-dur:600ms;--motion-delay:300ms;--motion-ease:cubic-bezier(0.34, 1.56, 0.64, 1)";
        assert_eq!(vars(&row_of(&delayed, "")), expected);
        let card = inspector_of(&delayed, "");
        assert_eq!(vars(&card), expected);
        assert!(card.contains("data-motion-kind=\"transition\""), "{card}");
        assert!(
            card.contains("<span>duration <b>600ms</b></span>"),
            "{card}"
        );
        assert!(card.contains("<span>delay <b>300ms</b></span>"), "{card}");
        assert!(
            card.contains("motion-timeline-delay\" style=\"flex-grow:300\""),
            "{card}"
        );
        assert!(
            card.contains("motion-timeline-run\" style=\"flex-grow:600\""),
            "{card}"
        );
        // Without a delay there is no timeline.
        let fade = Preview::Transition {
            duration_ms: 200.0,
            delay_ms: 0.0,
            curve,
        };
        let card = inspector_of(&fade, "");
        assert!(card.contains("<span>delay <b>0ms</b></span>"), "{card}");
        assert!(!card.contains("motion-timeline"), "{card}");
        // The ids the page script plays the stage by.
        for id in [
            "insp-motion-stage",
            "insp-motion-lanes",
            "insp-motion-track",
            "insp-motion-fill",
            "insp-motion-dot",
            "insp-motion-ghost",
            "insp-motion-replay",
        ] {
            assert!(card.contains(&format!("id=\"{id}\"")), "{id}: {card}");
        }
    }

    #[test]
    fn purpose_previews_never_emit_unsafe_style_values() {
        let label = "1px\" onmouseover=\"x<y";
        let blur = dimension_row("blur.evil", label, f64::NAN);
        assert!(blur.contains("style=\"--blur:0.0px\""), "{blur}");
        assert!(blur.contains("&quot; onmouseover=&quot;x&lt;y"), "{blur}");
        assert!(!blur.contains("\" onmouseover"), "{blur}");
        let card = dimension_card("blur.evil", label, f64::NAN);
        assert!(card.contains("style=\"--blur:0px\""), "{card}");
        assert!(!card.contains("\" onmouseover"), "{card}");

        let radius = dimension_row("radius.evil", label, -4.0);
        assert!(radius.contains("style=\"border-radius:0.0px\""), "{radius}");
        assert!(!radius.contains("\" onmouseover"), "{radius}");

        let radius = dimension_row("radius.evil", label, f64::INFINITY);
        assert!(radius.contains("style=\"border-radius:0.0px\""), "{radius}");
        let card = dimension_card("radius.evil", label, f64::INFINITY);
        assert!(card.contains("style=\"border-radius:0px\""), "{card}");

        // Every other dimension that is not finite is text at both sizes.
        for path in [
            "font.size.x",
            "font.letterSpacing.x",
            "borderWidth.x",
            "breakpoint.x",
            "space.x",
        ] {
            let row = dimension_row(path, label, f64::NAN);
            assert!(row.contains("class=\"num-pill\""), "{path}: {row}");
            assert!(!row.contains("style="), "{path}: {row}");
            let card = dimension_card(path, label, f64::NAN);
            assert!(card.contains("class=\"preview-code\""), "{path}: {card}");
            assert!(!card.contains("style="), "{path}: {card}");
        }
    }
}
