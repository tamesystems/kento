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
