//! Support for Kento DTCG `$extensions` metadata:
//! - `org.kento.fluid`: compiles fluid dimension tokens to CSS `clamp(min, preferred, max)`
//!   while preserving strict DTCG 2025.10 `dimension` `$value` for native targets.
//! - `org.kento.forcedColors`: maps tokens to CSS Color 4 System Colors under
//!   `@media (forced-colors: active)` for Windows High Contrast Mode accessibility.

use crate::import_css::canonical_system_color;
use kento_resolver::ResolvedToken;
use serde_json::Value;

/// Extension key for fluid responsive dimension tokens (`clamp(...)`).
pub const FLUID_EXT_KEY: &str = "org.kento.fluid";

/// Extension key for Windows High Contrast / `forced-colors` CSS System Color keywords.
pub const FORCED_COLORS_EXT_KEY: &str = "org.kento.forcedColors";

/// Formats a CSS `clamp(...)` expression if `resolved` carries a valid `org.kento.fluid`
/// extension.
///
/// Supported extension shapes:
/// 1. Explicit CSS expression: `{ "min": "1rem", "preferred": "0.5vw + 0.875rem", "max": "1.5rem" }`
/// 2. Viewport-interpolated: `{ "min": "16px", "max": "36px", "minViewport": "375px", "maxViewport": "1440px" }`
///    (auto-computes exact linear `clamp(min, slope_vw + intercept, max)`).
#[must_use]
pub fn format_fluid_clamp(resolved: &ResolvedToken, rem_base: f64) -> Option<String> {
    let ext = resolved.extensions.get(FLUID_EXT_KEY)?.as_object()?;
    let min_str = ext.get("min")?.as_str()?.trim();
    let max_str = ext.get("max")?.as_str()?.trim();
    if min_str.is_empty() || max_str.is_empty() {
        return None;
    }

    if let Some(pref) = ext.get("preferred").and_then(Value::as_str) {
        let pref_trimmed = pref.trim();
        if !pref_trimmed.is_empty() {
            return Some(format!("clamp({min_str}, {pref_trimmed}, {max_str})"));
        }
    }

    let min_vp = ext
        .get("minViewport")
        .and_then(Value::as_str)
        .and_then(|s| parse_len_to_px(s, rem_base))?;
    let max_vp = ext
        .get("maxViewport")
        .and_then(Value::as_str)
        .and_then(|s| parse_len_to_px(s, rem_base))?;
    let min_px = parse_len_to_px(min_str, rem_base)?;
    let max_px = parse_len_to_px(max_str, rem_base)?;

    let vp_span = max_vp - min_vp;
    if vp_span.abs() < f64::EPSILON || !vp_span.is_finite() {
        return None;
    }
    let base = if rem_base.is_finite() && rem_base > 0.0 {
        rem_base
    } else {
        16.0
    };
    let slope_vw = ((max_px - min_px) / vp_span) * 100.0;
    let intercept_rem = (min_px - (slope_vw / 100.0) * min_vp) / base;
    let slope_str = format_trim_float(slope_vw, 4);
    let intercept_abs = format_trim_float(intercept_rem.abs(), 4);
    let preferred = if intercept_rem >= 0.0 {
        format!("{intercept_abs}rem + {slope_str}vw")
    } else {
        format!("{slope_str}vw - {intercept_abs}rem")
    };
    Some(format!("clamp({min_str}, {preferred}, {max_str})"))
}

/// Returns the canonical CSS Color 4 System Color keyword if `resolved` carries a valid
/// `org.kento.forcedColors` extension.
#[must_use]
pub fn forced_color_for_token(resolved: &ResolvedToken) -> Option<&'static str> {
    let raw = resolved.extensions.get(FORCED_COLORS_EXT_KEY)?.as_str()?;
    canonical_system_color(raw)
}

fn parse_len_to_px(raw: &str, rem_base: f64) -> Option<f64> {
    let base = if rem_base.is_finite() && rem_base > 0.0 {
        rem_base
    } else {
        16.0
    };
    let s = raw.trim();
    if let Some(num) = s.strip_suffix("rem") {
        let v = num.trim().parse::<f64>().ok()?;
        if v.is_finite() {
            return Some(v * base);
        }
    } else if let Some(num) = s.strip_suffix("px") {
        let v = num.trim().parse::<f64>().ok()?;
        if v.is_finite() {
            return Some(v);
        }
    }
    None
}

fn format_trim_float(v: f64, decimals: usize) -> String {
    let formatted = format!("{v:.decimals$}");
    let trimmed = formatted.trim_end_matches('0').trim_end_matches('.');
    if trimmed.is_empty() || trimmed == "-0" {
        "0".to_owned()
    } else {
        trimmed.to_owned()
    }
}
