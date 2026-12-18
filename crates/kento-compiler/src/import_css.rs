//! CSS custom properties importer (`kento import css` / `importCss`).
//!
//! Parses `:root`, `:host`, Tailwind `@theme`, `.dark`, `[data-theme="..."]`,
//! `@media (prefers-color-scheme: dark)`, `@media (color-gamut: p3)`, `@media (forced-colors: active)`,
//! and CSS Color 5 `light-dark(...)` custom property declarations into a canonical,
//! strict DTCG 2025.10 project (`tokens/*.tokens.json`, `system.resolver.json`, `kento.toml`).

use crate::format::canonicalize_json;
use crate::import_names::{ImportOptions, NameHint};
use crate::interop::{ImportedProject, InteropError, parse_legacy_hex_to_dtcg};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

/// Maximum DTCG group nesting depth emitted from imported CSS variable names.
const MAX_IMPORT_DEPTH: usize = 64;

/// Supported CSS Color 4 System Color keywords (case-insensitive canonical names).
pub const CSS_SYSTEM_COLORS: &[&str] = &[
    "AccentColor",
    "AccentColorText",
    "ActiveText",
    "ButtonBorder",
    "ButtonFace",
    "ButtonText",
    "Canvas",
    "CanvasText",
    "Field",
    "FieldText",
    "GrayText",
    "Highlight",
    "HighlightText",
    "LinkText",
    "Mark",
    "MarkText",
    "SelectedItem",
    "SelectedItemText",
    "VisitedText",
];

/// Returns the canonical CSS Color 4 System Color name if `raw` matches one.
#[must_use]
pub fn canonical_system_color(raw: &str) -> Option<&'static str> {
    let trimmed = raw.trim();
    CSS_SYSTEM_COLORS
        .iter()
        .copied()
        .find(|kw| kw.eq_ignore_ascii_case(trimmed))
}

#[derive(Debug, Clone)]
enum BlockContext {
    Base,
    Theme(String),
    WideGamut(Option<String>),
    ForcedColors,
}

#[derive(Debug, Clone)]
struct CssBlock {
    context: BlockContext,
    decls: Vec<(String, String)>,
}

/// Imports a CSS stylesheet containing custom properties (`--*`) into a canonical
/// strict DTCG 2025.10 Kento project.
pub fn import_css_variables(raw_css: &str) -> Result<ImportedProject, InteropError> {
    import_css_variables_with(raw_css, ImportOptions::default())
}

