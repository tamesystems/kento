//! Token values in the forms Tokens Studio holds them, both ways.
//!
//! Tokens Studio keeps a composite as an object of strings: a `typography` token has
//! `fontFamily`, `fontWeight`, `fontSize`, `lineHeight`, `letterSpacing`; a `boxShadow`
//! token is one object, or an array of them, with `x`, `y`, `blur`, `spread`, `color` and
//! `type` (`dropShadow` or `innerShadow`); a `border` token has `color`, `width`, `style`.
//! Any field may be a `{reference}`. Export writes those forms and import reads them back
//! into DTCG composites. Import also reads the CSS text earlier versions of Kento wrote for
//! the same tokens (`500 14px/1.4 Inter`), so an old export still imports.

use crate::import_css::{
    parse_css_color, parse_css_shadow, split_css_shadow_tokens, split_top_level_commas,
};
use crate::interop::parse_legacy_hex_to_dtcg;
use kento_color::ColorValue;
use kento_core::{
    BorderValue, DimensionValue, DurationValue, FontFamilyValue, FontWeightValue, GradientStop,
    ShadowLayer, StrokeStyleValue, TransitionValue, TypedValue, TypographyValue,
};
use kento_resolver::ResolvedToken;
use serde_json::{Map, Value, json};

// ---------------------------------------------------------------------------------------------
// Export
// ---------------------------------------------------------------------------------------------

/// The inner path of a value that is one whole `{reference}`.
pub(crate) fn alias_of(value: &Value) -> Option<&str> {
    let inner = value.as_str()?.strip_prefix('{')?.strip_suffix('}')?;
    (!inner.is_empty() && !inner.contains(['{', '}'])).then_some(inner)
}

/// What the exported set knows about the tokens a value may refer to.
pub(crate) struct References<'a> {
    /// The reference to write for a target path, when the exported set holds the target.
    pub(crate) reference: &'a dyn Fn(&str) -> Option<String>,
    /// The source value of the token at a target path in the exported set (the value at
    /// the end of the chain, where the token is itself a reference).
    pub(crate) source_of: &'a dyn Fn(&str) -> Option<&'a Value>,
}

/// The source form of a composite and the references it may keep.
struct Source<'a> {
    /// The token's own `$value`, before resolution, when references are kept.
    raw: Option<&'a Value>,
    references: &'a References<'a>,
}

impl Source<'_> {
    /// `resolved`, or the reference the source has in field `key` of `raw`.
    fn field(&self, raw: Option<&Value>, key: &str, resolved: Value) -> Value {
        self.item(raw.and_then(|raw| raw.get(key)), resolved)
    }

    /// `resolved`, or the reference that `raw` is.
    fn item(&self, raw: Option<&Value>, resolved: Value) -> Value {
        raw.and_then(alias_of)
            .and_then(|target| (self.references.reference)(target))
            .map_or(resolved, Value::String)
    }
}

/// The Tokens Studio value of a resolved token. `raw` is the token's own `$value` in the
/// set being written (pass `None` to write resolved values only); a field of it that refers
/// to another token is written as the `{key}` that `references` gives for the target, or as
/// its value when there is none.
///
/// Four references are not written as such, because the format has no way to say them: a
/// whole shadow layer that is a reference (a list holds layer objects only, so it is
/// written as the layers it names, with the references in their fields), a line height
/// that refers to a number token (a bare number is pixels to Tokens Studio, and the
/// reference would be read as one), a font family inside a stack, and the position of a
/// gradient stop.
pub(crate) fn export_value<'a>(
    tok: &ResolvedToken,
    raw: Option<&'a Value>,
    references: &'a References<'a>,
) -> Value {
    let Some(typed) = &tok.typed else {
        return tok.value.clone();
    };
    let source = Source { raw, references };
    match typed {
        TypedValue::Color(c) => Value::String(color_hex(c)),
        TypedValue::Dimension(d) => dimension(d),
        TypedValue::Duration(d) => duration(d),
        TypedValue::FontFamily(ff) => font_family(ff),
        TypedValue::FontWeight(fw) => font_weight(*fw),
        TypedValue::CubicBezier(curve) => json!(curve),
        TypedValue::Number(n) => json!(n),
        TypedValue::StrokeStyle(style) => stroke_style(style, &source, raw),
        TypedValue::Border(border) => export_border(border, &source),
        TypedValue::Transition(transition) => export_transition(transition, &source),
        TypedValue::Shadow(layers) => export_shadow(layers, &source),
        TypedValue::Gradient(stops) => Value::String(export_gradient(stops, &source)),
        TypedValue::Typography(typography) => export_typography(typography, &source),
    }
}

