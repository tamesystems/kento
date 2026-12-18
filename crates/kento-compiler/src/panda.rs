//! Built-in Panda CSS preset generator (`plugin = "panda"`, alias `"pandacss"`).
//!
//! Emits a typed TypeScript module exporting `tokens` (for `defineTokens`) and, when
//! `contexts = true` on a resolver project, `semanticTokens` mapping context-varying tokens
//! to Panda conditional objects (`{ value: { base: '...', _dark: '...', _highContrast: '...' } }`).

use crate::ledger::{self, Emit, NameRule, Scope};
use crate::{filter, fluid, format_css_value, format_srgb_fallback, is_wide_gamut_color};
use kento_core::{Severity, TargetConfig, TokenPath, TokenRole, TokenType, TypedValue, role};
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
        let contents = render_panda(ctx.target, ctx.resolved, &Contexts::new());
        Ok(vec![GeneratedFile {
            path: ctx.target.output.clone(),
            contents,
        }])
    }
}

/// The tokens of each non-default context, keyed by `(context, axis)`. The context names the
/// condition; the axis says whose it is, so `dark` on two axes stays two entries until the
/// condition key is written, where the ledger sees one key with two owners.
type Contexts = BTreeMap<(String, String), BTreeMap<TokenPath, ResolvedToken>>;