/// [`import_css_variables`] with [`ImportOptions`]: with `roles`, a property's name is read
/// as words when it decides a type (see [`crate::import_names`]).
#[allow(clippy::too_many_lines)]
pub fn import_css_variables_with(
    raw_css: &str,
    options: ImportOptions,
) -> Result<ImportedProject, InteropError> {
    let stripped = strip_css_comments(raw_css);
    let mut blocks = Vec::new();
    parse_css_blocks(&stripped, None, &mut blocks);

    let mut base_vars: BTreeMap<String, String> = BTreeMap::new();
    let mut theme_vars: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    let mut wide_base: BTreeMap<String, String> = BTreeMap::new();
    let mut wide_themes: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    let mut forced_colors: BTreeMap<String, String> = BTreeMap::new();

    for block in blocks {
        match block.context {
            BlockContext::Base => {
                for (name, val) in block.decls {
                    if let Some((light_v, dark_v)) = parse_light_dark_fn(&val) {
                        theme_vars
                            .entry("light".to_owned())
                            .or_default()
                            .insert(name.clone(), light_v);
                        theme_vars
                            .entry("dark".to_owned())
                            .or_default()
                            .insert(name, dark_v);
                    } else {
                        base_vars.insert(name, val);
                    }
                }
            }
            BlockContext::Theme(theme) => {
                let entry = theme_vars.entry(theme).or_default();
                for (name, val) in block.decls {
                    entry.insert(name, val);
                }
            }
            BlockContext::WideGamut(None) => {
                for (name, val) in block.decls {
                    wide_base.insert(name, val);
                }
            }
            BlockContext::WideGamut(Some(theme)) => {
                let entry = wide_themes.entry(theme).or_default();
                for (name, val) in block.decls {
                    entry.insert(name, val);
                }
            }
            BlockContext::ForcedColors => {
                for (name, val) in block.decls {
                    if let Some(sys) = canonical_system_color(&val) {
                        forced_colors.insert(name, sys.to_owned());
                    }
                }
            }
        }
    }

    if base_vars.is_empty() && theme_vars.is_empty() {
        return Err(InteropError::InvalidCss(
            "no CSS custom properties (`--*`) found in stylesheet".to_owned(),
        ));
    }

    // Determine common prefix (e.g. `--ds-`, `--dds-`, `--rh-`) only if every var shares a short vendor tag?
    // Keep segment names predictable: strip leading `--` and split on `-` cleanly.
    let mut all_var_names: BTreeSet<String> = base_vars.keys().cloned().collect();
    for map in theme_vars.values() {
        all_var_names.extend(map.keys().cloned());
    }

    let var_to_segments: BTreeMap<String, Vec<String>> = all_var_names
        .iter()
        .map(|name| (name.clone(), css_var_to_segments(name)))
        .collect();
    let var_to_path: BTreeMap<String, String> = var_to_segments
        .iter()
        .map(|(k, segs)| (k.clone(), segs.join(".")))
        .collect();

    // If themes exist and a base variable is overridden in a theme (and not already in "light"),
    // split base into invariant primitives vs. "light" default theme overrides.
    let has_themes = !theme_vars.is_empty();
    let mut overridden_keys: BTreeSet<String> = BTreeSet::new();
    for map in theme_vars.values() {
        overridden_keys.extend(map.keys().cloned());
    }

    if has_themes {
        let light_map = theme_vars.entry("light".to_owned()).or_default();
        for key in &overridden_keys {
            if !light_map.contains_key(key)
                && let Some(base_val) = base_vars.get(key)
            {
                light_map.insert(key.clone(), base_val.clone());
            }
        }
        // Remove keys that live in themes from base_vars so primitives stay clean.
        for key in &overridden_keys {
            base_vars.remove(key);
        }
    }

    let mut files: BTreeMap<PathBuf, String> = BTreeMap::new();
    let mut token_count = 0usize;

    // Track valid emitted variable names so var(--foo) aliases never dangle.
    let mut valid_var_names: BTreeSet<String> = BTreeSet::new();
    let mut resolved_base_tokens: Vec<(String, Value)> = Vec::new();
    let mut resolved_theme_tokens: BTreeMap<String, Vec<(String, Value)>> = BTreeMap::new();

    // First pass: check which variables parse into valid DTCG tokens (direct or via var() chain).
    let combined_default: BTreeMap<String, String> = base_vars
        .iter()
        .chain(theme_vars.get("light").into_iter().flat_map(|m| m.iter()))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();

    for var_name in &all_var_names {
        if resolve_css_var_value(var_name, &combined_default, &wide_base, 0, options).is_some()
            || theme_vars
                .values()
                .any(|m| resolve_css_var_value(var_name, m, &wide_base, 0, options).is_some())
        {
            valid_var_names.insert(var_name.clone());
        }
    }

    for (name, raw_val) in &base_vars {
        let wide_val = wide_base.get(name).map(String::as_str);
        let forced = forced_colors.get(name).map(String::as_str);
        if let Some(tok) = build_dtcg_token_from_css(
            name,
            raw_val,
            wide_val,
            forced,
            &combined_default,
            &valid_var_names,
            &var_to_path,
            options,
        ) {
            resolved_base_tokens.push((name.clone(), tok));
        }
    }

    for (theme_name, map) in &theme_vars {
        let mut merged_env = base_vars.clone();
        for (k, v) in map {
            merged_env.insert(k.clone(), v.clone());
        }
        let wide_map = if theme_name == "light" {
            wide_themes.get("light").unwrap_or(&wide_base)
        } else {
            wide_themes.get(theme_name).unwrap_or(&wide_base)
        };
        let mut list = Vec::new();
        for (name, raw_val) in map {
            let wide_val = wide_map.get(name).map(String::as_str);
            let forced = forced_colors.get(name).map(String::as_str);
            if let Some(tok) = build_dtcg_token_from_css(
                name,
                raw_val,
                wide_val,
                forced,
                &merged_env,
                &valid_var_names,
                &var_to_path,
                options,
            ) {
                list.push((name.clone(), tok));
            }
        }
        if !list.is_empty() {
            resolved_theme_tokens.insert(theme_name.clone(), list);
        }
    }

    if resolved_base_tokens.is_empty() && resolved_theme_tokens.is_empty() {
        return Err(InteropError::InvalidCss(
            "no convertible DTCG design tokens found in CSS stylesheet".to_owned(),
        ));
    }

    // Build nested JSON trees and fix up any `$root` promoted alias paths.
    let mut base_tree = Map::new();
    for (name, tok) in &resolved_base_tokens {
        if let Some(segs) = var_to_segments.get(name) {
            insert_dtcg_token(&mut base_tree, segs, tok.clone());
        }
    }
    let mut theme_trees: BTreeMap<String, Map<String, Value>> = BTreeMap::new();
    for (theme_name, list) in &resolved_theme_tokens {
        let mut tree = Map::new();
        for (name, tok) in list {
            if let Some(segs) = var_to_segments.get(name) {
                insert_dtcg_token(&mut tree, segs, tok.clone());
            }
        }
        theme_trees.insert(theme_name.clone(), tree);
    }

    // Collect any paths promoted into `$root` across base & theme trees so aliases stay valid.
    let mut promoted = BTreeSet::new();
    collect_promoted_roots(
        &Value::Object(base_tree.clone()),
        &mut Vec::new(),
        &mut promoted,
    );
    for tree in theme_trees.values() {
        collect_promoted_roots(&Value::Object(tree.clone()), &mut Vec::new(), &mut promoted);
    }
    if !promoted.is_empty() {
        let mut base_val = Value::Object(std::mem::take(&mut base_tree));
        rewrite_promoted_aliases(&mut base_val, &promoted);
        if let Value::Object(m) = base_val {
            base_tree = m;
        }
        for tree in theme_trees.values_mut() {
            let mut val = Value::Object(std::mem::take(tree));
            rewrite_promoted_aliases(&mut val, &promoted);
            if let Value::Object(m) = val {
                *tree = m;
            }
        }
    }

    let mut sets_map = Map::new();
    let mut resolution_order: Vec<Value> = Vec::new();
    let mut sets_imported = 0usize;

    if !base_tree.is_empty() {
        let rel = PathBuf::from("tokens/primitives.tokens.json");
        token_count += count_leaf_tokens(&Value::Object(base_tree.clone()));
        let formatted = format_canonical_json(&Value::Object(base_tree));
        files.insert(rel, formatted);
        sets_map.insert(
            "primitives".to_owned(),
            json!({ "sources": [{ "$ref": "tokens/primitives.tokens.json" }] }),
        );
        resolution_order.push(json!({ "$ref": "#/sets/primitives" }));
        sets_imported += 1;
    }

    let mut modifiers_map = Map::new();
    let modes_imported = theme_trees.len();
    if !theme_trees.is_empty() {
        let mut contexts_map = Map::new();
        for (theme_name, tree) in &theme_trees {
            let slug = sanitize_segment(theme_name);
            let rel_str = format!("tokens/{slug}.tokens.json");
            if theme_name == "light" || (modes_imported == 1) {
                token_count += count_leaf_tokens(&Value::Object(tree.clone()));
            }
            files.insert(
                PathBuf::from(&rel_str),
                format_canonical_json(&Value::Object(tree.clone())),
            );
            contexts_map.insert(slug, json!([{ "$ref": rel_str }]));
        }
        let default_ctx = if theme_trees.contains_key("light") {
            "light".to_owned()
        } else {
            theme_trees
                .keys()
                .next()
                .map_or_else(|| "default".to_owned(), |k| sanitize_segment(k))
        };
        modifiers_map.insert(
            "theme".to_owned(),
            json!({
                "description": "Color theme imported from CSS custom properties",
                "default": default_ctx,
                "contexts": Value::Object(contexts_map),
            }),
        );
        resolution_order.push(json!({ "$ref": "#/modifiers/theme" }));
    }

    let mut resolver_obj = Map::new();
    resolver_obj.insert(
        "name".to_owned(),
        Value::String("CSS Design Tokens".to_owned()),
    );
    resolver_obj.insert("version".to_owned(), Value::String("2025.10".to_owned()));
    if !sets_map.is_empty() {
        resolver_obj.insert("sets".to_owned(), Value::Object(sets_map));
    }
    if !modifiers_map.is_empty() {
        resolver_obj.insert("modifiers".to_owned(), Value::Object(modifiers_map));
    }
    resolver_obj.insert("resolutionOrder".to_owned(), Value::Array(resolution_order));

    files.insert(
        PathBuf::from("system.resolver.json"),
        format_canonical_json(&Value::Object(resolver_obj)),
    );
    files.insert(
        PathBuf::from("kento.toml"),
        starter_kento_toml("css-tokens", !theme_trees.is_empty()),
    );

    Ok(ImportedProject {
        files,
        token_count,
        sets_imported,
        modes_imported,
        warnings: Vec::new(),
    })
}

