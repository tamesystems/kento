//! Built-in Panda CSS preset generator (`plugin = "panda"`, alias `"pandacss"`).
//!
//! Emits a typed TypeScript module exporting `tokens` (for `defineTokens`) and, when
//! `contexts = true` on a resolver project, `semanticTokens` mapping context-varying tokens
//! to Panda conditional objects (`{ value: { base: '...', _dark: '...', _highContrast: '...' } }`).

use crate::{filter, fluid, format_css_value, format_srgb_fallback, is_wide_gamut_color};
use kento_core::{Severity, TargetConfig, TokenPath, TokenType, TypedValue};
use kento_plugin::{GenerateContext, GeneratedFile, Generator, PluginError};
use kento_resolver::{ResolvedToken, ResolverDocument, ResolverRunOutput};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// Built-in Panda CSS generator (`plugin = "panda"`).
pub struct PandaGenerator;

impl Generator for PandaGenerator {
    fn name(&self) -> &'static str {
        "panda"
    }

    fn generate(&self, ctx: &GenerateContext<'_>) -> Result<Vec<GeneratedFile>, PluginError> {
        let contents = render_panda(ctx.target, ctx.resolved, &BTreeMap::new());
        Ok(vec![GeneratedFile {
            path: ctx.target.output.clone(),
            contents,
        }])
    }
}

/// Generates multi-context Panda CSS `tokens` + `semanticTokens` from a resolver project.
#[must_use]
pub fn generate_multi_context_panda(
    base_ctx: &GenerateContext<'_>,
    doc: &ResolverDocument,
    base_contexts: &BTreeMap<String, String>,
    resolve: impl Fn(&BTreeMap<String, String>) -> ResolverRunOutput,
) -> GeneratedFile {
    let mut theme_contexts: BTreeMap<String, BTreeMap<TokenPath, ResolvedToken>> = BTreeMap::new();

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
            theme_contexts.insert(ctx_name.clone(), filtered);
        }
    }

    let contents = render_panda(base_ctx.target, base_ctx.resolved, &theme_contexts);
    GeneratedFile {
        path: base_ctx.target.output.clone(),
        contents,
    }
}

fn render_panda(
    target: &TargetConfig,
    base: &BTreeMap<TokenPath, ResolvedToken>,
    extra_contexts: &BTreeMap<String, BTreeMap<TokenPath, ResolvedToken>>,
) -> String {
    let mut static_tokens = Map::new();
    let mut semantic_tokens = Map::new();

    let all_paths: BTreeSet<&TokenPath> = base
        .keys()
        .chain(extra_contexts.values().flat_map(BTreeMap::keys))
        .collect();

    for path in all_paths {
        let Some(base_tok) = base.get(path) else {
            continue;
        };
        let base_val = panda_value(base_tok, target);
        let category = panda_category(path, base_tok.token_type);
        let segs = panda_segments(path, category, target);

        let mut overrides: Vec<(String, String)> = Vec::new();
        for (ctx_name, ctx_map) in extra_contexts {
            if let Some(ctx_tok) = ctx_map.get(path) {
                let ctx_val = panda_value(ctx_tok, target);
                if ctx_val != base_val {
                    overrides.push((panda_condition(ctx_name), ctx_val));
                }
            }
        }

        if overrides.is_empty() {
            let entry = json!({ "value": base_val });
            let cat_obj = static_tokens
                .entry(category.to_owned())
                .or_insert_with(|| Value::Object(Map::new()));
            if let Some(map) = cat_obj.as_object_mut() {
                insert_nested(map, &segs, entry);
            }
        } else {
            let mut cond_map = Map::new();
            cond_map.insert("base".to_owned(), Value::String(base_val));
            for (cond, val) in overrides {
                cond_map.insert(cond, Value::String(val));
            }
            let entry = json!({ "value": Value::Object(cond_map) });
            let cat_obj = semantic_tokens
                .entry(category.to_owned())
                .or_insert_with(|| Value::Object(Map::new()));
            if let Some(map) = cat_obj.as_object_mut() {
                insert_nested(map, &segs, entry);
            }
        }
    }

    let tokens_json = serde_json::to_string_pretty(&Value::Object(static_tokens))
        .unwrap_or_else(|_| "{}".to_owned());
    let semantic_json = serde_json::to_string_pretty(&Value::Object(semantic_tokens))
        .unwrap_or_else(|_| "{}".to_owned());

    format!(
        "// Generated by Kento (Panda CSS) — do not edit manually\n\
         export const tokens = {tokens_json} as const;\n\n\
         export const semanticTokens = {semantic_json} as const;\n\n\
         export const kentoPandaPreset = {{\n\
         \x20\x20name: \"kento\",\n\
         \x20\x20theme: {{\n\
         \x20\x20\x20\x20extend: {{\n\
         \x20\x20\x20\x20\x20\x20tokens,\n\
         \x20\x20\x20\x20\x20\x20semanticTokens,\n\
         \x20\x20\x20\x20}},\n\
         \x20\x20}},\n\
         }} as const;\n\n\
         export default kentoPandaPreset;\n"
    )
}

