//! Built-in Tailwind CSS v3 JS/TS preset generator (`plugin = "tailwind-v3"`).
//!
//! Emits a typed `kentoPreset` exporting `theme.extend.{colors, spacing, fontFamily,
//! fontWeight, borderRadius, boxShadow, transitionDuration, transitionTimingFunction}`
//! ready to drop into `tailwind.config.ts` / `tailwind.config.js`.

use crate::ledger::{self, Emit, NameRule, Scope};
use crate::{filter, format_css_value, to_css_var_for_target};
use kento_core::{FontFamilyValue, TokenPath, TokenType, TypedValue};
use kento_plugin::{GenerateContext, GeneratedFile, Generator, PluginError};
use kento_resolver::ResolvedToken;
use serde_json::{Map, Value};

/// Built-in Tailwind CSS v3 preset generator (`plugin = "tailwind-v3"`).
pub struct TailwindV3Generator;

impl Generator for TailwindV3Generator {
    fn name(&self) -> &'static str {
        "tailwind-v3"
    }

    fn generate(&self, ctx: &GenerateContext<'_>) -> Result<Vec<GeneratedFile>, PluginError> {
        let contents = render_tailwind_v3(ctx)?;
        Ok(vec![GeneratedFile {
            path: ctx.target.output.clone(),
            contents,
        }])
    }
}

/// Renders a Tailwind CSS v3 TypeScript preset module from a resolved token graph.
#[allow(clippy::too_many_lines)]
pub fn render_tailwind_v3(ctx: &GenerateContext<'_>) -> Result<String, PluginError> {
    let mut colors = Map::new();
    let mut spacing = Map::new();
    let mut border_radius = Map::new();
    let mut font_size = Map::new();
    let mut font_family = Map::new();
    let mut font_weight = Map::new();
    let mut box_shadow = Map::new();
    let mut transition_duration = Map::new();
    let mut transition_timing = Map::new();

    for (path, resolved) in ctx.resolved {
        let raw_key = filter::transform_token_path_str(path, ctx.target);
        let value = if ctx.target.preserve_references {
            Value::String(format!("var({})", to_css_var_for_target(path, ctx.target)))
        } else {
            tailwind_v3_value(resolved)
        };

        match resolved.token_type {
            Some(TokenType::Color) => {
                let trimmed = raw_key.strip_prefix("color.").unwrap_or(&raw_key);
                if let Some(key) = insert_nested(&mut colors, trimmed, value) {
                    ledger::record(path, || {
                        Emit::new(colors_scope(), key).nested_access(theme_access)
                    });
                }
            }
            Some(TokenType::Dimension) => {
                if let Some(rest) = raw_key
                    .strip_prefix("radius.")
                    .or_else(|| raw_key.strip_prefix("borderRadius."))
                    .or_else(|| raw_key.strip_prefix("border.radius."))
                {
                    record_flat(path, "borderRadius", slug(rest));
                    border_radius.insert(slug(rest), value);
                } else if let Some(rest) = raw_key
                    .strip_prefix("font.size.")
                    .or_else(|| raw_key.strip_prefix("fontSize."))
                {
                    record_flat(path, "fontSize", slug(rest));
                    font_size.insert(slug(rest), value);
                } else {
                    let rest = raw_key.strip_prefix("spacing.").unwrap_or(&raw_key);
                    record_flat(path, "spacing", slug(rest));
                    spacing.insert(slug(rest), value);
                }
            }
            Some(TokenType::FontFamily) => {
                let rest = raw_key
                    .strip_prefix("font.family.")
                    .or_else(|| raw_key.strip_prefix("fontFamily."))
                    .or_else(|| raw_key.strip_prefix("font."))
                    .unwrap_or(&raw_key);
                record_flat(path, "fontFamily", slug(rest));
                font_family.insert(slug(rest), value);
            }
            Some(TokenType::FontWeight) => {
                let rest = raw_key
                    .strip_prefix("font.weight.")
                    .or_else(|| raw_key.strip_prefix("fontWeight."))
                    .unwrap_or(&raw_key);
                record_flat(path, "fontWeight", slug(rest));
                font_weight.insert(slug(rest), value);
            }
            Some(TokenType::Shadow) => {
                let rest = raw_key
                    .strip_prefix("shadow.")
                    .or_else(|| raw_key.strip_prefix("elevation."))
                    .unwrap_or(&raw_key);
                record_flat(path, "boxShadow", slug(rest));
                box_shadow.insert(slug(rest), value);
            }
            Some(TokenType::Duration) => {
                let rest = raw_key
                    .strip_prefix("motion.duration.")
                    .or_else(|| raw_key.strip_prefix("duration."))
                    .unwrap_or(&raw_key);
                record_flat(path, "transitionDuration", slug(rest));
                transition_duration.insert(slug(rest), value);
            }
            Some(TokenType::CubicBezier) => {
                let rest = raw_key
                    .strip_prefix("motion.easing.")
                    .or_else(|| raw_key.strip_prefix("easing."))
                    .unwrap_or(&raw_key);
                record_flat(path, "transitionTimingFunction", slug(rest));
                transition_timing.insert(slug(rest), value);
            }
            _ => {}
        }
    }

    let mut extend = Map::new();
    for (section, map) in [
        ("colors", colors),
        ("spacing", spacing),
        ("borderRadius", border_radius),
        ("fontSize", font_size),
        ("fontFamily", font_family),
        ("fontWeight", font_weight),
        ("boxShadow", box_shadow),
        ("transitionDuration", transition_duration),
        ("transitionTimingFunction", transition_timing),
    ] {
        if !map.is_empty() {
            extend.insert(section.to_owned(), Value::Object(map));
        }
    }

    let preset = serde_json::json!({
        "theme": {
            "extend": Value::Object(extend),
        }
    });
    let pretty = serde_json::to_string_pretty(&preset).map_err(|err| PluginError::Generation {
        plugin: "tailwind-v3".to_owned(),
        message: err.to_string(),
    })?;

    Ok(format!(
        "// Generated by Kento (Tailwind CSS v3 Preset) — do not edit manually\n\
         export const kentoPreset = {pretty} as const;\n\n\
         export default kentoPreset;\n"
    ))
}