fn starter_kento_toml(name: &str, multi_context: bool) -> String {
    format!(
        "[project]\nname = \"{name}\"\nspec = \"2025.10\"\nresolver = \"system.resolver.json\"\n\n\
         [targets.css]\nplugin = \"css\"\noutput = \"dist/css/tokens.css\"\npreserve_references = true\ncontexts = {multi_context}\n\n\
         [targets.ts]\nplugin = \"typescript\"\noutput = \"dist/ts/tokens.ts\"\n"
    )
}

fn strip_css_comments(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(bytes.len());
        } else {
            let ch = input[i..].chars().next().unwrap_or(' ');
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

fn parse_css_blocks(css: &str, outer_at_rule: Option<&str>, out: &mut Vec<CssBlock>) {
    let bytes = css.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        // Skip whitespace and stray semicolons
        while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b';') {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let prelude_start = i;
        while i < bytes.len() && bytes[i] != b'{' && bytes[i] != b';' {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        if bytes[i] == b';' {
            i += 1;
            continue;
        }
        let prelude = css[prelude_start..i].trim();
        // Match balanced braces
        i += 1;
        let body_start = i;
        let mut depth = 1usize;
        while i < bytes.len() && depth > 0 {
            match bytes[i] {
                b'{' => depth += 1,
                b'}' => depth -= 1,
                _ => {}
            }
            i += 1;
        }
        let body_end = if depth == 0 { i - 1 } else { i };
        let body = &css[body_start..body_end];

        if prelude.starts_with("@theme") {
            let decls = extract_css_decls(body);
            if !decls.is_empty() {
                out.push(CssBlock {
                    context: BlockContext::Base,
                    decls,
                });
            }
        } else if prelude.starts_with("@media")
            || prelude.starts_with("@supports")
            || prelude.starts_with("@layer")
        {
            // Recurse into nested rules, preserving the @media context if applicable.
            let next_outer = if prelude.starts_with("@media") {
                Some(prelude)
            } else {
                outer_at_rule
            };
            parse_css_blocks(body, next_outer, out);
            // Also check direct declarations inside `@layer` or `@media` if someone wrote bare props
        } else if prelude.starts_with('@') {
            // Skip @keyframes, @font-face, @property, etc.
        } else if let Some(ctx) = classify_selector(prelude, outer_at_rule) {
            let decls = extract_css_decls(body);
            if !decls.is_empty() {
                out.push(CssBlock {
                    context: ctx,
                    decls,
                });
            }
        }
    }
}

fn classify_selector(selector: &str, outer_media: Option<&str>) -> Option<BlockContext> {
    let lower_sel = selector.to_ascii_lowercase();
    let lower_media = outer_media.map(str::to_ascii_lowercase);

    if let Some(m) = &lower_media {
        if m.contains("forced-colors") && m.contains("active") {
            return Some(BlockContext::ForcedColors);
        }
        if m.contains("color-gamut") && m.contains("p3") {
            let theme = detect_theme_from_selector(&lower_sel);
            return Some(BlockContext::WideGamut(theme));
        }
        if m.contains("prefers-color-scheme") && m.contains("dark") {
            return Some(BlockContext::Theme("dark".to_owned()));
        }
        if m.contains("prefers-contrast") && m.contains("more") {
            return Some(BlockContext::Theme("high-contrast".to_owned()));
        }
    }

    if let Some(theme) = detect_theme_from_selector(&lower_sel) {
        return Some(BlockContext::Theme(theme));
    }

    if lower_sel.contains(":root")
        || lower_sel.contains(":host")
        || lower_sel.contains(".light")
        || lower_sel.contains("light-mode")
    {
        return Some(BlockContext::Base);
    }

    None
}

fn detect_theme_from_selector(lower_sel: &str) -> Option<String> {
    // Check explicit `[data-theme="..."]` / `[data-color-mode="..."]` / `[data-mode="..."]`
    for attr in ["data-theme=", "data-color-mode=", "data-mode="] {
        if let Some(pos) = lower_sel.find(attr) {
            let after = &lower_sel[pos + attr.len()..];
            let trimmed = after.trim_start_matches(['"', '\'']);
            let end = trimmed
                .find(['"', '\'', ']', ' ', ','])
                .unwrap_or(trimmed.len());
            let name = trimmed[..end].trim();
            if !name.is_empty() && name != "light" {
                return Some(name.to_owned());
            }
            if name == "light" {
                return None;
            }
        }
    }

    let is_light_also = lower_sel.contains(":root")
        || lower_sel.contains(".light-theme")
        || lower_sel.contains(".dds--light-mode");
    if is_light_also {
        return None;
    }

    if lower_sel.contains("hc-dark") || lower_sel.contains("high-contrast-dark") {
        return Some("hc-dark".to_owned());
    }
    if lower_sel.contains("hc-light") || lower_sel.contains("high-contrast-light") {
        return Some("hc-light".to_owned());
    }
    if lower_sel.contains("high-contrast") {
        return Some("high-contrast".to_owned());
    }
    if lower_sel.contains(".dark")
        || lower_sel.contains("dark-theme")
        || lower_sel.contains("dark-mode")
    {
        return Some("dark".to_owned());
    }

    None
}

fn extract_css_decls(body: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for stmt in split_css_statements(body) {
        let Some(colon) = stmt.find(':') else {
            continue;
        };
        let name = stmt[..colon].trim();
        let val = stmt[colon + 1..].trim();
        if name.starts_with("--") && name.len() > 2 && !val.is_empty() {
            // Strip trailing `!important`
            let cleaned = val.strip_suffix("!important").map_or(val, str::trim);
            out.push((name.to_owned(), cleaned.to_owned()));
        }
    }
    out
}

fn split_css_statements(body: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    for (idx, ch) in body.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            ';' if depth == 0 => {
                let s = body[start..idx].trim();
                if !s.is_empty() {
                    out.push(s);
                }
                start = idx + 1;
            }
            _ => {}
        }
    }
    let tail = body[start..].trim();
    if !tail.is_empty() {
        out.push(tail);
    }
    out
}

