//! Validation and typed conversion for all 13 DTCG 2025.10 token types.

use kento_color::ColorValue;
use kento_core::{
    BorderValue, DimensionValue, DurationValue, FontFamilyValue, FontWeightValue, GradientStop,
    ShadowLayer, StrokeStyleValue, TokenType, TransitionValue, TypedValue, TypographyValue,
};
use serde_json::Value;

/// Validates a resolved concrete JSON value against a DTCG 2025.10 [`TokenType`]
/// and returns its canonical [`TypedValue`].
pub fn validate_typed_value(token_type: TokenType, value: &Value) -> Result<TypedValue, String> {
    match token_type {
        TokenType::Color => validate_color(value).map(TypedValue::Color),
        TokenType::Dimension => validate_dimension(value).map(TypedValue::Dimension),
        TokenType::FontFamily => validate_font_family(value).map(TypedValue::FontFamily),
        TokenType::FontWeight => validate_font_weight(value).map(TypedValue::FontWeight),
        TokenType::Duration => validate_duration(value).map(TypedValue::Duration),
        TokenType::CubicBezier => validate_cubic_bezier(value).map(TypedValue::CubicBezier),
        TokenType::Number => validate_number(value).map(TypedValue::Number),
        TokenType::StrokeStyle => validate_stroke_style(value).map(TypedValue::StrokeStyle),
        TokenType::Border => validate_border(value).map(TypedValue::Border),
        TokenType::Transition => validate_transition(value).map(TypedValue::Transition),
        TokenType::Shadow => validate_shadow(value).map(TypedValue::Shadow),
        TokenType::Gradient => validate_gradient(value).map(TypedValue::Gradient),
        TokenType::Typography => validate_typography(value).map(TypedValue::Typography),
    }
}

fn validate_color(value: &Value) -> Result<ColorValue, String> {
    let color: ColorValue = serde_json::from_value(value.clone())
        .map_err(|e| format!("invalid DTCG color object: {e}"))?;
    color.validate().map_err(|e| e.to_string())?;
    Ok(color)
}

fn validate_dimension(value: &Value) -> Result<DimensionValue, String> {
    let dim: DimensionValue = serde_json::from_value(value.clone())
        .map_err(|e| format!("invalid dimension (expected {{value, unit: 'px'|'rem'}}): {e}"))?;
    if !dim.value.is_finite() {
        return Err("dimension value must be a finite number".to_owned());
    }
    Ok(dim)
}

fn validate_duration(value: &Value) -> Result<DurationValue, String> {
    let dur: DurationValue = serde_json::from_value(value.clone())
        .map_err(|e| format!("invalid duration (expected {{value, unit: 'ms'|'s'}}): {e}"))?;
    if !dur.value.is_finite() || dur.value < 0.0 {
        return Err(format!(
            "duration value must be a finite non-negative number, got {}",
            dur.value
        ));
    }
    Ok(dur)
}

fn validate_font_family(value: &Value) -> Result<FontFamilyValue, String> {
    let fam: FontFamilyValue = serde_json::from_value(value.clone())
        .map_err(|e| format!("invalid fontFamily (expected string or string[]): {e}"))?;
    match &fam {
        FontFamilyValue::Single(s) if s.trim().is_empty() => {
            Err("fontFamily string cannot be empty".to_owned())
        }
        FontFamilyValue::Stack(list) if list.is_empty() => {
            Err("fontFamily array cannot be empty".to_owned())
        }
        FontFamilyValue::Stack(list) if list.iter().any(|s| s.trim().is_empty()) => {
            Err("fontFamily array entries cannot be empty".to_owned())
        }
        _ => Ok(fam),
    }
}

fn validate_font_weight(value: &Value) -> Result<FontWeightValue, String> {
    let weight: FontWeightValue = serde_json::from_value(value.clone())
        .map_err(|e| format!("invalid fontWeight (expected 1..=1000 or named keyword): {e}"))?;
    if let FontWeightValue::Numeric(n) = weight
        && !(1..=1000).contains(&n)
    {
        return Err(format!("numeric fontWeight must be in 1..=1000, got {n}"));
    }
    Ok(weight)
}