/// Generates multi-context Panda CSS `tokens` + `semanticTokens` from a resolver project.
#[must_use]
pub(crate) fn multi_context_panda(
    base_ctx: &GenerateContext<'_>,
    doc: &ResolverDocument,
    base_contexts: &BTreeMap<String, String>,
    resolve: impl Fn(&BTreeMap<String, String>) -> ResolverRunOutput,
) -> GeneratedFile {
    let mut theme_contexts = Contexts::new();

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
            theme_contexts.insert((ctx_name.clone(), mod_name.clone()), filtered);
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
    extra_contexts: &Contexts,
) -> String {
    let mut static_tokens = Map::new();
    let mut semantic_tokens = Map::new();

    let all_paths: BTreeSet<&TokenPath> = base
        .keys()
        .chain(extra_contexts.values().flat_map(BTreeMap::keys))
        .collect();

    let mut conditions_seen: BTreeSet<(&str, &str)> = BTreeSet::new();
    for path in all_paths {
        let Some(base_tok) = base.get(path) else {
            note_context_only(path, extra_contexts);
            continue;
        };
        let base_val = panda_value(base_tok, target);
        let (category, segs) = panda_placement(path, base_tok, target, target.roles);
        let changes = !target.roles && roles_change(path, base_tok, target);
        let seen = |emit: Emit| emit.role(base_tok.token_type, base_tok.role, changes);

        let mut overrides: Vec<(String, String)> = Vec::new();
        // The tokens whose values are written as overrides under the baseline's key.
        let mut written: Vec<(&str, &ResolvedToken)> = Vec::new();
        for ((ctx_name, axis), ctx_map) in extra_contexts {
            if let Some(ctx_tok) = ctx_map.get(path) {
                let ctx_val = panda_value(ctx_tok, target);
                if ctx_val != base_val {
                    let condition = panda_condition(ctx_name);
                    // Two contexts behind one condition key (two spellings on one axis, or
                    // one name on two axes): the later value replaces the earlier one in
                    // this token's object. Noted once per context of an axis.
                    if conditions_seen.insert((axis.as_str(), ctx_name.as_str())) {
                        ledger::reserve_for(&format!("{axis}={ctx_name}"), || {
                            (
                                Scope::file("semanticTokens condition keys"),
                                condition.clone(),
                                "a generated condition key",
                            )
                        });
                    }
                    overrides.push((condition, ctx_val));
                    written.push((ctx_name, ctx_tok));
                }
            }
        }

        if overrides.is_empty() {
            let entry = json!({ "value": base_val });
            let cat_obj = static_tokens
                .entry(category.to_owned())
                .or_insert_with(|| Value::Object(Map::new()));
            if let Some(map) = cat_obj.as_object_mut() {
                let scope = || panda_scope("tokens", category);
                let key = insert_nested(map, &segs, entry, &scope);
                record_lookup(path, category, &key);
                ledger::record(path, || {
                    seen(Emit::new(scope(), key).nested_access(token_access))
                });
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
                let scope = || panda_scope("semanticTokens", category);
                let key = insert_nested(map, &segs, entry, &scope);
                record_lookup(path, category, &key);
                ledger::record(path, || {
                    seen(Emit::new(scope(), key).nested_access(token_access))
                });
                for (ctx_name, ctx_tok) in written {
                    ledger::role_seen(path, ctx_name, ctx_tok.token_type, ctx_tok.role, changes);
                }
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

/// A condition overrides a token's `base` value; a token only a context defines has none.
fn note_context_only(path: &TokenPath, extra_contexts: &Contexts) {
    if let Some(((ctx_name, axis), _)) = extra_contexts
        .iter()
        .find(|(_, map)| map.contains_key(path))
    {
        ledger::unplaced(
            path,
            &format!("{axis}={ctx_name}"),
            "`base` value in `tokens` or `semanticTokens`",
        );
    }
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

/// `tokens` and `semanticTokens` are separate objects but share one consumer lookup,
/// `token("<category>.<key>")`. The lookup itself is recorded, so two tokens behind one
/// lookup (one in each export) are a collision instead of a silent ambiguity.
fn record_lookup(path: &TokenPath, category: &str, key: &str) {
    ledger::record(path, || {
        Emit::new(Scope::file("token() lookups"), panda_name(category, key))
    });
}

/// The name Panda gives the token written at `key` of `category`: the dotted key without
/// its `DEFAULT` segments, wherever they are. So `a.DEFAULT.b` is `a.b`, exactly like a token
/// written at `a.b`, and a leaf promoted to `a.DEFAULT` (or again to `a.DEFAULT.DEFAULT`)
/// keeps the name `a`.
fn panda_name(category: &str, key: &str) -> String {
    let mut name = category.to_owned();
    for segment in key.split('.').filter(|segment| *segment != "DEFAULT") {
        name.push('.');
        name.push_str(segment);
    }
    name
}

/// Where a token goes: its Panda category and its key segments inside it.
fn panda_placement(
    path: &TokenPath,
    tok: &ResolvedToken,
    target: &TargetConfig,
    by_role: bool,
) -> (&'static str, Vec<String>) {
    if by_role {
        let category = panda_role_category(tok.role);
        (
            category,
            panda_segments(path, category, target, Some(tok.role)),
        )
    } else {
        let category = panda_category(path, tok.token_type);
        (category, panda_segments(path, category, target, None))
    }
}

/// Whether `roles = true` would place this token differently.
pub(crate) fn roles_change(path: &TokenPath, tok: &ResolvedToken, target: &TargetConfig) -> bool {
    panda_placement(path, tok, target, true) != panda_placement(path, tok, target, false)
}

/// The Panda category of a token role. Roles Panda has no category for share `sizes`, the
/// category untyped tokens already use.
fn panda_role_category(role: TokenRole) -> &'static str {
    match role {
        TokenRole::Color => "colors",
        TokenRole::Radius => "radii",
        TokenRole::FontSize => "fontSizes",
        TokenRole::BorderWidth => "borderWidths",
        TokenRole::Spacing => "spacing",
        TokenRole::LetterSpacing => "letterSpacings",
        TokenRole::Blur => "blurs",
        TokenRole::Breakpoint => "breakpoints",
        TokenRole::LineHeight => "lineHeights",
        TokenRole::Opacity | TokenRole::OpacityPercent => "opacity",
        TokenRole::ZIndex => "zIndex",
        TokenRole::FontWeight => "fontWeights",
        TokenRole::FontFamily => "fonts",
        TokenRole::Shadow => "shadows",
        TokenRole::Duration => "durations",
        TokenRole::Easing => "easings",
        TokenRole::Border => "borders",
        TokenRole::Gradient => "gradients",
        _ => "sizes",
    }
}

/// The category guessed from path substrings: the output when `roles` is off.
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

fn panda_segments(
    path: &TokenPath,
    category: &str,
    target: &TargetConfig,
    role: Option<TokenRole>,
) -> Vec<String> {
    let transformed = filter::transform_token_path_str(path, target);
    let mut segs: Vec<String> = transformed
        .split('.')
        .filter(|s| !s.is_empty() && *s != "$root")
        .map(ToOwned::to_owned)
        .collect();
    if segs.len() > 1 {
        let first = segs[0].to_ascii_lowercase();
        let redundant = match role {
            // The leading group repeats the category when it spells the role.
            Some(role) => role.path_words().contains(
                &role::path_segment_words(&segs[0])
                    .concat()
                    .concat()
                    .as_str(),
            ),
            None => {
                (category == "colors" && (first == "color" || first == "colors"))
                    || (category == "spacing" && (first == "spacing" || first == "space"))
                    || (category == "radii" && (first == "radius" || first == "radii"))
                    || (category == "shadows" && (first == "shadow" || first == "shadows"))
            }
        };
        if redundant {
            segs.remove(0);
        }
    }
    if segs.is_empty() {
        segs.push("DEFAULT".to_owned());
    }
    segs
}

/// One Panda category object (`tokens.colors`, `semanticTokens.spacing`, ...).
fn panda_scope(export: &str, category: &str) -> Scope {
    Scope::file(format!("{export}.{category}"))
        .rule(NameRule::Nested)
        .leaf_marker("value")
}

/// `token("colors.brand.500")`, by the name Panda gives the token (see [`panda_name`]).
fn token_access(scope: &str, key: &str) -> String {
    let category = scope.rsplit('.').next().unwrap_or(scope);
    let arg = serde_json::to_string(&panda_name(category, key)).unwrap_or_default();
    format!("token({arg})")
}

/// Inserts `leaf_val` and returns the dotted key it was actually written at.
fn insert_nested(
    root: &mut Map<String, Value>,
    segs: &[String],
    leaf_val: Value,
    scope: &impl Fn() -> Scope,
) -> String {
    if segs.is_empty() {
        return String::new();
    }
    let mut cur = root;
    for (idx, seg) in segs[..segs.len() - 1].iter().enumerate() {
        let promote = cur
            .get(seg)
            .is_some_and(|v| v.as_object().is_some_and(|o| o.contains_key("value")));
        if promote && let Some(existing) = cur.remove(seg) {
            let mut w = Map::new();
            w.insert("DEFAULT".to_owned(), existing);
            cur.insert(seg.clone(), Value::Object(w));
            let here = segs[..=idx].join(".");
            ledger::relocate(scope, &here, &format!("{here}.DEFAULT"));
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
    let here = segs.join(".");
    if let Some(existing) = cur.get_mut(leaf)
        && let Some(obj) = existing.as_object_mut()
        && !obj.contains_key("value")
    {
        obj.insert("DEFAULT".to_owned(), leaf_val);
        format!("{here}.DEFAULT")
    } else {
        cur.insert(leaf.clone(), leaf_val);
        here
    }
}

/// Generates multi-context Panda CSS `tokens` + `semanticTokens` from a resolver project.
///
/// # Errors
/// [`CompileError::ContextResolution`](crate::CompileError::ContextResolution) when a modifier
/// context fails to resolve: the output would silently lack it.
pub fn generate_multi_context_panda(
    base_ctx: &GenerateContext<'_>,
    doc: &ResolverDocument,
    base_contexts: &BTreeMap<String, String>,
    resolve: impl Fn(&BTreeMap<String, String>) -> ResolverRunOutput,
) -> Result<GeneratedFile, crate::CompileError> {
    crate::require_contexts(base_contexts, resolve, |resolve| {
        multi_context_panda(base_ctx, doc, base_contexts, resolve)
    })
}