fn parse_light_dark_fn(raw: &str) -> Option<(String, String)> {
    let s = raw.trim();
    let inner = s
        .strip_prefix("light-dark(")
        .and_then(|r| r.strip_suffix(')'))?;
    let parts = split_top_level_commas(inner);
    if parts.len() == 2 {
        Some((parts[0].to_owned(), parts[1].to_owned()))
    } else {
        None
    }
}

fn resolve_css_var_value(
    var_name: &str,
    env: &BTreeMap<String, String>,
    wide_env: &BTreeMap<String, String>,
    depth: usize,
    options: ImportOptions,
) -> Option<(&'static str, Value)> {
    if depth > 12 {
        return None;
    }
    let raw = env.get(var_name)?;
    if let Some((target, fallback)) = parse_css_var_ref(raw) {
        if let Some(res) = resolve_css_var_value(&target, env, wide_env, depth + 1, options) {
            return Some(res);
        }
        if let Some(fb) = fallback {
            return parse_typed_css_value(
                var_name,
                &fb,
                wide_env.get(var_name).map(String::as_str),
                options,
            );
        }
        return None;
    }
    parse_typed_css_value(
        var_name,
        raw,
        wide_env.get(var_name).map(String::as_str),
        options,
    )
}

#[allow(clippy::too_many_arguments)]
fn build_dtcg_token_from_css(
    var_name: &str,
    raw_val: &str,
    wide_val: Option<&str>,
    forced_color: Option<&str>,
    env: &BTreeMap<String, String>,
    valid_vars: &BTreeSet<String>,
    var_to_path: &BTreeMap<String, String>,
    options: ImportOptions,
) -> Option<Value> {
    let mut obj = Map::new();

    if let Some((target, fallback)) = parse_css_var_ref(raw_val) {
        if target != var_name
            && valid_vars.contains(&target)
            && let Some(alias_path) = var_to_path.get(&target)
            && let Some((ty, _)) = resolve_css_var_value(&target, env, &BTreeMap::new(), 0, options)
        {
            obj.insert("$type".to_owned(), Value::String(ty.to_owned()));
            obj.insert(
                "$value".to_owned(),
                Value::String(format!("{{{alias_path}}}")),
            );
            if let Some(sys) = forced_color {
                obj.insert(
                    "$extensions".to_owned(),
                    json!({ "org.kento.forcedColors": sys }),
                );
            }
            return Some(Value::Object(obj));
        }
        if let Some(fb) = fallback {
            return build_dtcg_token_from_css(
                var_name,
                &fb,
                wide_val,
                forced_color,
                env,
                valid_vars,
                var_to_path,
                options,
            );
        }
        return None;
    }

    // Check fluid `clamp(min, preferred, max)` first
    if let Some((base_dim, fluid_ext)) = parse_css_clamp_fluid(raw_val) {
        obj.insert("$type".to_owned(), Value::String("dimension".to_owned()));
        obj.insert("$value".to_owned(), base_dim);
        let mut exts = Map::new();
        exts.insert("org.kento.fluid".to_owned(), fluid_ext);
        if let Some(sys) = forced_color {
            exts.insert(
                "org.kento.forcedColors".to_owned(),
                Value::String(sys.to_owned()),
            );
        }
        obj.insert("$extensions".to_owned(), Value::Object(exts));
        return Some(Value::Object(obj));
    }

    let (ty, val) = parse_typed_css_value(var_name, raw_val, wide_val, options)?;
    obj.insert("$type".to_owned(), Value::String(ty.to_owned()));
    obj.insert("$value".to_owned(), val);
    if let Some(sys) = forced_color {
        obj.insert(
            "$extensions".to_owned(),
            json!({ "org.kento.forcedColors": sys }),
        );
    }
    Some(Value::Object(obj))
}