pub(crate) fn float_to_u8(channel: f64) -> u8 {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    {
        (channel.clamp(0.0, 1.0) * 255.0).round() as u8
    }
}

/// `#rrggbb`, or `#rrggbbaa` for a color that is not opaque: sRGB at 8 bits a channel.
pub(crate) fn color_hex(color: &ColorValue) -> String {
    let [r, g, b] = color.to_srgb_gamut_mapped().unwrap_or([0.0, 0.0, 0.0]);
    let (r, g, b, a) = (
        float_to_u8(r),
        float_to_u8(g),
        float_to_u8(b),
        float_to_u8(color.alpha),
    );
    if a == 255 {
        format!("#{r:02x}{g:02x}{b:02x}")
    } else {
        format!("#{r:02x}{g:02x}{b:02x}{a:02x}")
    }
}

fn dimension(d: &DimensionValue) -> Value {
    Value::String(d.to_string())
}

fn duration(d: &DurationValue) -> Value {
    Value::String(d.to_string())
}

fn font_family(family: &FontFamilyValue) -> Value {
    Value::String(match family {
        FontFamilyValue::Single(name) => name.clone(),
        FontFamilyValue::Stack(names) => names.join(", "),
    })
}

/// Tokens Studio matches a weight to a font style by number or by the style's name; the
/// number is the one both sides agree on.
fn font_weight(weight: FontWeightValue) -> Value {
    Value::String(weight.to_numeric().to_string())
}

/// A keyword, or the dash pattern as an object: the second is Kento's own convention, for
/// which Tokens Studio has no form (it knows `solid` and `dashed` in a border's `style`).
fn stroke_style(style: &StrokeStyleValue, source: &Source<'_>, raw: Option<&Value>) -> Value {
    match style {
        StrokeStyleValue::Keyword(keyword) => Value::String(keyword.to_string()),
        StrokeStyleValue::Object {
            dash_array,
            line_cap,
        } => {
            let raw_dashes = raw
                .and_then(|raw| raw.get("dashArray"))
                .and_then(Value::as_array)
                .filter(|dashes| dashes.len() == dash_array.len());
            let dashes: Vec<Value> = dash_array
                .iter()
                .enumerate()
                .map(|(n, dash)| source.item(raw_dashes.map(|raw| &raw[n]), dimension(dash)))
                .collect();
            json!({ "dashArray": dashes, "lineCap": line_cap })
        }
    }
}

/// `fraction` as a percentage that divides back to exactly `fraction`.
fn percent(fraction: f64) -> String {
    let scaled = fraction * 100.0;
    for digits in 0..=15 {
        let text = format!("{scaled:.digits$}");
        #[allow(clippy::float_cmp)]
        if text
            .parse::<f64>()
            .is_ok_and(|back| back / 100.0 == fraction)
        {
            return text;
        }
    }
    scaled.to_string()
}

fn export_border(border: &BorderValue, source: &Source<'_>) -> Value {
    let raw = source.raw;
    let mut out = Map::new();
    let color = Value::String(color_hex(&border.color));
    out.insert("color".to_owned(), source.field(raw, "color", color));
    let width = dimension(&border.width);
    out.insert("width".to_owned(), source.field(raw, "width", width));
    let style = stroke_style(&border.style, source, raw.and_then(|raw| raw.get("style")));
    out.insert("style".to_owned(), source.field(raw, "style", style));
    Value::Object(out)
}

fn export_transition(transition: &TransitionValue, source: &Source<'_>) -> Value {
    let raw = source.raw;
    let mut out = Map::new();
    let length = duration(&transition.duration);
    out.insert("duration".to_owned(), source.field(raw, "duration", length));
    let delay = duration(&transition.delay);
    out.insert("delay".to_owned(), source.field(raw, "delay", delay));
    let curve = json!(transition.timing_function);
    out.insert(
        "timingFunction".to_owned(),
        source.field(raw, "timingFunction", curve),
    );
    Value::Object(out)
}