fn validate_cubic_bezier(value: &Value) -> Result<[f64; 4], String> {
    let arr: [f64; 4] = serde_json::from_value(value.clone())
        .map_err(|e| format!("invalid cubicBezier (expected [x1, y1, x2, y2]): {e}"))?;
    if arr.iter().any(|n| !n.is_finite()) {
        return Err("cubicBezier coordinates must be finite numbers".to_owned());
    }
    if !(0.0..=1.0).contains(&arr[0]) || !(0.0..=1.0).contains(&arr[2]) {
        return Err(format!(
            "cubicBezier P1x and P2x must be in 0.0..=1.0, got [{}, {}]",
            arr[0], arr[2]
        ));
    }
    Ok(arr)
}

fn validate_number(value: &Value) -> Result<f64, String> {
    let n = value
        .as_f64()
        .ok_or_else(|| "invalid number token (expected JSON number)".to_owned())?;
    if !n.is_finite() {
        return Err("number token must be finite".to_owned());
    }
    Ok(n)
}

fn validate_stroke_style(value: &Value) -> Result<StrokeStyleValue, String> {
    let style: StrokeStyleValue =
        serde_json::from_value(value.clone()).map_err(|e| format!("invalid strokeStyle: {e}"))?;
    if let StrokeStyleValue::Object { dash_array, .. } = &style {
        if dash_array.is_empty() {
            return Err("strokeStyle dashArray cannot be empty".to_owned());
        }
        for dim in dash_array {
            if !dim.value.is_finite() || dim.value < 0.0 {
                return Err(
                    "strokeStyle dashArray dimensions must be finite non-negative numbers"
                        .to_owned(),
                );
            }
        }
    }
    Ok(style)
}

fn validate_border(value: &Value) -> Result<BorderValue, String> {
    let border: BorderValue = serde_json::from_value(value.clone())
        .map_err(|e| format!("invalid border composite token: {e}"))?;
    border
        .color
        .validate()
        .map_err(|e| format!("border.color: {e}"))?;
    if !border.width.value.is_finite() || border.width.value < 0.0 {
        return Err("border.width must be a finite non-negative dimension".to_owned());
    }
    if let StrokeStyleValue::Object { dash_array, .. } = &border.style
        && dash_array.is_empty()
    {
        return Err("border.style.dashArray cannot be empty".to_owned());
    }
    Ok(border)
}

fn validate_transition(value: &Value) -> Result<TransitionValue, String> {
    let tr: TransitionValue = serde_json::from_value(value.clone())
        .map_err(|e| format!("invalid transition composite token: {e}"))?;
    if !tr.duration.value.is_finite() || tr.duration.value < 0.0 {
        return Err("transition.duration must be non-negative".to_owned());
    }
    if !tr.delay.value.is_finite() || tr.delay.value < 0.0 {
        return Err("transition.delay must be non-negative".to_owned());
    }
    if !(0.0..=1.0).contains(&tr.timing_function[0])
        || !(0.0..=1.0).contains(&tr.timing_function[2])
    {
        return Err("transition.timingFunction P1x and P2x must be in 0.0..=1.0".to_owned());
    }
    Ok(tr)
}

fn validate_shadow(value: &Value) -> Result<Vec<ShadowLayer>, String> {
    let layers: Vec<ShadowLayer> = if value.is_array() {
        let list: Vec<ShadowLayer> = serde_json::from_value(value.clone())
            .map_err(|e| format!("invalid shadow array: {e}"))?;
        if list.is_empty() {
            return Err("shadow array cannot be empty".to_owned());
        }
        list
    } else {
        let single: ShadowLayer = serde_json::from_value(value.clone())
            .map_err(|e| format!("invalid shadow object: {e}"))?;
        vec![single]
    };

    for (idx, layer) in layers.iter().enumerate() {
        layer
            .color
            .validate()
            .map_err(|e| format!("shadow[{idx}].color: {e}"))?;
        for (field, dim) in [
            ("offsetX", layer.offset_x),
            ("offsetY", layer.offset_y),
            ("blur", layer.blur),
            ("spread", layer.spread),
        ] {
            if !dim.value.is_finite() {
                return Err(format!("shadow[{idx}].{field} must be finite"));
            }
        }
        if layer.blur.value < 0.0 {
            return Err(format!("shadow[{idx}].blur must be non-negative"));
        }
    }

    Ok(layers)
}