fn parse_css_var_ref(raw: &str) -> Option<(String, Option<String>)> {
    let trimmed = raw.trim();
    let inner = trimmed.strip_prefix("var(")?.strip_suffix(')')?.trim();
    if let Some(comma) = inner.find(',') {
        let name = inner[..comma].trim();
        let fb = inner[comma + 1..].trim();
        if name.starts_with("--") {
            return Some((name.to_owned(), Some(fb.to_owned())));
        }
    } else if inner.starts_with("--") && !inner.contains(['(', ')', ' ']) {
        return Some((inner.to_owned(), None));
    }
    None
}

fn parse_css_clamp_fluid(raw: &str) -> Option<(Value, Value)> {
    let trimmed = raw.trim();
    let inner = trimmed.strip_prefix("clamp(")?.strip_suffix(')')?;
    let parts = split_top_level_commas(inner);
    if parts.len() != 3 {
        return None;
    }
    let min_dim = parse_css_dimension(parts[0])?;
    let max_dim = parse_css_dimension(parts[2])?;
    let _ = max_dim;
    let ext = json!({
        "min": parts[0].trim(),
        "preferred": parts[1].trim(),
        "max": parts[2].trim(),
    });
    Some((min_dim, ext))
}

/// Parses a single CSS value string into `(dtcg_type, dtcg_value)`.
pub(crate) fn parse_typed_css_value(
    name_hint: &str,
    raw: &str,
    wide_gamut_raw: Option<&str>,
    options: ImportOptions,
) -> Option<(&'static str, Value)> {
    let name = NameHint::new(name_hint, options);
    let s = raw.trim();

    // 1. Color (with optional P3/OKLCH wide-gamut upgrade preserving sRGB hex fallback)
    if let Some(mut color_val) = parse_css_color(s) {
        if let Some(wide_str) = wide_gamut_raw
            && let Some(mut wide_val) = parse_css_color(wide_str)
        {
            if let Some(hex) = color_val.get("hex").and_then(Value::as_str)
                && let Some(wide_obj) = wide_val.as_object_mut()
            {
                wide_obj
                    .entry("hex".to_owned())
                    .or_insert_with(|| Value::String(hex.to_owned()));
            }
            color_val = wide_val;
        }
        return Some(("color", color_val));
    }

    // 2. Cubic bezier
    if let Some(cb) = parse_css_cubic_bezier(s) {
        return Some(("cubicBezier", cb));
    }

    // 3. Duration
    if let Some(dur) = parse_css_duration(s) {
        return Some(("duration", dur));
    }

    // 4. Dimension (`px` / `rem` / `0`)
    if let Some(dim) = parse_css_dimension(s) {
        // Avoid classifying unitless `0` as dimension if it's clearly opacity or z-index
        if s == "0" && (name.opacity() || name.z_index() || name.weight()) {
            return Some(("number", json!(0)));
        }
        return Some(("dimension", dim));
    }

    // 5. Shadow
    if let Some(sh) = parse_css_shadow(s) {
        return Some(("shadow", sh));
    }

    // 6. Font weight
    if name.weight()
        && let Ok(w) = s.parse::<u16>()
        && (1..=1000).contains(&w)
    {
        return Some(("fontWeight", json!(w)));
    }

    // 7. Number (opacity, z-index, line-height, ratio)
    if let Ok(n) = s.parse::<f64>()
        && n.is_finite()
    {
        return Some(("number", json!(round4(n))));
    }

    // 8. Font family (comma-separated or quoted font stack when name indicates font)
    if name.font_family()
        && let Some(ff) = parse_css_font_family(s)
    {
        return Some(("fontFamily", ff));
    }

    None
}

pub(crate) fn parse_css_color(raw: &str) -> Option<Value> {
    let s = raw.trim();
    if s.eq_ignore_ascii_case("transparent") {
        return Some(srgb_json(0.0, 0.0, 0.0, 0.0));
    }
    if s.eq_ignore_ascii_case("white") {
        return Some(srgb_json(1.0, 1.0, 1.0, 1.0));
    }
    if s.eq_ignore_ascii_case("black") {
        return Some(srgb_json(0.0, 0.0, 0.0, 1.0));
    }
    if s.starts_with('#') {
        return parse_legacy_hex_to_dtcg(s);
    }

    let lower = s.to_ascii_lowercase();
    if let Some(inner) = lower
        .strip_prefix("rgba(")
        .or_else(|| lower.strip_prefix("rgb("))
        .and_then(|r| r.strip_suffix(')'))
    {
        return parse_rgb_inner(inner);
    }
    if let Some(inner) = lower
        .strip_prefix("hsla(")
        .or_else(|| lower.strip_prefix("hsl("))
        .and_then(|r| r.strip_suffix(')'))
    {
        return parse_hsl_inner(inner);
    }
    if let Some(inner) = lower
        .strip_prefix("oklch(")
        .and_then(|r| r.strip_suffix(')'))
    {
        return parse_oklch_inner(inner);
    }
    if let Some(inner) = lower
        .strip_prefix("oklab(")
        .and_then(|r| r.strip_suffix(')'))
    {
        return parse_lab_like_inner("oklab", inner);
    }
    if let Some(inner) = lower.strip_prefix("lab(").and_then(|r| r.strip_suffix(')')) {
        return parse_lab_like_inner("lab", inner);
    }
    if let Some(inner) = lower
        .strip_prefix("color(")
        .and_then(|r| r.strip_suffix(')'))
    {
        let mut iter = inner.split_whitespace();
        let space = iter.next()?;
        let rest: String = iter.collect::<Vec<_>>().join(" ");
        let dtcg_space = match space {
            "display-p3" => "display-p3",
            "srgb" => "srgb",
            "srgb-linear" => "srgb-linear",
            "a98-rgb" => "a98-rgb",
            "prophoto-rgb" => "prophoto-rgb",
            "rec2020" => "rec2020",
            "xyz-d65" | "xyz" => "xyz-d65",
            "xyz-d50" => "xyz-d50",
            _ => return None,
        };
        let (main, alpha) = split_slash_alpha(&rest)?;
        let nums: Vec<f64> = main
            .split_whitespace()
            .map(str::parse::<f64>)
            .collect::<Result<_, _>>()
            .ok()?;
        if nums.len() == 3 && nums.iter().all(|v| v.is_finite()) {
            let mut obj = Map::new();
            obj.insert(
                "colorSpace".to_owned(),
                Value::String(dtcg_space.to_owned()),
            );
            obj.insert(
                "components".to_owned(),
                json!([round5(nums[0]), round5(nums[1]), round5(nums[2])]),
            );
            if alpha < 1.0 {
                obj.insert("alpha".to_owned(), json!(round4(alpha)));
            }
            return Some(Value::Object(obj));
        }
    }

    None
}

