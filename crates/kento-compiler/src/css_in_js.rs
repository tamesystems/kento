//! Built-in typed CSS-in-JS target generators:
//! - **`StyleX`** (`plugin = "stylex"`): emits `stylex.defineVars(...)` + `stylex.createTheme(...)`
//! - **vanilla-extract** (`plugin = "vanilla-extract"`): emits `createThemeContract(...)` + `createTheme(...)`

use crate::ledger::{self, Emit, NameRule, Scope};
use crate::{filter, format_css_value, format_srgb_fallback, is_wide_gamut_color};
use kento_core::{Severity, TargetConfig, TokenPath, TypedValue};
use kento_plugin::{GenerateContext, GeneratedFile, Generator, PluginError};
use kento_resolver::{ResolvedToken, ResolverDocument, ResolverRunOutput};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::fmt::Write as _;

/// Built-in Meta `StyleX` generator (`plugin = "stylex"`).
pub struct StylexGenerator;

impl Generator for StylexGenerator {
    fn name(&self) -> &'static str {
        "stylex"
    }

    fn generate(&self, ctx: &GenerateContext<'_>) -> Result<Vec<GeneratedFile>, PluginError> {
        let contents = render_stylex(ctx.resolved, ctx.target, &Themes::new())?;
        Ok(vec![GeneratedFile {
            path: ctx.target.output.clone(),
            contents,
        }])
    }
}

/// Built-in vanilla-extract generator (`plugin = "vanilla-extract"`).
pub struct VanillaExtractGenerator;

impl Generator for VanillaExtractGenerator {
    fn name(&self) -> &'static str {
        "vanilla-extract"
    }

    fn generate(&self, ctx: &GenerateContext<'_>) -> Result<Vec<GeneratedFile>, PluginError> {
        let contents = render_vanilla_extract(ctx.resolved, ctx.target, "default", &Themes::new())?;
        Ok(vec![GeneratedFile {
            path: ctx.target.output.clone(),
            contents,
        }])
    }
}

/// Generates a multi-context `StyleX` `.stylex.ts` module with `stylex.defineVars` and
/// `stylex.createTheme` for each non-default modifier context.
pub(crate) fn multi_context_stylex(
    base_ctx: &GenerateContext<'_>,
    doc: &ResolverDocument,
    base_contexts: &BTreeMap<String, String>,
    resolve: impl Fn(&BTreeMap<String, String>) -> ResolverRunOutput,
) -> Result<GeneratedFile, PluginError> {
    let overrides = collect_context_overrides(base_ctx, doc, base_contexts, resolve, false);
    let contents = render_stylex(base_ctx.resolved, base_ctx.target, &overrides)?;
    Ok(GeneratedFile {
        path: base_ctx.target.output.clone(),
        contents,
    })
}

/// Generates a multi-context vanilla-extract `.css.ts` module with `createThemeContract`
/// and one `createTheme` export per modifier context.
pub(crate) fn multi_context_vanilla_extract(
    base_ctx: &GenerateContext<'_>,
    doc: &ResolverDocument,
    base_contexts: &BTreeMap<String, String>,
    resolve: impl Fn(&BTreeMap<String, String>) -> ResolverRunOutput,
) -> Result<GeneratedFile, PluginError> {
    let default_name = doc
        .modifiers_in_order()
        .first()
        .and_then(|(mod_name, m)| base_contexts.get(mod_name).or(m.default.as_ref()).cloned())
        .unwrap_or_else(|| "default".to_owned());

    let themes = collect_context_overrides(base_ctx, doc, base_contexts, resolve, true);
    let contents =
        render_vanilla_extract(base_ctx.resolved, base_ctx.target, &default_name, &themes)?;
    Ok(GeneratedFile {
        path: base_ctx.target.output.clone(),
        contents,
    })
}

/// The tokens of each context, keyed by `(theme label, "axis=context")`. The label names the
/// export; the second part says which context it came from, so two contexts whose labels
/// coincide (`one` + `two_dark` and `one_two` + `dark`) stay two entries until they are
/// written, where the ledger sees one export name with two owners.
type Themes = BTreeMap<(String, String), BTreeMap<TokenPath, ResolvedToken>>;