fn validate_gradient(value: &Value) -> Result<Vec<GradientStop>, String> {
    let stops: Vec<GradientStop> = serde_json::from_value(value.clone())
        .map_err(|e| format!("invalid gradient (expected array of {{color, position}}): {e}"))?;
    if stops.is_empty() {
        return Err("gradient must contain at least one color stop".to_owned());
    }
    for (idx, stop) in stops.iter().enumerate() {
        stop.color
            .validate()
            .map_err(|e| format!("gradient[{idx}].color: {e}"))?;
        if !stop.position.is_finite() || !(0.0..=1.0).contains(&stop.position) {
            return Err(format!(
                "gradient[{idx}].position must be in 0.0..=1.0, got {}",
                stop.position
            ));
        }
    }
    Ok(stops)
}

fn validate_typography(value: &Value) -> Result<TypographyValue, String> {
    let typo: TypographyValue = serde_json::from_value(value.clone())
        .map_err(|e| format!("invalid typography composite token: {e}"))?;
    match &typo.font_family {
        FontFamilyValue::Single(s) if s.trim().is_empty() => {
            return Err("typography.fontFamily cannot be empty".to_owned());
        }
        FontFamilyValue::Stack(list) if list.is_empty() => {
            return Err("typography.fontFamily array cannot be empty".to_owned());
        }
        _ => {}
    }
    if !typo.font_size.value.is_finite() || typo.font_size.value < 0.0 {
        return Err("typography.fontSize must be non-negative".to_owned());
    }
    if let FontWeightValue::Numeric(n) = typo.font_weight
        && !(1..=1000).contains(&n)
    {
        return Err(format!(
            "typography.fontWeight must be in 1..=1000, got {n}"
        ));
    }
    if !typo.letter_spacing.value.is_finite() {
        return Err("typography.letterSpacing must be finite".to_owned());
    }
    if !typo.line_height.is_finite() || typo.line_height < 0.0 {
        return Err("typography.lineHeight must be a finite non-negative number".to_owned());
    }
    Ok(typo)
}

/// Best-effort lenient normalization for real-world token documents compiled with
/// `strict = false` (`--lenient`).
///
/// Only invoked after strict [`validate_typed_value`] has already reported a diagnostic,
/// allowing clean CSS/TS/native compilation for common non-strict quirks such as:
/// - 3-digit shorthand `#rgb` hex fallbacks inside color objects (`#000` -> `#000000`)
/// - `typography` objects with string/numeric/`em` `letterSpacing`, dimension `lineHeight`,
///   or extra vendor CSS keys (`WebkitFontSmoothing`, `MozOsxFontSmoothing`).
#[must_use]
pub fn validate_typed_value_lenient(token_type: TokenType, value: &Value) -> Option<TypedValue> {
    let mut normalized = value.clone();
    match token_type {
        TokenType::Color => normalize_color_hex(&mut normalized),
        TokenType::Border => {
            if let Some(color) = normalized.get_mut("color") {
                normalize_color_hex(color);
            }
        }
        TokenType::Shadow => {
            if let Some(arr) = normalized.as_array_mut() {
                for item in arr {
                    if let Some(color) = item.get_mut("color") {
                        normalize_color_hex(color);
                    }
                }
            } else if let Some(color) = normalized.get_mut("color") {
                normalize_color_hex(color);
            }
        }
        TokenType::Gradient => {
            if let Some(arr) = normalized.as_array_mut() {
                for stop in arr {
                    if let Some(color) = stop.get_mut("color") {
                        normalize_color_hex(color);
                    }
                }
            }
        }
        TokenType::Typography => normalize_typography_lenient(&mut normalized),
        _ => return None,
    }
    validate_typed_value(token_type, &normalized).ok()
}