fn split_slash_alpha(inner: &str) -> Option<(String, f64)> {
    if let Some((main, a)) = inner.split_once('/') {
        let a_str = a.trim();
        let alpha = if let Some(pct) = a_str.strip_suffix('%') {
            pct.trim().parse::<f64>().ok()? / 100.0
        } else {
            a_str.parse::<f64>().ok()?
        };
        if !alpha.is_finite() {
            return None;
        }
        Some((main.trim().to_owned(), alpha.clamp(0.0, 1.0)))
    } else {
        Some((inner.trim().to_owned(), 1.0))
    }
}

fn parse_rgb_inner(inner: &str) -> Option<Value> {
    let (main, mut alpha) = split_slash_alpha(inner)?;
    let parts: Vec<&str> = main
        .split(|c: char| c == ',' || c.is_ascii_whitespace())
        .filter(|p| !p.is_empty())
        .collect();
    if parts.len() < 3 || parts.len() > 4 {
        return None;
    }
    if parts.len() == 4 {
        alpha = if let Some(pct) = parts[3].strip_suffix('%') {
            pct.parse::<f64>().ok()? / 100.0
        } else {
            parts[3].parse::<f64>().ok()?
        };
    }
    let ch = |s: &str| -> Option<f64> {
        if let Some(pct) = s.strip_suffix('%') {
            Some(pct.parse::<f64>().ok()? / 100.0)
        } else {
            Some(s.parse::<f64>().ok()? / 255.0)
        }
    };
    let (r, g, b) = (ch(parts[0])?, ch(parts[1])?, ch(parts[2])?);
    if [r, g, b, alpha].iter().all(|v| v.is_finite()) {
        Some(srgb_json(r, g, b, alpha))
    } else {
        None
    }
}

fn parse_hsl_inner(inner: &str) -> Option<Value> {
    let (main, mut alpha) = split_slash_alpha(inner)?;
    let parts: Vec<&str> = main
        .split(|c: char| c == ',' || c.is_ascii_whitespace())
        .filter(|p| !p.is_empty())
        .collect();
    if parts.len() < 3 || parts.len() > 4 {
        return None;
    }
    if parts.len() == 4 {
        alpha = if let Some(pct) = parts[3].strip_suffix('%') {
            pct.parse::<f64>().ok()? / 100.0
        } else {
            parts[3].parse::<f64>().ok()?
        };
    }
    let hue = parts[0].trim_end_matches("deg").parse::<f64>().ok()?;
    let sat = parts[1].trim_end_matches('%').parse::<f64>().ok()?;
    let light = parts[2].trim_end_matches('%').parse::<f64>().ok()?;
    if ![hue, sat, light, alpha].iter().all(|v| v.is_finite()) {
        return None;
    }
    let [red, green, blue] = hsl_to_srgb(hue, sat, light);
    Some(srgb_json(red, green, blue, alpha))
}

fn hsl_to_srgb(h_deg: f64, s_pct: f64, l_pct: f64) -> [f64; 3] {
    let hue = h_deg.rem_euclid(360.0) / 360.0;
    let sat = (s_pct / 100.0).clamp(0.0, 1.0);
    let light = (l_pct / 100.0).clamp(0.0, 1.0);
    if sat == 0.0 {
        return [light, light, light];
    }
    let q_val = if light < 0.5 {
        light * (1.0 + sat)
    } else {
        light + sat - light * sat
    };
    let p_val = 2.0 * light - q_val;
    let hue2rgb = |mut t: f64| -> f64 {
        if t < 0.0 {
            t += 1.0;
        }
        if t > 1.0 {
            t -= 1.0;
        }
        if t < 1.0 / 6.0 {
            p_val + (q_val - p_val) * 6.0 * t
        } else if t < 0.5 {
            q_val
        } else if t < 2.0 / 3.0 {
            p_val + (q_val - p_val) * (2.0 / 3.0 - t) * 6.0
        } else {
            p_val
        }
    };
    [
        hue2rgb(hue + 1.0 / 3.0),
        hue2rgb(hue),
        hue2rgb(hue - 1.0 / 3.0),
    ]
}

fn parse_oklch_inner(inner: &str) -> Option<Value> {
    let (main, alpha) = split_slash_alpha(inner)?;
    let parts: Vec<&str> = main.split_whitespace().collect();
    if parts.len() != 3 {
        return None;
    }
    let l = if let Some(pct) = parts[0].strip_suffix('%') {
        pct.parse::<f64>().ok()? / 100.0
    } else {
        parts[0].parse::<f64>().ok()?
    };
    let c = parts[1].parse::<f64>().ok()?;
    let h = parts[2].trim_end_matches("deg").parse::<f64>().ok()?;
    if ![l, c, h, alpha].iter().all(|v| v.is_finite()) {
        return None;
    }
    let mut obj = Map::new();
    obj.insert("colorSpace".to_owned(), Value::String("oklch".to_owned()));
    obj.insert(
        "components".to_owned(),
        json!([round5(l), round5(c), round4(h)]),
    );
    if alpha < 1.0 {
        obj.insert("alpha".to_owned(), json!(round4(alpha)));
    }
    Some(Value::Object(obj))
}