/// The source object of each resolved layer. The source is one layer object or a list; an
/// item of the list that refers to another shadow stands for that shadow's layers, and is
/// written as their source objects (so the reference to the layer is not kept, and the
/// references in its fields are).
///
/// An item whose layers cannot be found (its target is not in the set) stands for a number
/// of layers nobody says. The layers before the first such item are matched from the front
/// and those after the last from the back; what lies between has no source and is written
/// resolved. Where even that does not fit the number of layers, none is given a source.
fn source_layers<'a>(count: usize, source: &Source<'a>) -> Vec<Option<&'a Value>> {
    /// `None` is an item that could not be expanded.
    fn push<'a>(item: &'a Value, references: &References<'a>, layers: &mut Vec<Option<&'a Value>>) {
        match item {
            Value::Object(_) => layers.push(Some(item)),
            Value::Array(items) => {
                for item in items {
                    push(item, references, layers);
                }
            }
            // The lookup follows a chain of references to its end, so what comes back is
            // an object or a list, and a list of valid shadows nests no further.
            _ => match alias_of(item).and_then(|target| (references.source_of)(target)) {
                Some(Value::Array(items)) => {
                    layers.extend(items.iter().map(|item| item.is_object().then_some(item)));
                }
                target => layers.push(target.filter(|target| target.is_object())),
            },
        }
    }
    let mut items = Vec::with_capacity(count);
    if let Some(raw) = source.raw {
        push(raw, source.references, &mut items);
    }
    if items.len() == count && items.iter().all(Option::is_some) {
        return items;
    }
    let front = items.iter().take_while(|item| item.is_some()).count();
    let back = items.iter().rev().take_while(|item| item.is_some()).count();
    if front == items.len() || front + back > count {
        // Every item is known and they are not the layers, or the known ones overlap.
        return vec![None; count];
    }
    let mut layers = vec![None; count];
    layers[..front].copy_from_slice(&items[..front]);
    layers[count - back..].copy_from_slice(&items[items.len() - back..]);
    layers
}

fn export_shadow(layers: &[ShadowLayer], source: &Source<'_>) -> Value {
    let raw_layers = source_layers(layers.len(), source);
    let mut written: Vec<Value> = layers
        .iter()
        .zip(raw_layers)
        .map(|(layer, raw)| {
            let mut out = Map::new();
            let fields = [
                ("x", "offsetX", &layer.offset_x),
                ("y", "offsetY", &layer.offset_y),
                ("blur", "blur", &layer.blur),
                ("spread", "spread", &layer.spread),
            ];
            for (key, dtcg, value) in fields {
                out.insert(key.to_owned(), source.field(raw, dtcg, dimension(value)));
            }
            let color = Value::String(color_hex(&layer.color));
            out.insert("color".to_owned(), source.field(raw, "color", color));
            let kind = if layer.inset {
                "innerShadow"
            } else {
                "dropShadow"
            };
            out.insert("type".to_owned(), Value::String(kind.to_owned()));
            Value::Object(out)
        })
        .collect();
    if written.len() == 1 {
        written.remove(0)
    } else {
        Value::Array(written)
    }
}

/// Tokens Studio has no object form for a gradient; it holds the CSS function, in which a
/// color may be a reference.
fn export_gradient(stops: &[GradientStop], source: &Source<'_>) -> String {
    let raw_stops = source
        .raw
        .and_then(Value::as_array)
        .filter(|raw| raw.len() == stops.len());
    let parts: Vec<String> = stops
        .iter()
        .enumerate()
        .map(|(n, stop)| {
            let raw = raw_stops.map(|raw| &raw[n]);
            let color = source.field(raw, "color", Value::String(color_hex(&stop.color)));
            let color = color.as_str().unwrap_or_default().to_owned();
            format!("{color} {}%", percent(stop.position))
        })
        .collect();
    format!("linear-gradient({})", parts.join(", "))
}