fn expand_short_hex(hex: &str) -> Option<String> {
    let bytes = hex.as_bytes();
    if bytes.len() == 4 && bytes[0] == b'#' && bytes[1..].iter().all(u8::is_ascii_hexdigit) {
        let r = bytes[1] as char;
        let g = bytes[2] as char;
        let b = bytes[3] as char;
        return Some(format!("#{r}{r}{g}{g}{b}{b}"));
    }
    None
}

fn normalize_color_hex(value: &mut Value) {
    if let Some(obj) = value.as_object_mut()
        && let Some(hex) = obj.get("hex").and_then(Value::as_str)
        && let Some(expanded) = expand_short_hex(hex)
    {
        obj.insert("hex".to_owned(), Value::String(expanded));
    }
}

fn normalize_typography_lenient(value: &mut Value) {
    let Some(obj) = value.as_object_mut() else {
        return;
    };

    // Strip non-DTCG vendor CSS keys (e.g. WebkitFontSmoothing / MozOsxFontSmoothing).
    obj.retain(|k, _| {
        matches!(
            k.as_str(),
            "fontFamily" | "fontSize" | "fontWeight" | "letterSpacing" | "lineHeight"
        )
    });

    let font_size_dim: Option<(f64, String)> = obj.get("fontSize").and_then(|fs| {
        let v = fs.get("value")?.as_f64()?;
        let u = fs.get("unit")?.as_str()?.to_owned();
        Some((v, u))
    });

    if let Some(ls) = obj.get("letterSpacing").cloned() {
        let coerced = coerce_letter_spacing(&ls, font_size_dim.as_ref());
        if let Some(dim) = coerced {
            obj.insert("letterSpacing".to_owned(), dim);
        }
    }

    // Convert dimension lineHeight (e.g. Apple HIG `{value: 41, unit: "px"}`) to a unitless ratio.
    if let Some(lh) = obj.get("lineHeight").and_then(Value::as_object)
        && let (Some(lh_val), Some(lh_unit), Some((fs_val, fs_unit))) = (
            lh.get("value").and_then(Value::as_f64),
            lh.get("unit").and_then(Value::as_str),
            font_size_dim.as_ref(),
        )
        && lh_unit == fs_unit
        && *fs_val > 0.0
    {
        let ratio = lh_val / *fs_val;
        if let Some(num) = serde_json::Number::from_f64(ratio) {
            obj.insert("lineHeight".to_owned(), Value::Number(num));
        }
    }
}

fn coerce_letter_spacing(val: &Value, font_size: Option<&(f64, String)>) -> Option<Value> {
    if let Some(n) = val.as_f64() {
        return Some(serde_json::json!({ "value": n, "unit": "px" }));
    }
    if let Some(s) = val.as_str() {
        let trimmed = s.trim();
        if let Some(num_str) = trimmed.strip_suffix("rem")
            && let Ok(n) = num_str.trim().parse::<f64>()
        {
            return Some(serde_json::json!({ "value": n, "unit": "rem" }));
        }
        if let Some(num_str) = trimmed.strip_suffix("px")
            && let Ok(n) = num_str.trim().parse::<f64>()
        {
            return Some(serde_json::json!({ "value": n, "unit": "px" }));
        }
        if let Ok(n) = trimmed.parse::<f64>() {
            return Some(serde_json::json!({ "value": n, "unit": "px" }));
        }
        return None;
    }
    if let Some(obj) = val.as_object()
        && let (Some(n), Some(unit)) = (
            obj.get("value").and_then(Value::as_f64),
            obj.get("unit").and_then(Value::as_str),
        )
        && unit == "em"
    {
        if n == 0.0 {
            return Some(serde_json::json!({ "value": 0.0, "unit": "px" }));
        }
        if let Some((fs_val, fs_unit)) = font_size
            && (fs_unit == "px" || fs_unit == "rem")
        {
            return Some(serde_json::json!({ "value": n * fs_val, "unit": fs_unit }));
        }
    }
    None
}
