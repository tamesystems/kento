//! Built-in iOS Asset Catalog (`.xcassets`) Color Set target generator (`plugin = "xcassets"`).
//!
//! Emits an Apple `.xcassets` directory tree containing a root `Contents.json` and one
//! `<ColorName>.colorset/Contents.json` per color token, preserving wide-gamut `display-p3`
//! colors natively and combining `light` / `dark` / high-contrast resolver contexts into
//! Apple `appearances` entries.

use crate::{filter, is_wide_gamut_color};
use kento_color::ColorValue;
use kento_core::{Severity, TargetConfig, TokenPath, TypedValue};
use kento_plugin::{GenerateContext, GeneratedFile, Generator, PluginError};
use kento_resolver::{ResolvedToken, ResolverDocument, ResolverRunOutput};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// Built-in iOS Asset Catalog `.xcassets` generator (`plugin = "xcassets"`).
pub struct XcassetsGenerator;

impl Generator for XcassetsGenerator {
    fn name(&self) -> &'static str {
        "xcassets"
    }

    fn generate(&self, ctx: &GenerateContext<'_>) -> Result<Vec<GeneratedFile>, PluginError> {
        Ok(build_xcassets_files(
            ctx.target,
            ctx.resolved,
            &BTreeMap::new(),
        ))
    }
}

/// Generates a multi-context `.xcassets` catalog combining default (`any`), `dark`
/// (`luminosity: dark`), and high-contrast (`contrast: high`) appearances per color set.
#[must_use]
pub fn generate_multi_context_xcassets(
    base_ctx: &GenerateContext<'_>,
    doc: &ResolverDocument,
    base_contexts: &BTreeMap<String, String>,
    resolve: impl Fn(&BTreeMap<String, String>) -> ResolverRunOutput,
) -> Vec<GeneratedFile> {
    let mut appearances: BTreeMap<String, BTreeMap<TokenPath, ResolvedToken>> = BTreeMap::new();

    for (mod_name, modifier) in doc.modifiers_in_order() {
        let active_default = base_contexts
            .get(&mod_name)
            .or(modifier.default.as_ref())
            .cloned();

        for ctx_name in modifier.contexts.keys() {
            if active_default.as_deref() == Some(ctx_name.as_str()) {
                continue;
            }
            let mut inputs = base_contexts.clone();
            inputs.insert(mod_name.clone(), ctx_name.clone());
            let run = resolve(&inputs);
            if run
                .diagnostics
                .iter()
                .any(|d| d.severity == Severity::Error)
            {
                continue;
            }
            let filtered = filter::filter_resolved(&run.resolution.tokens, base_ctx.target);
            appearances.insert(ctx_name.clone(), filtered);
        }
    }

    build_xcassets_files(base_ctx.target, base_ctx.resolved, &appearances)
}

fn build_xcassets_files(
    target: &TargetConfig,
    base: &BTreeMap<TokenPath, ResolvedToken>,
    appearances: &BTreeMap<String, BTreeMap<TokenPath, ResolvedToken>>,
) -> Vec<GeneratedFile> {
    let root = &target.output;
    let mut files = vec![GeneratedFile {
        path: root.join("Contents.json"),
        contents: format!(
            "{}\n",
            serde_json::to_string_pretty(&json!({
                "info": {
                    "author": "kento",
                    "version": 1
                }
            }))
            .unwrap_or_default()
        ),
    }];

    let all_paths: BTreeSet<&TokenPath> = base
        .keys()
        .chain(appearances.values().flat_map(BTreeMap::keys))
        .collect();

    for path in all_paths {
        let base_color = base.get(path).and_then(|t| match &t.typed {
            Some(TypedValue::Color(c)) => Some(c),
            _ => None,
        });
        let Some(default_color) = base_color else {
            continue;
        };

        let mut color_entries = vec![json!({
            "color": xcassets_color_object(default_color),
            "idiom": "universal"
        })];

        for (ctx_name, ctx_tokens) in appearances {
            let clauses = appearances_for_context(ctx_name);
            if clauses.is_empty() {
                continue;
            }
            if let Some(TypedValue::Color(ctx_color)) =
                ctx_tokens.get(path).and_then(|t| t.typed.as_ref())
                && ctx_color != default_color
            {
                color_entries.push(json!({
                    "appearances": clauses,
                    "color": xcassets_color_object(ctx_color),
                    "idiom": "universal"
                }));
            }
        }

        let colorset_name = xcassets_colorset_name(path, target);
        let payload = json!({
            "colors": color_entries,
            "info": {
                "author": "kento",
                "version": 1
            }
        });
        files.push(GeneratedFile {
            path: root
                .join(format!("{colorset_name}.colorset"))
                .join("Contents.json"),
            contents: format!(
                "{}\n",
                serde_json::to_string_pretty(&payload).unwrap_or_default()
            ),
        });
    }

    files
}