fn export_typography(typography: &TypographyValue, source: &Source<'_>) -> Value {
    let raw = source.raw;
    let mut out = Map::new();
    let family = font_family(&typography.font_family);
    out.insert(
        "fontFamily".to_owned(),
        source.field(raw, "fontFamily", family),
    );
    let weight = font_weight(typography.font_weight);
    out.insert(
        "fontWeight".to_owned(),
        source.field(raw, "fontWeight", weight),
    );
    let size = dimension(&typography.font_size);
    out.insert("fontSize".to_owned(), source.field(raw, "fontSize", size));
    // A bare number is pixels to Tokens Studio, so a multiple of the font size is written
    // as a percentage: always the value, never a reference to a number token, which would
    // be read as that many pixels.
    let line_height = Value::String(format!("{}%", percent(typography.line_height)));
    out.insert("lineHeight".to_owned(), line_height);
    let spacing = dimension(&typography.letter_spacing);
    out.insert(
        "letterSpacing".to_owned(),
        source.field(raw, "letterSpacing", spacing),
    );
    Value::Object(out)
}

// ---------------------------------------------------------------------------------------------
// Import
// ---------------------------------------------------------------------------------------------

/// The DTCG value for a Tokens Studio value of (canonical) type `token_type`: `None` when
/// this module has nothing to say about it, and the value is taken as it is.
///
/// A value that is not in a form read here is returned unchanged rather than guessed at, so
/// what cannot be read is reported when the project is checked.
pub(crate) fn import_value(
    value: &Value,
    token_type: Option<&str>,
    is_dtcg: bool,
) -> Option<Value> {
    if alias_of(value).is_some() {
        return None;
    }
    let text = value.as_str().map(str::trim);
    match (token_type?, value) {
        ("fontFamily", _) => read_font_family(value),
        ("fontWeight", _) => Some(import_font_weight(value)),
        ("cubicBezier", _) => read_cubic_bezier(value),
        ("shadow", Value::String(_)) => text.and_then(parse_shadow_text),
        ("shadow", Value::Object(layer)) => Some(import_shadow_layer(layer)),
        ("shadow", Value::Array(layers)) => Some(Value::Array(
            layers
                .iter()
                .map(|layer| {
                    layer
                        .as_object()
                        .map_or_else(|| layer.clone(), import_shadow_layer)
                })
                .collect(),
        )),
        ("border", Value::String(_)) => text.and_then(parse_border_text),
        ("border", Value::Object(fields)) => Some(import_border(fields)),
        ("transition", Value::String(_)) => text.and_then(parse_transition_text),
        ("transition", Value::Object(fields)) => Some(import_transition(fields)),
        ("typography", Value::String(_)) => text.and_then(parse_typography_text),
        ("typography", Value::Object(fields)) => Some(import_typography(fields, is_dtcg)),
        ("gradient", Value::String(_)) => text.and_then(parse_gradient_text),
        ("strokeStyle", Value::Object(_)) => Some(import_stroke_style(value)),
        _ => None,
    }
}

/// Applies `read` to a field that is a plain string or number; references, values `read`
/// cannot make sense of, and values already in DTCG form stay as they are.
fn field(value: &Value, read: impl Fn(&Value) -> Option<Value>) -> Value {
    if alias_of(value).is_some() {
        return value.clone();
    }
    read(value).unwrap_or_else(|| value.clone())
}

fn read_dimension(value: &Value) -> Option<Value> {
    match value {
        Value::String(text) => parse_dimension(text.trim()),
        Value::Number(n) => Some(json!({ "value": n.as_f64()?, "unit": "px" })),
        _ => None,
    }
}

pub(crate) fn parse_dimension(text: &str) -> Option<Value> {
    let (number, unit) = if let Some(number) = text.strip_suffix("rem") {
        (number, "rem")
    } else if let Some(number) = text.strip_suffix("px") {
        (number, "px")
    } else {
        (text, "px")
    };
    let value = number
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())?;
    Some(json!({ "value": value, "unit": unit }))
}

pub(crate) fn parse_duration(text: &str) -> Option<Value> {
    let (number, unit) = if let Some(number) = text.strip_suffix("ms") {
        (number, "ms")
    } else {
        (text.strip_suffix('s')?, "s")
    };
    let value = number
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())?;
    Some(json!({ "value": value, "unit": unit }))
}

fn read_duration(value: &Value) -> Option<Value> {
    parse_duration(value.as_str()?.trim())
}