fn panda_value(resolved: &ResolvedToken, target: &TargetConfig) -> String {
    if let Some(clamp) = fluid::format_fluid_clamp(resolved, target.rem_base) {
        return clamp;
    }
    if target.gamut_fallbacks
        && let Some(TypedValue::Color(c)) = &resolved.typed
        && is_wide_gamut_color(c)
    {
        return format_srgb_fallback(c);
    }
    format_css_value(resolved)
}

fn panda_category(path: &TokenPath, token_type: Option<TokenType>) -> &'static str {
    let raw = path.as_str().to_ascii_lowercase();
    match token_type {
        Some(TokenType::Color) => "colors",
        Some(TokenType::Dimension) => {
            if raw.contains("radius") || raw.contains("radii") {
                "radii"
            } else if raw.contains("font") && raw.contains("size") {
                "fontSizes"
            } else if raw.contains("border") && raw.contains("width") {
                "borderWidths"
            } else if raw.contains("spacing") || raw.contains("space") {
                "spacing"
            } else {
                "sizes"
            }
        }
        Some(TokenType::FontFamily) => "fonts",
        Some(TokenType::FontWeight) => "fontWeights",
        Some(TokenType::Shadow) => "shadows",
        Some(TokenType::Duration) => "durations",
        Some(TokenType::CubicBezier) => "easings",
        Some(TokenType::Border) => "borders",
        Some(TokenType::Gradient) => "gradients",
        Some(TokenType::Number) => {
            if raw.contains("opacity") {
                "opacity"
            } else if raw.contains("zindex") || raw.contains("z-index") {
                "zIndex"
            } else if raw.contains("lineheight") || raw.contains("line-height") {
                "lineHeights"
            } else {
                "sizes"
            }
        }
        _ => "sizes",
    }
}

fn panda_condition(ctx_name: &str) -> String {
    let lower = ctx_name.to_ascii_lowercase();
    match lower.as_str() {
        "dark" => "_dark".to_owned(),
        "light" => "_light".to_owned(),
        "high-contrast" | "hc" => "_highContrast".to_owned(),
        _ => {
            let mut out = String::from("_");
            let mut cap = false;
            for ch in lower.chars() {
                if ch.is_ascii_alphanumeric() {
                    if cap {
                        out.push(ch.to_ascii_uppercase());
                        cap = false;
                    } else {
                        out.push(ch);
                    }
                } else {
                    cap = true;
                }
            }
            out
        }
    }
}

fn panda_segments(path: &TokenPath, category: &str, target: &TargetConfig) -> Vec<String> {
    let transformed = filter::transform_token_path_str(path, target);
    let mut segs: Vec<String> = transformed
        .split('.')
        .filter(|s| !s.is_empty() && *s != "$root")
        .map(ToOwned::to_owned)
        .collect();
    if segs.len() > 1 {
        let first = segs[0].to_ascii_lowercase();
        let redundant = (category == "colors" && (first == "color" || first == "colors"))
            || (category == "spacing" && (first == "spacing" || first == "space"))
            || (category == "radii" && (first == "radius" || first == "radii"))
            || (category == "shadows" && (first == "shadow" || first == "shadows"));
        if redundant {
            segs.remove(0);
        }
    }
    if segs.is_empty() {
        segs.push("DEFAULT".to_owned());
    }
    segs
}

fn insert_nested(root: &mut Map<String, Value>, segs: &[String], leaf_val: Value) {
    if segs.is_empty() {
        return;
    }
    let mut cur = root;
    for seg in &segs[..segs.len() - 1] {
        let promote = cur
            .get(seg)
            .is_some_and(|v| v.as_object().is_some_and(|o| o.contains_key("value")));
        if promote && let Some(existing) = cur.remove(seg) {
            let mut w = Map::new();
            w.insert("DEFAULT".to_owned(), existing);
            cur.insert(seg.clone(), Value::Object(w));
        }
        let entry = cur
            .entry(seg.clone())
            .or_insert_with(|| Value::Object(Map::new()));
        if !entry.is_object() {
            *entry = Value::Object(Map::new());
        }
        cur = entry.as_object_mut().expect("object");
    }
    let leaf = &segs[segs.len() - 1];
    if let Some(existing) = cur.get_mut(leaf)
        && let Some(obj) = existing.as_object_mut()
        && !obj.contains_key("value")
    {
        obj.insert("DEFAULT".to_owned(), leaf_val);
    } else {
        cur.insert(leaf.clone(), leaf_val);
    }
}