fn appearances_for_context(ctx_name: &str) -> Vec<Value> {
    let lower = ctx_name.to_ascii_lowercase();
    let mut clauses = Vec::new();
    let is_dark =
        lower == "dark" || lower.contains("dark") || lower.ends_with("-night") || lower == "night";
    let is_high_contrast = lower.contains("high-contrast")
        || lower.contains("high_contrast")
        || lower == "hc"
        || lower.starts_with("hc-")
        || lower.ends_with("-hc")
        || lower.contains("-hc-");

    if is_dark {
        clauses.push(json!({
            "appearance": "luminosity",
            "value": "dark"
        }));
    }
    if is_high_contrast {
        clauses.push(json!({
            "appearance": "contrast",
            "value": "high"
        }));
    }
    clauses
}

fn xcassets_color_object(color: &ColorValue) -> Value {
    let alpha = format!("{:.4}", color.alpha.clamp(0.0, 1.0));
    if is_wide_gamut_color(color)
        && let Ok([r, g, b]) = to_display_p3(color)
    {
        return json!({
            "color-space": "display-p3",
            "components": {
                "alpha": alpha,
                "blue": format!("{:.4}", b.clamp(0.0, 1.0)),
                "green": format!("{:.4}", g.clamp(0.0, 1.0)),
                "red": format!("{:.4}", r.clamp(0.0, 1.0))
            }
        });
    }

    let [r, g, b] = color.to_srgb_gamut_mapped().unwrap_or([0.0, 0.0, 0.0]);
    json!({
        "color-space": "srgb",
        "components": {
            "alpha": alpha,
            "blue": format!("{:.4}", b.clamp(0.0, 1.0)),
            "green": format!("{:.4}", g.clamp(0.0, 1.0)),
            "red": format!("{:.4}", r.clamp(0.0, 1.0))
        }
    })
}

/// Converts a DTCG color into Display-P3 gamma-encoded RGB via `to_srgb()` -> linear sRGB -> XYZ D65 -> linear P3 -> P3 gamma.
fn to_display_p3(color: &ColorValue) -> Result<[f64; 3], kento_color::ColorError> {
    if color.color_space == kento_color::ColorSpace::DisplayP3 {
        color.validate()?;
        return Ok(color
            .components
            .map(kento_color::ColorComponent::as_f64_or_zero));
    }

    // `to_srgb()` preserves unbounded extended-range sRGB, so wide-gamut colors convert losslessly to Display P3.
    let [sr, sg, sb] = color.to_srgb()?;
    let lr = srgb_to_linear(sr);
    let lg = srgb_to_linear(sg);
    let lb = srgb_to_linear(sb);

    // Linear sRGB -> Linear Display P3 (CSS Color 4 exact matrix product: XYZ_to_P3 * sRGB_to_XYZ)
    let pr = 0.822_462_0 * lr + 0.177_538_0 * lg;
    let pg = 0.033_194_2 * lr + 0.966_805_8 * lg;
    let pb = 0.017_082_6 * lr + 0.072_397_4 * lg + 0.910_520_0 * lb;

    Ok([linear_to_srgb(pr), linear_to_srgb(pg), linear_to_srgb(pb)])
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

fn xcassets_colorset_name(path: &TokenPath, target: &TargetConfig) -> String {
    let raw = filter::transform_token_path_str(path, target);
    let trimmed = raw.strip_prefix("color.").unwrap_or(&raw);
    let mut out = String::new();
    let mut cap_next = true;
    for ch in trimmed.chars() {
        if ch.is_ascii_alphanumeric() {
            if cap_next {
                out.push(ch.to_ascii_uppercase());
            } else {
                out.push(ch);
            }
            cap_next = false;
        } else {
            cap_next = true;
        }
    }
    if out.is_empty() {
        "TokenColor".to_owned()
    } else {
        out
    }
}