fn read_color(value: &Value) -> Option<Value> {
    let text = value.as_str()?.trim();
    parse_legacy_hex_to_dtcg(text).or_else(|| parse_css_color(text))
}

/// The names of a comma-separated family list, with or without the quotes around each.
/// Commas inside quotes belong to the name. `None` for a quote that is never closed or an
/// empty name: such text is not a list this can read.
fn split_families(text: &str, keep_quotes: bool) -> Option<Vec<String>> {
    let mut names = Vec::new();
    let mut name = String::new();
    let mut quote: Option<char> = None;
    for c in text.chars() {
        match (quote, c) {
            (Some(open), _) if c == open => {
                quote = None;
                if keep_quotes {
                    name.push(c);
                }
            }
            (None, '"' | '\'') => {
                quote = Some(c);
                if keep_quotes {
                    name.push(c);
                }
            }
            (None, ',') => names.push(std::mem::take(&mut name)),
            _ => name.push(c),
        }
    }
    names.push(name);
    if quote.is_some() {
        return None;
    }
    let names: Vec<String> = names.iter().map(|name| name.trim().to_owned()).collect();
    names.iter().all(|name| !name.is_empty()).then_some(names)
}

/// A list of families is one string in Tokens Studio, split here at its commas. Names are
/// taken as written, quotes included, so that the list joins back to the same string.
fn read_font_family(value: &Value) -> Option<Value> {
    let names = split_families(value.as_str()?, true)?;
    (names.len() > 1).then(|| json!(names))
}

/// A weight as a number, or as the DTCG keyword for a style name (`Semi Bold`, `semibold`
/// and `semi-bold` are one name).
fn import_font_weight(value: &Value) -> Value {
    let Some(text) = value.as_str().map(str::trim) else {
        return value.clone();
    };
    if let Ok(number) = text.parse::<u16>() {
        return json!(number);
    }
    let name: String = text
        .chars()
        .filter(|c| !matches!(c, ' ' | '-' | '_'))
        .flat_map(char::to_lowercase)
        .collect();
    let keyword = match name.as_str() {
        "thin" => "thin",
        "hairline" => "hairline",
        "extralight" => "extra-light",
        "ultralight" => "ultra-light",
        "light" => "light",
        "normal" => "normal",
        "regular" => "regular",
        "book" => "book",
        "medium" => "medium",
        "semibold" => "semi-bold",
        "demibold" => "demi-bold",
        "bold" => "bold",
        "extrabold" => "extra-bold",
        "ultrabold" => "ultra-bold",
        "black" => "black",
        "heavy" => "heavy",
        "extrablack" => "extra-black",
        "ultrablack" => "ultra-black",
        _ => return value.clone(),
    };
    Value::String(keyword.to_owned())
}

/// Four numbers: `cubic-bezier(a, b, c, d)`, the plugin's own `a, b, c, d`, or `[a, b, c, d]`.
fn parse_cubic_bezier(text: &str) -> Option<Value> {
    let lower = text.trim().to_ascii_lowercase();
    let inner = if let Some(inner) = lower.strip_prefix("cubic-bezier(") {
        inner.strip_suffix(')')?
    } else if let Some(inner) = lower.strip_prefix('[') {
        inner.strip_suffix(']')?
    } else {
        lower.as_str()
    };
    let numbers: Vec<f64> = inner
        .split(',')
        .map(|part| part.trim().parse::<f64>())
        .collect::<Result<_, _>>()
        .ok()?;
    (numbers.len() == 4 && numbers.iter().all(|n| n.is_finite())).then(|| json!(numbers))
}

/// A curve as text, or as a list of four numbers some of which are numeric strings.
fn read_cubic_bezier(value: &Value) -> Option<Value> {
    match value {
        Value::String(text) => parse_cubic_bezier(text),
        Value::Array(points) if points.len() == 4 && points.iter().any(Value::is_string) => {
            let numbers: Vec<f64> = points
                .iter()
                .map(|point| match point {
                    Value::Number(n) => n.as_f64(),
                    Value::String(text) => text.trim().parse::<f64>().ok(),
                    _ => None,
                })
                .collect::<Option<_>>()?;
            numbers
                .iter()
                .all(|n| n.is_finite())
                .then(|| json!(numbers))
        }
        _ => None,
    }
}