/// `theme.extend.colors` is a nested object; every other section is a flat map.
fn colors_scope() -> Scope {
    Scope::file("theme.extend.colors").rule(NameRule::Nested)
}

fn theme_access(scope: &str, key: &str) -> String {
    let section = scope.strip_prefix("theme.extend.").unwrap_or(scope);
    let arg = serde_json::to_string(&format!("{section}.{key}")).unwrap_or_default();
    format!("theme({arg})")
}

fn record_flat(path: &TokenPath, section: &str, key: String) {
    ledger::record(path, || {
        let scope = Scope::file(format!("theme.extend.{section}"));
        let access = theme_access(&scope.label, &key);
        Emit::new(scope, key).access(access)
    });
}

fn tailwind_v3_value(resolved: &ResolvedToken) -> Value {
    if let Some(TypedValue::FontFamily(ff)) = &resolved.typed {
        let items: Vec<Value> = match ff {
            FontFamilyValue::Single(s) => vec![Value::String(s.clone())],
            FontFamilyValue::Stack(v) => v.iter().cloned().map(Value::String).collect(),
        };
        return Value::Array(items);
    }
    Value::String(format_css_value(resolved))
}

fn slug(raw: &str) -> String {
    raw.strip_suffix(".$root").unwrap_or(raw).replace('.', "-")
}

/// Inserts `value` and returns the dotted key it was actually written at.
fn insert_nested(root: &mut Map<String, Value>, dot_path: &str, value: Value) -> Option<String> {
    let trimmed = dot_path.strip_suffix(".$root").unwrap_or(dot_path);
    let segments: Vec<&str> = trimmed.split('.').filter(|s| !s.is_empty()).collect();
    if segments.is_empty() {
        return None;
    }

    let mut cursor = root;
    for (idx, seg) in segments.iter().enumerate() {
        let is_last = idx + 1 == segments.len();
        let here = segments[..=idx].join(".");
        if is_last {
            if let Some(Value::Object(existing)) = cursor.get_mut(*seg) {
                existing.insert("DEFAULT".to_owned(), value);
                return Some(format!("{here}.DEFAULT"));
            }
            cursor.insert((*seg).to_owned(), value);
            return Some(here);
        }

        let needs_wrap = matches!(cursor.get(*seg), Some(v) if !v.is_object());
        if needs_wrap && let Some(prev) = cursor.remove(*seg) {
            let mut obj = Map::new();
            obj.insert("DEFAULT".to_owned(), prev);
            cursor.insert((*seg).to_owned(), Value::Object(obj));
            ledger::relocate(colors_scope, &here, &format!("{here}.DEFAULT"));
        }

        cursor = cursor
            .entry((*seg).to_owned())
            .or_insert_with(|| Value::Object(Map::new()))
            .as_object_mut()
            .expect("inserted object");
    }
    None
}

#[allow(dead_code)]
fn _assert_path(_: &TokenPath) {}