fn parse_lab_like_inner(space: &str, inner: &str) -> Option<Value> {
    let (main, alpha) = split_slash_alpha(inner)?;
    let parts: Vec<&str> = main.split_whitespace().collect();
    if parts.len() != 3 {
        return None;
    }
    let l = if let Some(pct) = parts[0].strip_suffix('%') {
        let v = pct.parse::<f64>().ok()?;
        if space == "oklab" { v / 100.0 } else { v }
    } else {
        parts[0].parse::<f64>().ok()?
    };
    let a = parts[1].parse::<f64>().ok()?;
    let b = parts[2].parse::<f64>().ok()?;
    if ![l, a, b, alpha].iter().all(|v| v.is_finite()) {
        return None;
    }
    let mut obj = Map::new();
    obj.insert("colorSpace".to_owned(), Value::String(space.to_owned()));
    obj.insert(
        "components".to_owned(),
        json!([round5(l), round5(a), round5(b)]),
    );
    if alpha < 1.0 {
        obj.insert("alpha".to_owned(), json!(round4(alpha)));
    }
    Some(Value::Object(obj))
}

fn srgb_json(r: f64, g: f64, b: f64, alpha: f64) -> Value {
    let rc = round4(r.clamp(0.0, 1.0));
    let gc = round4(g.clamp(0.0, 1.0));
    let bc = round4(b.clamp(0.0, 1.0));
    let ac = round4(alpha.clamp(0.0, 1.0));
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let hex = format!(
        "#{:02x}{:02x}{:02x}",
        (rc * 255.0).round() as u8,
        (gc * 255.0).round() as u8,
        (bc * 255.0).round() as u8
    );
    let mut obj = Map::new();
    obj.insert("colorSpace".to_owned(), Value::String("srgb".to_owned()));
    obj.insert("components".to_owned(), json!([rc, gc, bc]));
    if ac < 1.0 {
        obj.insert("alpha".to_owned(), json!(ac));
    }
    obj.insert("hex".to_owned(), Value::String(hex));
    Value::Object(obj)
}

pub(crate) fn parse_css_dimension(raw: &str) -> Option<Value> {
    let s = raw.trim();
    if s == "0" {
        return Some(json!({ "value": 0, "unit": "px" }));
    }
    if let Some(num) = s.strip_suffix("rem") {
        let v = num.trim().parse::<f64>().ok()?;
        if v.is_finite() {
            return Some(json!({ "value": round4(v), "unit": "rem" }));
        }
    } else if let Some(num) = s.strip_suffix("px") {
        let v = num.trim().parse::<f64>().ok()?;
        if v.is_finite() {
            return Some(json!({ "value": round4(v), "unit": "px" }));
        }
    }
    None
}

pub(crate) fn parse_css_duration(raw: &str) -> Option<Value> {
    let s = raw.trim();
    if let Some(num) = s.strip_suffix("ms") {
        let v = num.trim().parse::<f64>().ok()?;
        if v.is_finite() && v >= 0.0 {
            return Some(json!({ "value": round4(v), "unit": "ms" }));
        }
    } else if let Some(num) = s.strip_suffix('s') {
        let v = num.trim().parse::<f64>().ok()?;
        if v.is_finite() && v >= 0.0 {
            return Some(json!({ "value": round4(v), "unit": "s" }));
        }
    }
    None
}

pub(crate) fn parse_css_cubic_bezier(raw: &str) -> Option<Value> {
    let s = raw.trim();
    let lower = s.to_ascii_lowercase();
    if let Some(inner) = lower
        .strip_prefix("cubic-bezier(")
        .and_then(|r| r.strip_suffix(')'))
    {
        let nums: Vec<f64> = inner
            .split(',')
            .map(|p| p.trim().parse::<f64>())
            .collect::<Result<_, _>>()
            .ok()?;
        if nums.len() == 4
            && nums.iter().all(|v| v.is_finite())
            && (0.0..=1.0).contains(&nums[0])
            && (0.0..=1.0).contains(&nums[2])
        {
            return Some(json!([
                round4(nums[0]),
                round4(nums[1]),
                round4(nums[2]),
                round4(nums[3])
            ]));
        }
    }
    None
}

pub(crate) fn parse_css_shadow(raw: &str) -> Option<Value> {
    let s = raw.trim();
    if s.eq_ignore_ascii_case("none") || !s.contains(' ') {
        return None;
    }
    let layers = split_top_level_commas(s);
    if layers.is_empty() {
        return None;
    }
    let mut parsed = Vec::with_capacity(layers.len());
    for layer in layers {
        parsed.push(parse_single_shadow_layer(layer)?);
    }
    if parsed.len() == 1 {
        Some(parsed.remove(0))
    } else {
        Some(Value::Array(parsed))
    }
}

fn parse_single_shadow_layer(raw: &str) -> Option<Value> {
    let mut s = raw.trim().to_owned();
    let mut inset = false;
    if s.to_ascii_lowercase().starts_with("inset ") {
        inset = true;
        s = s[6..].trim().to_owned();
    }
    if s.to_ascii_lowercase().ends_with(" inset") {
        inset = true;
        let new_len = s.len() - 6;
        s.truncate(new_len);
        s = s.trim().to_owned();
    }

    // Extract functional color or hex token
    let mut color: Option<Value> = None;
    let mut remaining = String::new();
    let tokens = split_css_shadow_tokens(&s);
    for tok in tokens {
        if color.is_none()
            && let Some(c) = parse_css_color(&tok)
        {
            color = Some(c);
        } else {
            if !remaining.is_empty() {
                remaining.push(' ');
            }
            remaining.push_str(&tok);
        }
    }
    let color_val = color?;
    let dims: Vec<Value> = remaining
        .split_whitespace()
        .map(parse_css_dimension)
        .collect::<Option<_>>()?;
    if dims.len() < 2 || dims.len() > 4 {
        return None;
    }
    let zero = json!({ "value": 0, "unit": "px" });
    let mut obj = Map::new();
    obj.insert("color".to_owned(), color_val);
    obj.insert("offsetX".to_owned(), dims[0].clone());
    obj.insert("offsetY".to_owned(), dims[1].clone());
    obj.insert(
        "blur".to_owned(),
        dims.get(2).cloned().unwrap_or_else(|| zero.clone()),
    );
    obj.insert("spread".to_owned(), dims.get(3).cloned().unwrap_or(zero));
    if inset {
        obj.insert("inset".to_owned(), Value::Bool(true));
    }
    Some(Value::Object(obj))
}