/// A percentage string such as `"150%"` as a unitless ratio (`1.5`).
pub(crate) fn parse_percentage(value: &Value) -> Option<f64> {
    let number = value.as_str()?.trim().strip_suffix('%')?;
    let percentage = number.trim().parse::<f64>().ok()?;
    percentage.is_finite().then_some(percentage / 100.0)
}

/// A dimension object `{ "value": N, "unit": "px" | "rem" }` or Tokens Studio pixel literal.
pub(crate) fn dimension_parts(value: &Value) -> Option<(f64, &str)> {
    match value {
        Value::Number(n) => {
            let v = n.as_f64()?;
            v.is_finite().then_some((v, "px"))
        }
        Value::String(text) => {
            let trimmed = text.trim();
            if let Some(num) = trimmed.strip_suffix("rem") {
                let v = num.trim().parse::<f64>().ok()?;
                return v.is_finite().then_some((v, "rem"));
            }
            pixel_text(trimmed).map(|v| (v, "px"))
        }
        Value::Object(dimension) => {
            let unit = dimension.get("unit").and_then(Value::as_str)?;
            let v = dimension.get("value")?.as_f64()?;
            v.is_finite().then_some((v, unit))
        }
        _ => None,
    }
}

/// The pixel font size a value says: the way Tokens Studio writes one (`"16px"`, `"16"`,
/// `16`) or DTCG does (`{ "value": 16, "unit": "px" }`). `None` for a reference or another
/// unit.
pub(crate) fn font_size_px(font_size: Option<&Value>) -> Option<f64> {
    let (pixels, unit) = dimension_parts(font_size?)?;
    (unit == "px" && pixels > 0.0).then_some(pixels)
}

/// `24` or `24px` as text.
pub(crate) fn pixel_text(text: &str) -> Option<f64> {
    let text = text.trim();
    text.strip_suffix("px")
        .unwrap_or(text)
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|pixels| pixels.is_finite())
}

/// A line height Tokens Studio would read from `value`: a share of the font size for
/// `"150%"`, pixels for a number, a numeric string or `"24px"`.
pub(crate) enum NativeHeight {
    Multiple(f64),
    Pixels(f64),
}

pub(crate) fn native_height(value: &Value) -> Option<NativeHeight> {
    if let Some(multiple) = parse_percentage(value) {
        return Some(NativeHeight::Multiple(multiple));
    }
    match value {
        Value::Number(n) => n.as_f64().map(NativeHeight::Pixels),
        Value::String(text) => pixel_text(text).map(NativeHeight::Pixels),
        _ => None,
    }
}

fn is_legacy_font_size(font_size: &Value) -> bool {
    match font_size {
        Value::Number(_) => true,
        Value::String(_) => kento_core::token::parse_inline_ref(font_size).is_none(),
        _ => false,
    }
}

/// A line height as DTCG's multiple of the font size.
///
/// Tokens Studio reads `"150%"` as a percentage and a bare number, a numeric string or
/// `"24px"` as pixels, which are a multiple only beside a pixel font size. Beside a DTCG
/// font size (`{ "value": 16, "unit": "px" }`), a direct property pointer, or in a DTCG
/// `$value` token without a legacy font-size literal, a number is DTCG's own multiple and
/// stays. In a legacy `value` token, a `$ref` pointer to a whole token is like `{size}`:
/// the number is pixels. Pixels with no font size to divide by are not guessed at: the
/// value is left as text, which `kento check` reports (or, beside a reference, is settled
/// once every set is read).
fn read_line_height(value: &Value, font_size: Option<&Value>, is_dtcg: bool) -> Option<Value> {
    let written_in_place = font_size.is_some_and(|font_size| {
        font_size.is_object()
            && !matches!(kento_core::token::parse_inline_ref(font_size), Some(Ok(_)))
    });
    let dtcg_number = written_in_place || (is_dtcg && !font_size.is_some_and(is_legacy_font_size));
    if value.is_number() && dtcg_number {
        return None;
    }
    let pixels = match native_height(value)? {
        NativeHeight::Multiple(multiple) => return Some(json!(multiple)),
        NativeHeight::Pixels(pixels) => pixels,
    };
    match font_size_px(font_size) {
        Some(size) => Some(json!(pixels / size)),
        // A number would pass for a multiple; as text it is what it was, and is reported.
        None => value
            .is_number()
            .then(|| Value::String(format!("{pixels}px"))),
    }
}

