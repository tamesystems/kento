//! Built-in `UnoCSS` preset target generator (`plugin = "unocss"`, alias `"uno"`).
//!
//! Emits a zero-dependency TypeScript `UnoCSS` preset mapping resolved DTCG tokens into
//! `theme.colors`, `theme.spacing`, `theme.borderRadius`, `theme.fontFamily`,
//! `theme.fontSize`, `theme.boxShadow`, `theme.duration`, and `theme.easing`.

use crate::{
    filter, fluid, format_css_value, format_srgb_fallback, is_wide_gamut_color,
    to_css_var_for_target,
};
use kento_core::{TokenType, TypedValue};
use kento_plugin::{GenerateContext, GeneratedFile, Generator, PluginError};
use serde_json::{Map, Value};

/// Built-in `UnoCSS` preset generator (`plugin = "unocss"`).
pub struct UnoCssGenerator;

impl Generator for UnoCssGenerator {
    fn name(&self) -> &'static str {
        "unocss"
    }

    fn generate(&self, ctx: &GenerateContext<'_>) -> Result<Vec<GeneratedFile>, PluginError> {
        Ok(vec![GeneratedFile {
            path: ctx.target.output.clone(),
            contents: render_unocss(ctx),
        }])
    }
}

/// Renders a TypeScript `UnoCSS` preset from resolved Kento tokens.
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn render_unocss(ctx: &GenerateContext<'_>) -> String {
    let mut colors = Map::new();
    let mut spacing = Map::new();
    let mut border_radius = Map::new();
    let mut font_family = Map::new();
    let mut font_size = Map::new();
    let mut box_shadow = Map::new();
    let mut duration = Map::new();
    let mut easing = Map::new();

    for (path, resolved) in ctx.resolved {
        let key = filter::transform_token_path_str(path, ctx.target).replace('.', "-");
        let val = if ctx.target.preserve_references {
            format!("var({})", to_css_var_for_target(path, ctx.target))
        } else if let Some(clamp) = fluid::format_fluid_clamp(resolved, ctx.target.rem_base) {
            clamp
        } else if ctx.target.gamut_fallbacks
            && let Some(TypedValue::Color(c)) = &resolved.typed
            && is_wide_gamut_color(c)
        {
            format_srgb_fallback(c)
        } else {
            format_css_value(resolved)
        };

        let lower = path.as_str().to_ascii_lowercase();
        match resolved.token_type {
            Some(TokenType::Color) => {
                let short = key
                    .strip_prefix("color-")
                    .or_else(|| key.strip_prefix("colors-"))
                    .unwrap_or(&key);
                colors.insert(short.to_owned(), Value::String(val));
            }
            Some(TokenType::Dimension) => {
                if lower.contains("radius") || lower.contains("radii") {
                    let short = key
                        .strip_prefix("radius-")
                        .or_else(|| key.strip_prefix("border-radius-"))
                        .unwrap_or(&key);
                    border_radius.insert(short.to_owned(), Value::String(val));
                } else if lower.contains("font") && lower.contains("size") {
                    let short = key
                        .strip_prefix("font-size-")
                        .or_else(|| key.strip_prefix("typography-"))
                        .unwrap_or(&key);
                    font_size.insert(short.to_owned(), Value::String(val));
                } else {
                    let short = key
                        .strip_prefix("spacing-")
                        .or_else(|| key.strip_prefix("space-"))
                        .unwrap_or(&key);
                    spacing.insert(short.to_owned(), Value::String(val));
                }
            }
            Some(TokenType::FontFamily) => {
                let short = key
                    .strip_prefix("font-family-")
                    .or_else(|| key.strip_prefix("font-"))
                    .unwrap_or(&key);
                font_family.insert(short.to_owned(), Value::String(val));
            }
            Some(TokenType::Shadow) => {
                let short = key
                    .strip_prefix("shadow-")
                    .or_else(|| key.strip_prefix("elevation-"))
                    .unwrap_or(&key);
                box_shadow.insert(short.to_owned(), Value::String(val));
            }
            Some(TokenType::Duration) => {
                let short = key
                    .strip_prefix("motion-duration-")
                    .or_else(|| key.strip_prefix("duration-"))
                    .unwrap_or(&key);
                duration.insert(short.to_owned(), Value::String(val));
            }
            Some(TokenType::CubicBezier) => {
                let short = key
                    .strip_prefix("motion-easing-")
                    .or_else(|| key.strip_prefix("easing-"))
                    .unwrap_or(&key);
                easing.insert(short.to_owned(), Value::String(val));
            }
            _ => {}
        }
    }

    let mut theme = Map::new();
    for (k, map) in [
        ("colors", colors),
        ("spacing", spacing),
        ("borderRadius", border_radius),
        ("fontFamily", font_family),
        ("fontSize", font_size),
        ("boxShadow", box_shadow),
        ("duration", duration),
        ("easing", easing),
    ] {
        if !map.is_empty() {
            theme.insert(k.to_owned(), Value::Object(map));
        }
    }

    let theme_json =
        serde_json::to_string_pretty(&Value::Object(theme)).unwrap_or_else(|_| "{}".to_owned());

    format!(
        "// Generated by Kento (UnoCSS Preset) — do not edit manually\n\
         export const kentoUnoTheme = {theme_json} as const;\n\n\
         export function presetKento() {{\n\
         \x20\x20return {{\n\
         \x20\x20\x20\x20name: \"kento\",\n\
         \x20\x20\x20\x20theme: kentoUnoTheme,\n\
         \x20\x20}};\n\
         }}\n\n\
         export default presetKento;\n"
    )
}