/// Splits a context's tokens into those the default context also declares and the rest,
/// which have no declaration to override; the rest are reported through the ledger.
fn declared_in_base(
    base: &BTreeMap<TokenPath, ResolvedToken>,
    ctx_tokens: &BTreeMap<TokenPath, ResolvedToken>,
    owner: &str,
    needs: &'static str,
) -> BTreeMap<TokenPath, ResolvedToken> {
    let mut declared = BTreeMap::new();
    for (path, token) in ctx_tokens {
        if base.contains_key(path) {
            declared.insert(path.clone(), token.clone());
        } else {
            ledger::unplaced(path, owner, needs);
        }
    }
    declared
}

fn collect_context_overrides(
    base_ctx: &GenerateContext<'_>,
    doc: &ResolverDocument,
    base_contexts: &BTreeMap<String, String>,
    resolve: impl Fn(&BTreeMap<String, String>) -> ResolverRunOutput,
    include_default: bool,
) -> Themes {
    let mut out = BTreeMap::new();
    let multi_mod = doc.modifiers_in_order().len() > 1;

    for (mod_name, modifier) in doc.modifiers_in_order() {
        let active_default = base_contexts
            .get(&mod_name)
            .or(modifier.default.as_ref())
            .cloned();

        for ctx_name in modifier.contexts.keys() {
            if !include_default && active_default.as_deref() == Some(ctx_name.as_str()) {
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
            let label = if multi_mod {
                format!("{mod_name}_{ctx_name}")
            } else {
                ctx_name.clone()
            };
            out.insert((label, format!("{mod_name}={ctx_name}")), filtered);
        }
    }

    out
}

fn render_stylex(
    base: &BTreeMap<TokenPath, ResolvedToken>,
    target: &TargetConfig,
    overrides: &Themes,
) -> Result<String, PluginError> {
    let base_map = flat_css_map(base, target, None);
    let base_json =
        serde_json::to_string_pretty(&base_map).map_err(|err| PluginError::Generation {
            plugin: "stylex".to_owned(),
            message: err.to_string(),
        })?;

    let mut buf = format!(
        "// Generated by Kento (StyleX) — do not edit manually\n\
         import * as stylex from '@stylexjs/stylex';\n\n\
         export const tokens = stylex.defineVars({base_json});\n"
    );

    for ((ctx_name, owner), ctx_tokens) in overrides {
        // `createTheme` can only override a variable `defineVars` declares.
        let ctx_tokens = &declared_in_base(base, ctx_tokens, owner, "`stylex.defineVars` entry");
        // Only the keys that differ from `tokens` are written, so only those are recorded;
        // a key two paths asked for is recorded either way, because one of them was dropped.
        let (ctx_map, held) = ledger::hold(|| flat_css_map(ctx_tokens, target, Some(ctx_name)));
        let mut diff = Map::new();
        for (k, v) in &ctx_map {
            if base_map.get(k) != Some(v) {
                diff.insert(k.clone(), v.clone());
            }
        }
        let contested = held.contested();
        ledger::commit(held, |key| {
            diff.contains_key(key) || contested.contains(key)
        });
        if diff.is_empty() {
            continue;
        }
        let diff_json = serde_json::to_string_pretty(&Value::Object(diff)).map_err(|err| {
            PluginError::Generation {
                plugin: "stylex".to_owned(),
                message: err.to_string(),
            }
        })?;
        let ident = camel_theme_ident(ctx_name);
        theme_export(owner, &ident);
        let _ = write!(
            buf,
            "\nexport const {ident}Theme = stylex.createTheme(tokens, {diff_json});\n"
        );
    }

    Ok(buf)
}

fn render_vanilla_extract(
    base: &BTreeMap<TokenPath, ResolvedToken>,
    target: &TargetConfig,
    default_name: &str,
    themes: &Themes,
) -> Result<String, PluginError> {
    let contract_tree = nested_contract_tree(base, target);
    let contract_json =
        serde_json::to_string_pretty(&contract_tree).map_err(|err| PluginError::Generation {
            plugin: "vanilla-extract".to_owned(),
            message: err.to_string(),
        })?;

    let mut buf = format!(
        "// Generated by Kento (vanilla-extract) — do not edit manually\n\
         import {{ createTheme, createThemeContract }} from '@vanilla-extract/css';\n\n\
         export const vars = createThemeContract({contract_json});\n"
    );

    if themes.is_empty() {
        let values = nested_value_tree(base, target, default_name);
        let values_json =
            serde_json::to_string_pretty(&values).map_err(|err| PluginError::Generation {
                plugin: "vanilla-extract".to_owned(),
                message: err.to_string(),
            })?;
        let ident = camel_theme_ident(default_name);
        theme_export(default_name, &ident);
        let _ = write!(
            buf,
            "\nexport const {ident}Theme = createTheme(vars, {values_json});\n"
        );
    } else {
        for ((ctx_name, owner), ctx_tokens) in themes {
            // Merge missing base tokens so every theme fulfills the full contract; a theme
            // cannot hold a value the contract (the default context) has no key for.
            let mut merged = base.clone();
            merged.extend(declared_in_base(
                base,
                ctx_tokens,
                owner,
                "`createThemeContract` entry",
            ));
            let values = nested_value_tree(&merged, target, ctx_name);
            let values_json =
                serde_json::to_string_pretty(&values).map_err(|err| PluginError::Generation {
                    plugin: "vanilla-extract".to_owned(),
                    message: err.to_string(),
                })?;
            let ident = camel_theme_ident(ctx_name);
            theme_export(owner, &ident);
            let _ = write!(
                buf,
                "\nexport const {ident}Theme = createTheme(vars, {values_json});\n"
            );
        }
    }

    Ok(buf)
}

/// Notes the `<ident>Theme` export written for context `label`: two contexts whose names
/// camel-case to one identifier would declare the same `export const` twice.
fn theme_export(label: &str, ident: &str) {
    ledger::reserve_for(label, || {
        (
            Scope::file("module exports"),
            format!("{ident}Theme"),
            "a generated theme export",
        )
    });
}

/// `theme` is `None` for `defineVars` and the context label for a `createTheme` override map.
fn flat_css_map(
    resolved: &BTreeMap<TokenPath, ResolvedToken>,
    target: &TargetConfig,
    theme: Option<&str>,
) -> Map<String, Value> {
    let mut map = Map::new();
    for (path, token) in resolved {
        let key = stylex_key(path, target);
        ledger::record(path, || match theme {
            None => Emit::new(Scope::file("stylex.defineVars keys (`tokens`)"), &key)
                .access(format!("tokens.{key}")),
            // Override keys are only reachable through `tokens`, so they carry no access.
            Some(theme) => Emit::new(
                Scope::file(format!("stylex.createTheme keys ({theme})")),
                &key,
            )
            .context(theme),
        });
        map.insert(key, Value::String(format_value(token, target)));
    }
    map
}

fn format_value(token: &ResolvedToken, target: &TargetConfig) -> String {
    if target.gamut_fallbacks
        && let Some(TypedValue::Color(c)) = &token.typed
        && is_wide_gamut_color(c)
    {
        format_srgb_fallback(c)
    } else {
        format_css_value(token)
    }
}

fn stylex_key(path: &TokenPath, target: &TargetConfig) -> String {
    let raw = filter::transform_token_path_str(path, target);
    let mut out = String::new();
    let mut cap_next = false;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            if out.is_empty() {
                if ch.is_ascii_digit() {
                    out.push('t');
                }
                out.push(ch.to_ascii_lowercase());
            } else if cap_next {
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
        "token".to_owned()
    } else {
        out
    }
}

fn nested_contract_tree(
    resolved: &BTreeMap<TokenPath, ResolvedToken>,
    target: &TargetConfig,
) -> Value {
    let mut root = Map::new();
    let scope = || Scope::file("createThemeContract keys (`vars`)").rule(NameRule::Nested);
    for path in resolved.keys() {
        let raw = filter::transform_token_path_str(path, target);
        if let Some(key) = insert_nested_val(&mut root, &raw, Value::Null, &scope) {
            ledger::record(path, || Emit::new(scope(), key).nested_access(vars_access));
        }
    }
    Value::Object(root)
}

fn nested_value_tree(
    resolved: &BTreeMap<TokenPath, ResolvedToken>,
    target: &TargetConfig,
    theme: &str,
) -> Value {
    let mut root = Map::new();
    // Theme values are only reachable through the `vars` contract, so they carry no access.
    let scope = || Scope::file(format!("createTheme values ({theme})")).rule(NameRule::Nested);
    for (path, token) in resolved {
        let raw = filter::transform_token_path_str(path, target);
        let value = Value::String(format_value(token, target));
        if let Some(key) = insert_nested_val(&mut root, &raw, value, &scope) {
            ledger::record(path, || Emit::new(scope(), key).context(theme));
        }
    }
    Value::Object(root)
}

/// `vars.color.brand`, with bracket access for keys that are not identifiers.
fn vars_access(_scope: &str, key: &str) -> String {
    let mut out = String::from("vars");
    for seg in key.split('.') {
        let ident = !seg.is_empty()
            && !seg.starts_with(|c: char| c.is_ascii_digit())
            && seg
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$');
        if ident {
            out.push('.');
            out.push_str(seg);
        } else {
            out.push('[');
            out.push_str(&serde_json::to_string(seg).unwrap_or_default());
            out.push(']');
        }
    }
    out
}

/// Inserts `value` and returns the dotted key it was actually written at.
fn insert_nested_val(
    root: &mut Map<String, Value>,
    dot_path: &str,
    value: Value,
    scope: &impl Fn() -> Scope,
) -> Option<String> {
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
                existing.insert("default".to_owned(), value);
                return Some(format!("{here}.default"));
            }
            cursor.insert((*seg).to_owned(), value);
            return Some(here);
        }

        let needs_wrap = matches!(cursor.get(*seg), Some(v) if !v.is_object());
        if needs_wrap && let Some(prev) = cursor.remove(*seg) {
            let mut obj = Map::new();
            obj.insert("default".to_owned(), prev);
            cursor.insert((*seg).to_owned(), Value::Object(obj));
            ledger::relocate(scope, &here, &format!("{here}.default"));
        }

        cursor = cursor
            .entry((*seg).to_owned())
            .or_insert_with(|| Value::Object(Map::new()))
            .as_object_mut()
            .expect("inserted object");
    }
    None
}