fn import_shadow_layer(layer: &Map<String, Value>) -> Value {
    let mut out = Map::new();
    for (key, value) in layer {
        match key.as_str() {
            "x" | "offsetX" => out.insert("offsetX".to_owned(), field(value, read_dimension)),
            "y" | "offsetY" => out.insert("offsetY".to_owned(), field(value, read_dimension)),
            "blur" | "spread" => out.insert(key.clone(), field(value, read_dimension)),
            "color" => out.insert(key.clone(), field(value, read_color)),
            "type" => match value.as_str() {
                Some("innerShadow") => out.insert("inset".to_owned(), Value::Bool(true)),
                Some("dropShadow") => None,
                // Not a kind of shadow Tokens Studio has: kept, to be reported.
                _ => out.insert(key.clone(), value.clone()),
            },
            _ => out.insert(key.clone(), value.clone()),
        };
    }
    Value::Object(out)
}

fn import_stroke_style(style: &Value) -> Value {
    let Some(fields) = style.as_object() else {
        return style.clone();
    };
    let mut out = fields.clone();
    if let Some(Value::Array(dashes)) = out.get_mut("dashArray") {
        for dash in dashes {
            *dash = field(dash, read_dimension);
        }
    }
    Value::Object(out)
}

fn import_border(fields: &Map<String, Value>) -> Value {
    let mut out = Map::new();
    for (key, value) in fields {
        let read = match key.as_str() {
            "color" => field(value, read_color),
            "width" => field(value, read_dimension),
            "style" => import_stroke_style(value),
            _ => value.clone(),
        };
        out.insert(key.clone(), read);
    }
    Value::Object(out)
}

fn import_transition(fields: &Map<String, Value>) -> Value {
    let mut out = Map::new();
    for (key, value) in fields {
        let read = match key.as_str() {
            "duration" | "delay" => field(value, read_duration),
            "timingFunction" => field(value, read_cubic_bezier),
            _ => value.clone(),
        };
        out.insert(key.clone(), read);
    }
    Value::Object(out)
}

fn import_typography(fields: &Map<String, Value>, is_dtcg: bool) -> Value {
    let font_size = fields.get("fontSize");
    let mut out = Map::new();
    for (key, value) in fields {
        let read = match key.as_str() {
            "fontFamily" => field(value, read_font_family),
            "fontWeight" => field(value, |weight| Some(import_font_weight(weight))),
            "fontSize" | "letterSpacing" => field(value, read_dimension),
            "lineHeight" => field(value, |height| read_line_height(height, font_size, is_dtcg)),
            _ => value.clone(),
        };
        out.insert(key.clone(), read);
    }
    Value::Object(out)
}

// ---- The CSS text earlier versions wrote ----

/// `500 14px/1.4 Inter, system-ui, sans-serif`
fn parse_typography_text(text: &str) -> Option<Value> {
    let (weight, rest) = text.split_once(char::is_whitespace)?;
    let (metrics, family) = rest.trim_start().split_once(char::is_whitespace)?;
    let (size, line_height) = metrics.split_once('/')?;
    let weight = weight.parse::<u16>().ok()?;
    let size = parse_dimension(size).filter(|_| size.ends_with("px") || size.ends_with("rem"))?;
    let line_height = line_height.parse::<f64>().ok().filter(|v| v.is_finite())?;
    let mut names = split_families(family, false)?;
    let family = if names.len() == 1 {
        Value::String(names.remove(0))
    } else {
        json!(names)
    };
    Some(json!({
        "fontFamily": family,
        "fontSize": size,
        "fontWeight": weight,
        "lineHeight": line_height,
    }))
}

/// `0px 2px 8px 0px #000000`, layers separated by commas, each with at most one `inset`.
fn parse_shadow_text(text: &str) -> Option<Value> {
    let layers = split_top_level_commas(text);
    // The splitter passes over an empty piece: one more comma than layers is one.
    let mut depth = 0usize;
    let mut commas = 0usize;
    for ch in text.chars() {
        match ch {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => commas += 1,
            _ => {}
        }
    }
    if layers.len() != commas + 1 {
        return None;
    }
    for layer in layers {
        let words = split_css_shadow_tokens(layer);
        let insets = words
            .iter()
            .filter(|word| word.eq_ignore_ascii_case("inset"))
            .count();
        if words.is_empty() || insets > 1 {
            return None;
        }
    }
    parse_css_shadow(text)
}

