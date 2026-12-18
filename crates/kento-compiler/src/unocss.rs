//! Built-in `UnoCSS` preset target generator (`plugin = "unocss"`, alias `"uno"`).
//!
//! Emits a zero-dependency TypeScript `UnoCSS` preset mapping resolved DTCG tokens into
//! `theme.colors`, `theme.spacing`, `theme.borderRadius`, `theme.fontFamily`,
//! `theme.fontSize`, `theme.boxShadow`, `theme.duration`, and `theme.easing`. With
//! `roles = true`, dimensions also reach `theme.letterSpacing`, `theme.lineHeight`,
//! `theme.lineWidth`, `theme.blur` and `theme.breakpoints`.

use crate::ledger::{self, Emit, Scope};
use crate::{
    filter, fluid, format_css_value, format_srgb_fallback, is_wide_gamut_color,
    to_css_var_for_target,
};
use kento_core::{TokenRole, TokenType, TypedValue};
use kento_plugin::{GenerateContext, GeneratedFile, Generator, PluginError};
use kento_resolver::ResolvedToken;
use serde_json::{Map, Value};
use std::collections::BTreeMap;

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

fn record_theme_key(
    path: &kento_core::TokenPath,
    resolved: &ResolvedToken,
    changes: bool,
    section: &str,
    key: &str,
) {
    ledger::record(path, || {
        let quoted = serde_json::to_string(key).unwrap_or_default();
        Emit::new(Scope::file(format!("theme.{section}")), key)
            .access(format!("kentoUnoTheme.{section}[{quoted}]"))
            .role(resolved.token_type, resolved.role, changes)
    });
}

/// `theme` sections in the order they are written. The ones after `easing` are only filled
/// with `roles = true`.
const SECTIONS: [&str; 13] = [
    "colors",
    "spacing",
    "borderRadius",
    "fontFamily",
    "fontSize",
    "boxShadow",
    "duration",
    "easing",
    "letterSpacing",
    "lineHeight",
    "lineWidth",
    "blur",
    "breakpoints",
];

/// The `theme` section of a token and the leading groups its key drops there. `None` for
/// tokens the preset does not carry.
fn uno_section(
    path: &kento_core::TokenPath,
    resolved: &ResolvedToken,
    by_role: bool,
) -> Option<(&'static str, &'static [&'static str])> {
    let radius: &[&str] = &["radius-", "border-radius-"];
    let font_size: &[&str] = &["font-size-", "typography-"];
    let spacing: &[&str] = &["spacing-", "space-"];
    Some(match resolved.token_type? {
        TokenType::Color => ("colors", &["color-", "colors-"]),
        TokenType::Dimension if by_role => match resolved.role {
            TokenRole::Radius => ("borderRadius", radius),
            TokenRole::FontSize => ("fontSize", font_size),
            TokenRole::LetterSpacing => ("letterSpacing", &["letter-spacing-", "tracking-"]),
            TokenRole::LineHeight => ("lineHeight", &["line-height-", "leading-"]),
            TokenRole::BorderWidth => ("lineWidth", &["border-width-", "stroke-width-"]),
            TokenRole::Blur => ("blur", &["blur-"]),
            TokenRole::Breakpoint => ("breakpoints", &["breakpoint-", "breakpoints-", "screens-"]),
            _ => ("spacing", spacing),
        },
        TokenType::Dimension => {
            let lower = path.as_str().to_ascii_lowercase();
            if lower.contains("radius") || lower.contains("radii") {
                ("borderRadius", radius)
            } else if lower.contains("font") && lower.contains("size") {
                ("fontSize", font_size)
            } else {
                ("spacing", spacing)
            }
        }
        TokenType::FontFamily => ("fontFamily", &["font-family-", "font-"]),
        TokenType::Shadow => ("boxShadow", &["shadow-", "elevation-"]),
        TokenType::Duration => ("duration", &["motion-duration-", "duration-"]),
        TokenType::CubicBezier => ("easing", &["motion-easing-", "easing-"]),
        _ => return None,
    })
}

/// Whether `roles = true` would put this token in another `theme` section.
pub(crate) fn roles_change(path: &kento_core::TokenPath, resolved: &ResolvedToken) -> bool {
    uno_section(path, resolved, true).map(|(section, _)| section)
        != uno_section(path, resolved, false).map(|(section, _)| section)
}

/// Renders a TypeScript `UnoCSS` preset from resolved Kento tokens.
#[must_use]
pub fn render_unocss(ctx: &GenerateContext<'_>) -> String {
    let mut sections: BTreeMap<&'static str, Map<String, Value>> = BTreeMap::new();

    for (path, resolved) in ctx.resolved {
        let Some((section, groups)) = uno_section(path, resolved, ctx.target.roles) else {
            continue;
        };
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
        let short = groups
            .iter()
            .find_map(|group| key.strip_prefix(group))
            .unwrap_or(&key);
        let changes = !ctx.target.roles && roles_change(path, resolved);
        record_theme_key(path, resolved, changes, section, short);
        sections
            .entry(section)
            .or_default()
            .insert(short.to_owned(), Value::String(val));
    }

    let mut theme = Map::new();
    for section in SECTIONS {
        if let Some(map) = sections.remove(section) {
            theme.insert(section.to_owned(), Value::Object(map));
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