fn camel_theme_ident(name: &str) -> String {
    let mut out = String::new();
    let mut cap_next = false;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            if out.is_empty() {
                if ch.is_ascii_digit() {
                    out.push('t');
                }
                out.push(ch.to_ascii_lowercase());
            } else if cap_next {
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
        "default".to_owned()
    } else {
        out
    }
}

/// Generates a multi-context `StyleX` `.stylex.ts` module with `stylex.defineVars` and
/// `stylex.createTheme` for each non-default modifier context.
///
/// # Errors
/// [`CompileError::ContextResolution`](crate::CompileError::ContextResolution) when a modifier
/// context fails to resolve: the output would silently lack it.
pub fn generate_multi_context_stylex(
    base_ctx: &GenerateContext<'_>,
    doc: &ResolverDocument,
    base_contexts: &BTreeMap<String, String>,
    resolve: impl Fn(&BTreeMap<String, String>) -> ResolverRunOutput,
) -> Result<GeneratedFile, crate::CompileError> {
    crate::require_contexts(base_contexts, resolve, |resolve| {
        multi_context_stylex(base_ctx, doc, base_contexts, resolve)
    })?
    .map_err(Into::into)
}

/// Generates a multi-context vanilla-extract `.css.ts` module with `createThemeContract`
/// and one `createTheme` export per modifier context.
///
/// # Errors
/// [`CompileError::ContextResolution`](crate::CompileError::ContextResolution) when a modifier
/// context fails to resolve: the output would silently lack it.
pub fn generate_multi_context_vanilla_extract(
    base_ctx: &GenerateContext<'_>,
    doc: &ResolverDocument,
    base_contexts: &BTreeMap<String, String>,
    resolve: impl Fn(&BTreeMap<String, String>) -> ResolverRunOutput,
) -> Result<GeneratedFile, crate::CompileError> {
    crate::require_contexts(base_contexts, resolve, |resolve| {
        multi_context_vanilla_extract(base_ctx, doc, base_contexts, resolve)
    })?
    .map_err(Into::into)
}