/// `1px solid #000000`
fn parse_border_text(text: &str) -> Option<Value> {
    let parts = split_css_shadow_tokens(text);
    let [width, style, color] = parts.as_slice() else {
        return None;
    };
    let width =
        parse_dimension(width).filter(|_| width.ends_with("px") || width.ends_with("rem"))?;
    let known = [
        "solid", "dashed", "dotted", "double", "groove", "ridge", "outset", "inset",
    ];
    if !known.contains(&style.as_str()) {
        return None;
    }
    let color = read_color(&Value::String(color.clone()))?;
    Some(json!({ "color": color, "width": width, "style": style }))
}

/// `150ms cubic-bezier(0.2, 0, 0, 1) 0ms`
fn parse_transition_text(text: &str) -> Option<Value> {
    let start = text.find("cubic-bezier(")?;
    let end = start + text[start..].find(')')? + 1;
    let length = read_duration(&Value::String(text[..start].trim().to_owned()))?;
    let curve = parse_cubic_bezier(&text[start..end])?;
    let delay = read_duration(&Value::String(text[end..].trim().to_owned()))?;
    Some(json!({ "duration": length, "delay": delay, "timingFunction": curve }))
}

/// `linear-gradient(#ff0000 0%, #0000ff 100%)`: stops only. A direction or anything else
/// DTCG has no place for is not dropped: such a value is left as it is.
fn parse_gradient_text(text: &str) -> Option<Value> {
    let inner = text.strip_prefix("linear-gradient(")?.strip_suffix(')')?;
    let stops: Vec<Value> = split_top_level_commas(inner)
        .into_iter()
        .map(|stop| {
            let (color, position) = stop.trim().rsplit_once(char::is_whitespace)?;
            let position = position.strip_suffix('%')?.parse::<f64>().ok()?;
            let color = Value::String(color.trim().to_owned());
            let color = if alias_of(&color).is_some() {
                color
            } else {
                read_color(&color)?
            };
            Some(json!({ "color": color, "position": position / 100.0 }))
        })
        .collect::<Option<_>>()?;
    (!stops.is_empty()).then_some(Value::Array(stops))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ys<'a>(raw: &'a Value, count: usize, references: &'a References<'a>) -> Vec<Option<Value>> {
        let source = Source {
            raw: Some(raw),
            references,
        };
        source_layers(count, &source)
            .into_iter()
            .map(|layer| layer.map(|layer| layer["offsetY"].clone()))
            .collect()
    }

    /// A list item whose target cannot be found stands for layers nobody can count; the
    /// layers around it are still matched to their source, from the front and the back.
    #[test]
    fn layers_beside_one_that_cannot_be_expanded_keep_their_source() {
        let own = |y: u8| json!({ "color": "{c}", "offsetY": y });
        let found = own(9);
        let reference = |_: &str| None;
        let source_of = |target: &str| (target == "found").then_some(&found);
        let references = References {
            reference: &reference,
            source_of: &source_of,
        };
        let raws = [
            json!([own(1), "{found}", own(2)]),
            json!([own(1), "{gone}", own(2)]),
            json!([own(1), "{gone}", own(3), "{lost}", own(2)]),
            json!([own(1), own(2)]),
        ];
        let layers = |raw: usize, count: usize| ys(&raws[raw], count, &references);
        let (one, two) = (Some(json!(1)), Some(json!(2)));
        // Everything found.
        assert_eq!(layers(0, 3), [one.clone(), Some(json!(9)), two.clone()]);
        // One item unknown, standing for two layers.
        assert_eq!(layers(1, 4), [one.clone(), None, None, two.clone()]);
        // Two unknown items: only the ends are certain.
        assert_eq!(layers(2, 5), [one.clone(), None, None, None, two.clone()]);
        // More known items than layers, or fewer with none unknown: not this value's source.
        assert_eq!(layers(1, 1), [None]);
        assert_eq!(layers(3, 3), [None, None, None]);
    }
}