pub(crate) fn split_css_shadow_tokens(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut depth = 0usize;
    for ch in s.chars() {
        match ch {
            '(' => {
                depth += 1;
                cur.push(ch);
            }
            ')' => {
                depth = depth.saturating_sub(1);
                cur.push(ch);
            }
            c if c.is_ascii_whitespace() && depth == 0 => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            _ => cur.push(ch),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

pub(crate) fn parse_css_font_family(raw: &str) -> Option<Value> {
    let parts: Vec<String> = raw
        .split(',')
        .map(|p| p.trim().trim_matches(['"', '\'']).trim().to_owned())
        .filter(|p| !p.is_empty())
        .collect();
    if parts.is_empty() {
        None
    } else if parts.len() == 1 {
        Some(Value::String(parts[0].clone()))
    } else {
        Some(Value::Array(parts.into_iter().map(Value::String).collect()))
    }
}

pub(crate) fn split_top_level_commas(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    for (idx, ch) in s.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                let piece = s[start..idx].trim();
                if !piece.is_empty() {
                    out.push(piece);
                }
                start = idx + 1;
            }
            _ => {}
        }
    }
    let tail = s[start..].trim();
    if !tail.is_empty() {
        out.push(tail);
    }
    out
}

fn css_var_to_segments(var_name: &str) -> Vec<String> {
    let stripped = var_name.trim_start_matches('-');
    let mut segs: Vec<String> = stripped
        .split('-')
        .map(sanitize_segment)
        .filter(|s| !s.is_empty())
        .collect();
    if segs.len() > MAX_IMPORT_DEPTH {
        let tail = segs.split_off(MAX_IMPORT_DEPTH - 1).join("-");
        segs.push(tail);
    }
    if segs.is_empty() {
        segs.push("token".to_owned());
    }
    segs
}

pub(crate) fn sanitize_segment(seg: &str) -> String {
    seg.trim()
        .trim_start_matches('$')
        .replace(['{', '}', '.'], "_")
        .trim()
        .to_owned()
}

pub(crate) fn insert_dtcg_token(root: &mut Map<String, Value>, segs: &[String], token: Value) {
    if segs.is_empty() {
        return;
    }
    let mut cur = root;
    for seg in &segs[..segs.len() - 1] {
        let needs_promote = cur
            .get(seg)
            .is_some_and(|v| v.as_object().is_some_and(|o| o.contains_key("$value")));
        if needs_promote && let Some(existing) = cur.remove(seg) {
            let mut wrapper = Map::new();
            wrapper.insert("$root".to_owned(), existing);
            cur.insert(seg.clone(), Value::Object(wrapper));
        }
        let entry = cur
            .entry(seg.clone())
            .or_insert_with(|| Value::Object(Map::new()));
        if !entry.is_object() {
            *entry = Value::Object(Map::new());
        }
        cur = entry.as_object_mut().expect("object entry");
    }

    let leaf = &segs[segs.len() - 1];
    if let Some(existing) = cur.get_mut(leaf)
        && let Some(existing_obj) = existing.as_object_mut()
        && !existing_obj.contains_key("$value")
    {
        existing_obj.insert("$root".to_owned(), token);
    } else {
        cur.insert(leaf.clone(), token);
    }
}

pub(crate) fn collect_promoted_roots(
    val: &Value,
    prefix: &mut Vec<String>,
    out: &mut BTreeSet<String>,
) {
    let Some(obj) = val.as_object() else {
        return;
    };
    if obj.contains_key("$root") && !prefix.is_empty() {
        out.insert(format!("{{{}}}", prefix.join(".")));
    }
    for (k, v) in obj {
        if k.starts_with('$') {
            continue;
        }
        prefix.push(k.clone());
        collect_promoted_roots(v, prefix, out);
        prefix.pop();
    }
}

pub(crate) fn rewrite_promoted_aliases(val: &mut Value, promoted: &BTreeSet<String>) {
    let Some(obj) = val.as_object_mut() else {
        return;
    };
    if let Some(Value::String(s)) = obj.get_mut("$value")
        && promoted.contains(s.as_str())
    {
        s.pop();
        s.push_str(".$root}");
    }
    for (k, v) in obj.iter_mut() {
        if k != "$value" {
            rewrite_promoted_aliases(v, promoted);
        }
    }
}

pub(crate) fn count_leaf_tokens(val: &Value) -> usize {
    let Some(obj) = val.as_object() else {
        return 0;
    };
    if obj.contains_key("$value") {
        return 1;
    }
    let mut n = 0;
    for (k, v) in obj {
        if k.starts_with('$') && k != "$root" {
            continue;
        }
        n += count_leaf_tokens(v);
    }
    n
}

pub(crate) fn format_canonical_json(val: &Value) -> String {
    let canonical = canonicalize_json(val);
    let mut out = serde_json::to_string_pretty(&canonical).unwrap_or_else(|_| "{}".to_owned());
    out.push('\n');
    out
}

fn round4(v: f64) -> f64 {
    let r = (v * 10_000.0).round() / 10_000.0;
    if r == 0.0 { 0.0 } else { r }
}

fn round5(v: f64) -> f64 {
    let r = (v * 100_000.0).round() / 100_000.0;
    if r == 0.0 { 0.0 } else { r }
}
