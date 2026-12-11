//! Bidirectional interoperability adapters for Figma Variables and Tokens Studio.
//!
//! - [`import_figma_variables`]: converts Figma Variables REST API JSON (`variableCollections` +
//!   `variables`, including modes, RGBA colors, floats, and `VARIABLE_ALIAS` links) into canonical
//!   DTCG 2025.10 `.tokens.json` files, a `system.resolver.json`, and `kento.toml`.
//! - [`export_figma_variables`] & [`FigmaGenerator`]: compiles resolved Kento tokens (single or
//!   multi-context) into Figma Variables JSON (`plugin = "figma"`).
//! - [`import_tokens_studio`]: upgrades legacy Tokens Studio JSON (`value`/`type`, hex colors,
//!   string dimensions, `$themes`, `$metadata.tokenSetOrder`) into canonical DTCG 2025.10.

use crate::format::canonicalize_json;
use crate::react_native::{REM_TO_DP, dimension_to_dp_with_base};
use kento_color::{ColorComponent, ColorSpace, ColorValue};
use kento_core::{DurationUnit, FontFamilyValue, TokenGraph, TokenPath, TokenValue, TypedValue};
use kento_plugin::{GenerateContext, GeneratedFile, Generator, PluginError};
use kento_resolver::ResolvedToken;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum InteropError {
    #[error("failed to parse input JSON: {0}")]
    InvalidJson(#[from] serde_json::Error),
    #[error("invalid Figma Variables payload: {0}")]
    InvalidFigma(String),
    #[error("invalid Tokens Studio payload: {0}")]
    InvalidTokensStudio(String),
    #[error("invalid CSS token stylesheet: {0}")]
    InvalidCss(String),
    #[error("invalid Style Dictionary JSON payload: {0}")]
    InvalidStyleDictionary(String),
}

/// Output of importing an external design tool payload into a canonical Kento project.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportedProject {
    /// Relative path -> formatted file contents (`.tokens.json`, `system.resolver.json`, `kento.toml`).
    pub files: BTreeMap<PathBuf, String>,
    pub token_count: usize,
    pub sets_imported: usize,
    pub modes_imported: usize,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FigmaEnvelope {
    #[serde(default)]
    meta: Option<FigmaPayload>,
    #[serde(default)]
    variable_collections: BTreeMap<String, FigmaCollection>,
    #[serde(default)]
    variables: BTreeMap<String, FigmaVariable>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FigmaPayload {
    #[serde(default)]
    variable_collections: BTreeMap<String, FigmaCollection>,
    #[serde(default)]
    variables: BTreeMap<String, FigmaVariable>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FigmaCollection {
    #[serde(default)]
    id: String,
    name: String,
    #[serde(default)]
    default_mode_id: String,
    #[serde(default)]
    modes: Vec<FigmaMode>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FigmaMode {
    mode_id: String,
    name: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FigmaVariable {
    #[serde(default)]
    id: String,
    name: String,
    variable_collection_id: String,
    resolved_type: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    scopes: Vec<String>,
    #[serde(default)]
    values_by_mode: BTreeMap<String, Value>,
}

/// Imports a Figma Variables REST API JSON export into canonical DTCG 2025.10 files,
/// a `system.resolver.json`, and a starter `kento.toml`.
#[allow(clippy::too_many_lines)]
pub fn import_figma_variables(raw_json: &str) -> Result<ImportedProject, InteropError> {
    let env: FigmaEnvelope = serde_json::from_str(raw_json)?;
    let (collections, variables) = if let Some(meta) = env.meta {
        (meta.variable_collections, meta.variables)
    } else {
        (env.variable_collections, env.variables)
    };

    if collections.is_empty() && variables.is_empty() {
        return Err(InteropError::InvalidFigma(
            "expected 'variableCollections' and 'variables' (top-level or inside 'meta')"
                .to_owned(),
        ));
    }

    // Map Figma variable ID -> canonical DTCG dot path for VARIABLE_ALIAS resolution.
    let mut id_to_path: BTreeMap<String, String> = BTreeMap::new();
    for (key_id, var) in &variables {
        let segments = figma_name_to_segments(&var.name);
        // Leave room for token values within the JSON parser's nesting limit.
        if segments.len() > 124 {
            return Err(InteropError::InvalidFigma(format!(
                "variable '{key_id}' exceeds 124 token path segments"
            )));
        }
        let path = segments.join(".");
        id_to_path.insert(key_id.clone(), path.clone());
        if !var.id.is_empty() {
            id_to_path.insert(var.id.clone(), path);
        }
    }

    let mut files: BTreeMap<PathBuf, String> = BTreeMap::new();
    let mut resolver_sets = Map::new();
    let mut resolver_modifiers = Map::new();
    let mut resolution_order: Vec<Value> = Vec::new();
    let mut token_count = 0usize;
    let mut sets_imported = 0usize;
    let mut modes_imported = 0usize;

    for (col_key, col) in &collections {
        let col_id = if col.id.is_empty() { col_key } else { &col.id };
        let col_slug = slugify(&col.name);

        let col_vars: Vec<&FigmaVariable> = variables
            .values()
            .filter(|v| v.variable_collection_id == *col_id || v.variable_collection_id == *col_key)
            .collect();

        if col.modes.len() <= 1 {
            let mode_id = col
                .modes
                .first()
                .map_or(col.default_mode_id.as_str(), |m| m.mode_id.as_str());
            let mut doc = Map::new();
            for var in &col_vars {
                if let Some(raw_val) = var
                    .values_by_mode
                    .get(mode_id)
                    .or_else(|| var.values_by_mode.values().next())
                    && let Some(token_obj) = figma_var_to_dtcg(var, raw_val, &id_to_path)
                {
                    let segs = figma_name_to_segments(&var.name);
                    insert_nested_token(&mut doc, &segs, token_obj);
                    token_count += 1;
                }
            }

            let rel_path = format!("tokens/{col_slug}.tokens.json");
            let formatted = format_pretty_json(&Value::Object(doc));
            files.insert(PathBuf::from(&rel_path), formatted);

            resolver_sets.insert(
                col_slug.clone(),
                json!({ "sources": [{ "$ref": rel_path }] }),
            );
            resolution_order.push(json!({ "$ref": format!("#/sets/{col_slug}") }));
            sets_imported += 1;
            modes_imported += 1;
        } else {
            let mut contexts_obj = Map::new();
            let mut default_mode_slug = None;

            for mode in &col.modes {
                let mode_slug = slugify(&mode.name);
                if mode.mode_id == col.default_mode_id {
                    default_mode_slug = Some(mode_slug.clone());
                }

                let mut doc = Map::new();
                for var in &col_vars {
                    if let Some(raw_val) = var.values_by_mode.get(&mode.mode_id)
                        && let Some(token_obj) = figma_var_to_dtcg(var, raw_val, &id_to_path)
                    {
                        let segs = figma_name_to_segments(&var.name);
                        insert_nested_token(&mut doc, &segs, token_obj);
                        token_count += 1;
                    }
                }

                let rel_path = format!("tokens/{col_slug}/{mode_slug}.tokens.json");
                let formatted = format_pretty_json(&Value::Object(doc));
                files.insert(PathBuf::from(&rel_path), formatted);

                contexts_obj.insert(mode_slug, json!([{ "$ref": rel_path }]));
                modes_imported += 1;
            }

            let mut mod_obj = Map::new();
            mod_obj.insert("contexts".to_owned(), Value::Object(contexts_obj));
            if let Some(def) = default_mode_slug {
                mod_obj.insert("default".to_owned(), Value::String(def));
            }
            resolver_modifiers.insert(col_slug.clone(), Value::Object(mod_obj));
            resolution_order.push(json!({ "$ref": format!("#/modifiers/{col_slug}") }));
            sets_imported += 1;
        }
    }

    let resolver_val = build_resolver_json(resolver_sets, resolver_modifiers, resolution_order);
    files.insert(
        PathBuf::from("system.resolver.json"),
        format_pretty_json(&resolver_val),
    );
    files.insert(
        PathBuf::from("kento.toml"),
        starter_kento_toml("figma-design-system"),
    );

    Ok(ImportedProject {
        files,
        token_count,
        sets_imported,
        modes_imported,
    })
}

/// Exports resolved Kento tokens (optionally across multiple modifier contexts) into a
/// Figma Variables REST API-compatible JSON payload (`meta.variableCollections` + `meta.variables`).
#[must_use]
pub fn export_figma_variables(
    graph: &TokenGraph,
    default_mode_name: &str,
    modes: &BTreeMap<String, BTreeMap<TokenPath, ResolvedToken>>,
    preserve_references: bool,
) -> Value {
    export_figma_variables_with_base(
        graph,
        default_mode_name,
        modes,
        preserve_references,
        REM_TO_DP,
    )
}

/// Exports Figma Variables across one or more modes using the configured root font size.
#[allow(clippy::too_many_lines)]
#[must_use]
pub fn export_figma_variables_with_base(
    graph: &TokenGraph,
    default_mode_name: &str,
    modes: &BTreeMap<String, BTreeMap<TokenPath, ResolvedToken>>,
    preserve_references: bool,
    rem_base: f64,
) -> Value {
    let collection_id = "VariableCollectionId:kento";
    let mut mode_entries = Vec::new();
    let mut mode_ids: BTreeMap<String, String> = BTreeMap::new();
    let mut default_mode_id = String::new();

    for (idx, mode_name) in modes.keys().enumerate() {
        let mode_id = format!("mode:{}", idx + 1);
        if mode_name == default_mode_name || default_mode_id.is_empty() {
            default_mode_id.clone_from(&mode_id);
        }
        mode_entries.push(json!({
            "modeId": mode_id,
            "name": mode_name,
        }));
        mode_ids.insert(mode_name.clone(), mode_id);
    }

    // Collect union of all token paths across modes.
    let mut all_paths: BTreeSet<TokenPath> = BTreeSet::new();
    for tokens in modes.values() {
        for path in tokens.keys() {
            all_paths.insert(path.clone());
        }
    }

    let mut path_to_var_id: BTreeMap<TokenPath, String> = BTreeMap::new();
    for path in &all_paths {
        path_to_var_id.insert(path.clone(), format!("VariableID:{path}"));
    }

    let mut variable_ids = Vec::new();
    let mut variables_map = Map::new();

    for path in &all_paths {
        let var_id = path_to_var_id[path].clone();
        let sample = modes
            .get(default_mode_name)
            .and_then(|m| m.get(path))
            .or_else(|| modes.values().find_map(|m| m.get(path)));

        let Some(sample_tok) = sample else {
            continue;
        };
        let Some((resolved_type, scopes)) = dtcg_to_figma_type(sample_tok) else {
            continue;
        };

        let mut values_by_mode = Map::new();
        for (mode_name, tokens) in modes {
            let Some(tok) = tokens.get(path) else {
                continue;
            };
            let mode_id = &mode_ids[mode_name];

            let figma_val = if preserve_references
                && let Some(node) = graph.get(path)
                && let TokenValue::Alias(target_path) = &node.value
                && let Some(target_var_id) = path_to_var_id.get(target_path)
            {
                Some(json!({
                    "type": "VARIABLE_ALIAS",
                    "id": target_var_id,
                }))
            } else {
                resolved_token_to_figma_value(tok, rem_base)
            };

            if let Some(val) = figma_val {
                values_by_mode.insert(mode_id.clone(), val);
            }
        }

        if values_by_mode.is_empty() {
            continue;
        }

        variable_ids.push(Value::String(var_id.clone()));
        let figma_name = path.as_str().replace('.', "/");
        let description = sample_tok.description.clone().unwrap_or_default();

        variables_map.insert(
            var_id.clone(),
            json!({
                "id": var_id,
                "name": figma_name,
                "variableCollectionId": collection_id,
                "resolvedType": resolved_type,
                "description": description,
                "scopes": scopes,
                "valuesByMode": Value::Object(values_by_mode),
            }),
        );
    }

    let mut collections_map = Map::new();
    collections_map.insert(
        collection_id.to_owned(),
        json!({
            "id": collection_id,
            "name": "Design Tokens",
            "defaultModeId": default_mode_id,
            "modes": mode_entries,
            "variableIds": variable_ids,
        }),
    );

    json!({
        "meta": {
            "variableCollections": Value::Object(collections_map),
            "variables": Value::Object(variables_map),
        }
    })
}

/// Built-in Figma Variables JSON generator (`plugin = "figma"`).
pub struct FigmaGenerator;

impl Generator for FigmaGenerator {
    fn name(&self) -> &'static str {
        "figma"
    }

    fn generate(&self, ctx: &GenerateContext<'_>) -> Result<Vec<GeneratedFile>, PluginError> {
        let mut modes = BTreeMap::new();
        modes.insert("default".to_owned(), ctx.resolved.clone());
        let payload = export_figma_variables_with_base(
            ctx.graph,
            "default",
            &modes,
            ctx.target.preserve_references,
            ctx.target.rem_base,
        );
        let contents =
            serde_json::to_string_pretty(&payload).map_err(|err| PluginError::Generation {
                plugin: self.name().to_owned(),
                message: err.to_string(),
            })?;
        Ok(vec![GeneratedFile {
            path: ctx.target.output.clone(),
            contents: format!("{contents}\n"),
        }])
    }
}

/// Imports a Tokens Studio JSON document (legacy or mixed DTCG format with optional
/// `$themes` and `$metadata.tokenSetOrder`) into canonical DTCG 2025.10 files.
#[allow(clippy::too_many_lines)]
pub fn import_tokens_studio(raw_json: &str) -> Result<ImportedProject, InteropError> {
    let root: Value = serde_json::from_str(raw_json)?;
    let Some(root_obj) = root.as_object() else {
        return Err(InteropError::InvalidTokensStudio(
            "expected a JSON object at document root".to_owned(),
        ));
    };

    let set_order: Vec<String> = root_obj
        .get("$metadata")
        .and_then(|m| m.get("tokenSetOrder"))
        .and_then(Value::as_array)
        .map_or_default(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(ToOwned::to_owned)
                .collect()
        });

    let themes = root_obj
        .get("$themes")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    // Collect top-level token set names (everything not starting with '$').
    let mut set_names: Vec<String> = Vec::new();
    for ordered in &set_order {
        if root_obj.contains_key(ordered) && !ordered.starts_with('$') {
            set_names.push(ordered.clone());
        }
    }
    for key in root_obj.keys() {
        if !key.starts_with('$') && !set_names.contains(key) {
            set_names.push(key.clone());
        }
    }

    if set_names.is_empty() {
        return Err(InteropError::InvalidTokensStudio(
            "no token sets found at document root".to_owned(),
        ));
    }

    let mut files: BTreeMap<PathBuf, String> = BTreeMap::new();
    let mut set_file_paths: BTreeMap<String, String> = BTreeMap::new();
    let mut token_count = 0usize;

    for set_name in &set_names {
        let Some(set_val) = root_obj.get(set_name) else {
            continue;
        };
        let upgraded = upgrade_tokens_studio_node(set_val, None, &mut token_count);
        let slug = slugify(set_name);
        let rel_path = format!("tokens/{slug}.tokens.json");
        files.insert(PathBuf::from(&rel_path), format_pretty_json(&upgraded));
        set_file_paths.insert(set_name.clone(), rel_path);
    }

    let mut resolver_sets = Map::new();
    let mut resolver_modifiers = Map::new();
    let mut resolution_order: Vec<Value> = Vec::new();
    let mut modes_imported = 0usize;

    if themes.is_empty() {
        for set_name in &set_names {
            let slug = slugify(set_name);
            let rel_path = &set_file_paths[set_name];
            resolver_sets.insert(slug.clone(), json!({ "sources": [{ "$ref": rel_path }] }));
            resolution_order.push(json!({ "$ref": format!("#/sets/{slug}") }));
        }
        modes_imported = 1;
    } else {
        let mut contexts_obj = Map::new();
        let mut default_theme = None;

        for theme in &themes {
            let Some(theme_name) = theme.get("name").and_then(Value::as_str) else {
                continue;
            };
            let theme_slug = slugify(theme_name);
            if default_theme.is_none() {
                default_theme = Some(theme_slug.clone());
            }

            let mut sources: Vec<Value> = Vec::new();
            if let Some(selected) = theme.get("selectedTokenSets").and_then(Value::as_object) {
                for set_name in &set_names {
                    let status = selected
                        .get(set_name)
                        .and_then(Value::as_str)
                        .unwrap_or("disabled");
                    if status == "enabled" || status == "source" {
                        sources.push(json!({ "$ref": set_file_paths[set_name] }));
                    }
                }
            }

            if !sources.is_empty() {
                contexts_obj.insert(theme_slug, Value::Array(sources));
                modes_imported += 1;
            }
        }

        if !contexts_obj.is_empty() {
            let mut mod_obj = Map::new();
            mod_obj.insert("contexts".to_owned(), Value::Object(contexts_obj));
            if let Some(def) = default_theme {
                mod_obj.insert("default".to_owned(), Value::String(def));
            }
            resolver_modifiers.insert("theme".to_owned(), Value::Object(mod_obj));
            resolution_order.push(json!({ "$ref": "#/modifiers/theme" }));
        }
    }

    let resolver_val = build_resolver_json(resolver_sets, resolver_modifiers, resolution_order);
    files.insert(
        PathBuf::from("system.resolver.json"),
        format_pretty_json(&resolver_val),
    );
    files.insert(
        PathBuf::from("kento.toml"),
        starter_kento_toml("tokens-studio-design-system"),
    );

    Ok(ImportedProject {
        files,
        token_count,
        sets_imported: set_names.len(),
        modes_imported,
    })
}

fn upgrade_tokens_studio_node(
    node: &Value,
    inherited_type: Option<&str>,
    count: &mut usize,
) -> Value {
    let Some(obj) = node.as_object() else {
        return node.clone();
    };

    let own_type = obj
        .get("$type")
        .or_else(|| obj.get("type"))
        .and_then(Value::as_str);
    let effective_type = own_type.or(inherited_type);

    if let Some(raw_val) = obj.get("$value").or_else(|| obj.get("value")) {
        *count += 1;
        let mut out = Map::new();
        let canonical_type = effective_type.map(normalize_tokens_studio_type);
        if let Some(t) = canonical_type {
            out.insert("$type".to_owned(), Value::String(t.to_owned()));
        }
        let upgraded_val = upgrade_tokens_studio_value(raw_val, canonical_type);
        out.insert("$value".to_owned(), upgraded_val);

        if let Some(desc) = obj
            .get("$description")
            .or_else(|| obj.get("description"))
            .and_then(Value::as_str)
            && !desc.is_empty()
        {
            out.insert("$description".to_owned(), Value::String(desc.to_owned()));
        }
        if let Some(ext) = obj.get("$extensions") {
            out.insert("$extensions".to_owned(), ext.clone());
        }
        return Value::Object(out);
    }

    let mut out = Map::new();
    if let Some(t) = own_type {
        out.insert(
            "$type".to_owned(),
            Value::String(normalize_tokens_studio_type(t).to_owned()),
        );
    }
    if let Some(desc) = obj
        .get("$description")
        .or_else(|| obj.get("description"))
        .and_then(Value::as_str)
        && !desc.is_empty()
    {
        out.insert("$description".to_owned(), Value::String(desc.to_owned()));
    }
    for (k, v) in obj {
        if matches!(
            k.as_str(),
            "$type" | "type" | "$description" | "description"
        ) {
            continue;
        }
        out.insert(
            k.clone(),
            upgrade_tokens_studio_node(v, effective_type, count),
        );
    }
    Value::Object(out)
}

fn normalize_tokens_studio_type(raw: &str) -> &str {
    match raw {
        "spacing" | "sizing" | "borderRadius" | "borderWidth" | "fontSizes" => "dimension",
        "fontFamilies" => "fontFamily",
        "fontWeights" => "fontWeight",
        "lineHeights" | "opacity" => "number",
        "boxShadow" => "shadow",
        other => other,
    }
}

fn upgrade_tokens_studio_value(val: &Value, token_type: Option<&str>) -> Value {
    if let Some(s) = val.as_str() {
        let trimmed = s.trim();
        // Preserve DTCG aliases as-is.
        if trimmed.starts_with('{') && trimmed.ends_with('}') {
            return Value::String(trimmed.to_owned());
        }
        if token_type == Some("color")
            && let Some(color_val) = parse_legacy_hex_to_dtcg(trimmed)
        {
            return color_val;
        }
        if token_type == Some("dimension")
            && let Some(dim_val) = parse_legacy_dimension_to_dtcg(trimmed)
        {
            return dim_val;
        }
        if token_type == Some("duration")
            && let Some(dur_val) = parse_legacy_duration_to_dtcg(trimmed)
        {
            return dur_val;
        }
        if token_type == Some("number")
            && let Ok(n) = trimmed.parse::<f64>()
        {
            return json!(n);
        }
    }
    if let Some(n) = val.as_f64()
        && token_type == Some("dimension")
    {
        return json!({ "value": n, "unit": "px" });
    }
    val.clone()
}

/// Parses `#rgb`, `#rrggbb`, or `#rrggbbaa` into a canonical DTCG 2025.10 Color JSON object.
#[must_use]
pub fn parse_legacy_hex_to_dtcg(raw: &str) -> Option<Value> {
    let hex = raw.strip_prefix('#')?;
    if !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let (r, g, b, a) = match hex.len() {
        3 => {
            let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
            let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
            let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
            (r, g, b, 255u8)
        }
        6 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            (r, g, b, 255u8)
        }
        8 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            let a = u8::from_str_radix(&hex[6..8], 16).ok()?;
            (r, g, b, a)
        }
        _ => return None,
    };

    let rf = round6(f64::from(r) / 255.0);
    let gf = round6(f64::from(g) / 255.0);
    let bf = round6(f64::from(b) / 255.0);
    let af = round6(f64::from(a) / 255.0);
    let hex6 = format!("#{r:02x}{g:02x}{b:02x}");

    let color = ColorValue {
        color_space: ColorSpace::Srgb,
        components: [
            ColorComponent::Number(rf),
            ColorComponent::Number(gf),
            ColorComponent::Number(bf),
        ],
        alpha: af,
        hex: Some(hex6),
    };
    serde_json::to_value(color).ok()
}

fn parse_legacy_dimension_to_dtcg(raw: &str) -> Option<Value> {
    if let Some(num) = raw.strip_suffix("rem")
        && let Ok(v) = num.trim().parse::<f64>()
    {
        return Some(json!({ "value": v, "unit": "rem" }));
    }
    if let Some(num) = raw.strip_suffix("px")
        && let Ok(v) = num.trim().parse::<f64>()
    {
        return Some(json!({ "value": v, "unit": "px" }));
    }
    if let Ok(v) = raw.parse::<f64>() {
        return Some(json!({ "value": v, "unit": "px" }));
    }
    None
}

fn parse_legacy_duration_to_dtcg(raw: &str) -> Option<Value> {
    if let Some(num) = raw.strip_suffix("ms")
        && let Ok(v) = num.trim().parse::<f64>()
    {
        return Some(json!({ "value": v, "unit": "ms" }));
    }
    if let Some(num) = raw.strip_suffix('s')
        && let Ok(v) = num.trim().parse::<f64>()
    {
        return Some(json!({ "value": v, "unit": "s" }));
    }
    None
}

fn figma_var_to_dtcg(
    var: &FigmaVariable,
    raw_val: &Value,
    id_to_path: &BTreeMap<String, String>,
) -> Option<Value> {
    let mut obj = Map::new();

    // Check VARIABLE_ALIAS first.
    if let Some(val_obj) = raw_val.as_object()
        && val_obj.get("type").and_then(Value::as_str) == Some("VARIABLE_ALIAS")
        && let Some(target_id) = val_obj.get("id").and_then(Value::as_str)
        && let Some(target_path) = id_to_path.get(target_id)
    {
        if let Some(dtcg_type) = figma_type_to_dtcg(var) {
            obj.insert("$type".to_owned(), Value::String(dtcg_type.to_owned()));
        }
        obj.insert(
            "$value".to_owned(),
            Value::String(format!("{{{target_path}}}")),
        );
        if !var.description.is_empty() {
            obj.insert(
                "$description".to_owned(),
                Value::String(var.description.clone()),
            );
        }
        return Some(Value::Object(obj));
    }

    match var.resolved_type.as_str() {
        "COLOR" => {
            let color_obj = raw_val.as_object()?;
            let red = color_obj.get("r").and_then(Value::as_f64)?;
            let green = color_obj.get("g").and_then(Value::as_f64)?;
            let blue = color_obj.get("b").and_then(Value::as_f64)?;
            let alpha = color_obj.get("a").and_then(Value::as_f64).unwrap_or(1.0);
            let hex = format!(
                "#{:02x}{:02x}{:02x}",
                float_to_u8(red),
                float_to_u8(green),
                float_to_u8(blue)
            );
            let dtcg_color = ColorValue {
                color_space: ColorSpace::Srgb,
                components: [
                    ColorComponent::Number(round6(red)),
                    ColorComponent::Number(round6(green)),
                    ColorComponent::Number(round6(blue)),
                ],
                alpha: round6(alpha),
                hex: Some(hex),
            };
            obj.insert("$type".to_owned(), Value::String("color".to_owned()));
            obj.insert("$value".to_owned(), serde_json::to_value(dtcg_color).ok()?);
        }
        "FLOAT" => {
            let n = raw_val.as_f64()?;
            if is_figma_dimension(var) {
                obj.insert("$type".to_owned(), Value::String("dimension".to_owned()));
                obj.insert("$value".to_owned(), json!({ "value": n, "unit": "px" }));
            } else {
                obj.insert("$type".to_owned(), Value::String("number".to_owned()));
                obj.insert("$value".to_owned(), json!(n));
            }
        }
        "STRING" => {
            let s = raw_val.as_str()?;
            if var.scopes.iter().any(|sc| sc == "FONT_FAMILY") {
                obj.insert("$type".to_owned(), Value::String("fontFamily".to_owned()));
            }
            obj.insert("$value".to_owned(), Value::String(s.to_owned()));
        }
        "BOOLEAN" => {
            let b = raw_val.as_bool()?;
            obj.insert("$value".to_owned(), Value::Bool(b));
        }
        _ => return None,
    }

    if !var.description.is_empty() {
        obj.insert(
            "$description".to_owned(),
            Value::String(var.description.clone()),
        );
    }

    Some(Value::Object(obj))
}

fn figma_type_to_dtcg(var: &FigmaVariable) -> Option<&'static str> {
    match var.resolved_type.as_str() {
        "COLOR" => Some("color"),
        "FLOAT" => {
            if is_figma_dimension(var) {
                Some("dimension")
            } else {
                Some("number")
            }
        }
        "STRING" if var.scopes.iter().any(|sc| sc == "FONT_FAMILY") => Some("fontFamily"),
        _ => None,
    }
}

fn is_figma_dimension(var: &FigmaVariable) -> bool {
    const DIM_SCOPES: &[&str] = &[
        "GAP",
        "WIDTH_HEIGHT",
        "CORNER_RADIUS",
        "STROKE_FLOAT",
        "FONT_SIZE",
        "LINE_HEIGHT",
        "LETTER_SPACING",
        "PARAGRAPH_SPACING",
    ];
    if var.scopes.iter().any(|s| DIM_SCOPES.contains(&s.as_str())) {
        return true;
    }
    let lower = var.name.to_ascii_lowercase();
    lower.contains("spacing")
        || lower.contains("radius")
        || lower.contains("size")
        || lower.contains("padding")
        || lower.contains("width")
        || lower.contains("gap")
}

fn dtcg_to_figma_type(tok: &ResolvedToken) -> Option<(&'static str, Vec<&'static str>)> {
    let typed = tok.typed.as_ref()?;
    match typed {
        TypedValue::Color(_) => Some(("COLOR", vec!["ALL_FILLS", "STROKE_COLOR"])),
        TypedValue::Dimension(_) => Some(("FLOAT", vec!["GAP", "WIDTH_HEIGHT", "CORNER_RADIUS"])),
        TypedValue::Number(_) | TypedValue::FontWeight(_) | TypedValue::Duration(_) => {
            Some(("FLOAT", vec!["ALL_SCOPES"]))
        }
        TypedValue::FontFamily(_) => Some(("STRING", vec!["FONT_FAMILY"])),
        _ => None,
    }
}

fn resolved_token_to_figma_value(tok: &ResolvedToken, rem_base: f64) -> Option<Value> {
    let typed = tok.typed.as_ref()?;
    match typed {
        TypedValue::Color(c) => {
            let [r, g, b] = c.to_srgb().ok()?;
            Some(json!({
                "r": round6(r.clamp(0.0, 1.0)),
                "g": round6(g.clamp(0.0, 1.0)),
                "b": round6(b.clamp(0.0, 1.0)),
                "a": round6(c.alpha.clamp(0.0, 1.0)),
            }))
        }
        TypedValue::Dimension(d) => Some(json!(dimension_to_dp_with_base(*d, rem_base))),
        TypedValue::Duration(d) => {
            let ms = match d.unit {
                DurationUnit::Ms => d.value,
                DurationUnit::S => d.value * 1000.0,
            };
            Some(json!(ms))
        }
        TypedValue::Number(n) => Some(json!(n)),
        TypedValue::FontWeight(fw) => Some(json!(f64::from(fw.to_numeric()))),
        TypedValue::FontFamily(ff) => {
            let primary = match ff {
                FontFamilyValue::Single(s) => s.clone(),
                FontFamilyValue::Stack(list) => list.first().cloned().unwrap_or_default(),
            };
            Some(Value::String(primary))
        }
        _ => None,
    }
}

fn figma_name_to_segments(name: &str) -> Vec<String> {
    name.split(['/', '.'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|seg| {
            seg.chars()
                .filter(|c| !matches!(c, '{' | '}' | '$'))
                .map(|c| if c.is_whitespace() { '-' } else { c })
                .collect::<String>()
        })
        .filter(|s| !s.is_empty())
        .collect()
}

fn insert_nested_token(root: &mut Map<String, Value>, segments: &[String], token: Value) {
    let Some((first, rest)) = segments.split_first() else {
        return;
    };
    if rest.is_empty() {
        root.insert(first.clone(), token);
        return;
    }
    let entry = root
        .entry(first.clone())
        .or_insert_with(|| Value::Object(Map::new()));
    if !entry.is_object() {
        *entry = Value::Object(Map::new());
    }
    if let Some(child) = entry.as_object_mut() {
        insert_nested_token(child, rest, token);
    }
}

fn build_resolver_json(
    sets: Map<String, Value>,
    modifiers: Map<String, Value>,
    resolution_order: Vec<Value>,
) -> Value {
    let mut obj = Map::new();
    obj.insert("version".to_owned(), Value::String("2025.10".to_owned()));
    if !sets.is_empty() {
        obj.insert("sets".to_owned(), Value::Object(sets));
    }
    if !modifiers.is_empty() {
        obj.insert("modifiers".to_owned(), Value::Object(modifiers));
    }
    obj.insert("resolutionOrder".to_owned(), Value::Array(resolution_order));
    Value::Object(obj)
}

fn format_pretty_json(val: &Value) -> String {
    let canonical = canonicalize_json(val);
    let rendered = serde_json::to_string_pretty(&canonical).unwrap_or_else(|_| "{}".to_owned());
    format!("{rendered}\n")
}

fn starter_kento_toml(name: &str) -> String {
    format!(
        r#"[project]
name = "{name}"
spec = "2025.10"
resolver = "system.resolver.json"

[targets.css]
plugin = "css"
output = "dist/css/tokens.css"
preserve_references = true
contexts = true

[targets.typescript]
plugin = "typescript"
output = "dist/typescript/tokens.ts"

[validation]
strict = true
"#
    )
}

fn slugify(raw: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    let trimmed = out.trim_end_matches('-');
    if trimmed.is_empty() {
        "tokens".to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn round6(v: f64) -> f64 {
    (v * 1_000_000.0).round() / 1_000_000.0
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn float_to_u8(v: f64) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// Exports a single- or multi-context DTCG 2025.10 token graph into Tokens Studio JSON
/// (`{ global: { ... }, <context>: { ... }, $themes: [...], $metadata: { tokenSetOrder: [...] } }`).
#[must_use]
pub fn export_tokens_studio(
    graph: &TokenGraph,
    default_set: &str,
    sets: &BTreeMap<String, BTreeMap<TokenPath, ResolvedToken>>,
    preserve_references: bool,
) -> Value {
    let mut root = Map::new();
    let mut set_order: Vec<Value> = Vec::new();
    let mut themes: Vec<Value> = Vec::new();

    // Always emit the default/base set first as "global" (or `default_set`).
    let ordered_keys: Vec<String> = {
        let mut keys = Vec::new();
        if sets.contains_key(default_set) {
            keys.push(default_set.to_owned());
        }
        for k in sets.keys() {
            if k != default_set {
                keys.push(k.clone());
            }
        }
        keys
    };

    let base_tokens = sets.get(default_set);
    for set_name in &ordered_keys {
        let Some(tokens) = sets.get(set_name) else {
            continue;
        };
        let is_base = set_name == default_set;
        let mut set_obj = Map::new();

        for (path, tok) in tokens {
            if !is_base
                && let Some(base) = base_tokens
                && base.get(path).is_some_and(|bt| bt.value == tok.value)
            {
                continue;
            }
            let ts_val = if preserve_references
                && is_base
                && let Some(node) = graph.get(path)
                && let TokenValue::Alias(target) = &node.value
            {
                Value::String(format!("{{{target}}}"))
            } else {
                resolved_token_to_tokens_studio_value(tok)
            };

            let mut entry = Map::new();
            entry.insert("value".to_owned(), ts_val);
            if let Some(ty) = tok.token_type {
                entry.insert(
                    "type".to_owned(),
                    Value::String(tokens_studio_type_name(ty).to_owned()),
                );
            }
            if let Some(desc) = &tok.description {
                entry.insert("description".to_owned(), Value::String(desc.clone()));
            }
            insert_tokens_studio_entry(&mut set_obj, path.as_str(), Value::Object(entry));
        }

        if !set_obj.is_empty() || is_base {
            root.insert(set_name.clone(), Value::Object(set_obj));
            set_order.push(Value::String(set_name.clone()));

            let mut selected = Map::new();
            selected.insert(default_set.to_owned(), Value::String("enabled".to_owned()));
            if !is_base {
                selected.insert(set_name.clone(), Value::String("enabled".to_owned()));
            }
            themes.push(json!({
                "id": format!("kento-theme-{set_name}"),
                "name": set_name,
                "selectedTokenSets": Value::Object(selected),
            }));
        }
    }

    if ordered_keys.len() > 1 {
        root.insert("$themes".to_owned(), Value::Array(themes));
    }
    root.insert(
        "$metadata".to_owned(),
        json!({ "tokenSetOrder": set_order }),
    );
    Value::Object(root)
}

fn tokens_studio_type_name(ty: kento_core::TokenType) -> &'static str {
    use kento_core::TokenType;
    match ty {
        TokenType::Color => "color",
        TokenType::Dimension => "dimension",
        TokenType::FontFamily => "fontFamilies",
        TokenType::FontWeight => "fontWeights",
        TokenType::Duration => "duration",
        TokenType::CubicBezier => "cubicBezier",
        TokenType::Number => "number",
        TokenType::StrokeStyle => "strokeStyle",
        TokenType::Border => "border",
        TokenType::Transition => "transition",
        TokenType::Shadow => "boxShadow",
        TokenType::Gradient => "gradient",
        TokenType::Typography => "typography",
    }
}

fn resolved_token_to_tokens_studio_value(tok: &ResolvedToken) -> Value {
    let Some(typed) = &tok.typed else {
        return tok.value.clone();
    };
    match typed {
        TypedValue::Color(c) => {
            let [r, g, b] = c.to_srgb_gamut_mapped().unwrap_or([0.0, 0.0, 0.0]);
            let r8 = float_to_u8(r);
            let g8 = float_to_u8(g);
            let b8 = float_to_u8(b);
            let a8 = float_to_u8(c.alpha);
            if a8 == 255 {
                Value::String(format!("#{r8:02x}{g8:02x}{b8:02x}"))
            } else {
                Value::String(format!("#{r8:02x}{g8:02x}{b8:02x}{a8:02x}"))
            }
        }
        TypedValue::Dimension(d) => {
            let unit = match d.unit {
                kento_core::DimensionUnit::Px => "px",
                kento_core::DimensionUnit::Rem => "rem",
            };
            Value::String(format!("{}{unit}", d.value))
        }
        TypedValue::Duration(d) => {
            let unit = match d.unit {
                kento_core::DurationUnit::Ms => "ms",
                kento_core::DurationUnit::S => "s",
            };
            Value::String(format!("{}{unit}", d.value))
        }
        TypedValue::FontFamily(ff) => match ff {
            FontFamilyValue::Single(s) => Value::String(s.clone()),
            FontFamilyValue::Stack(v) => Value::String(v.join(", ")),
        },
        TypedValue::FontWeight(fw) => Value::String(fw.to_numeric().to_string()),
        TypedValue::Number(n) => json!(n),
        _ => Value::String(crate::format_css_value(tok)),
    }
}

fn insert_tokens_studio_entry(root: &mut Map<String, Value>, dot_path: &str, value: Value) {
    let trimmed = dot_path.strip_suffix(".$root").unwrap_or(dot_path);
    let segments: Vec<&str> = trimmed.split('.').filter(|s| !s.is_empty()).collect();
    if segments.is_empty() {
        return;
    }

    let mut cursor = root;
    for (idx, seg) in segments.iter().enumerate() {
        if idx + 1 == segments.len() {
            cursor.insert((*seg).to_owned(), value);
            return;
        }
        cursor = cursor
            .entry((*seg).to_owned())
            .or_insert_with(|| Value::Object(Map::new()))
            .as_object_mut()
            .expect("inserted group object");
    }
}

/// Built-in Tokens Studio JSON export generator (`plugin = "tokens-studio"`).
pub struct TokensStudioGenerator;

impl Generator for TokensStudioGenerator {
    fn name(&self) -> &'static str {
        "tokens-studio"
    }

    fn generate(&self, ctx: &GenerateContext<'_>) -> Result<Vec<GeneratedFile>, PluginError> {
        let mut sets = BTreeMap::new();
        sets.insert("global".to_owned(), ctx.resolved.clone());
        let payload =
            export_tokens_studio(ctx.graph, "global", &sets, ctx.target.preserve_references);
        let contents =
            serde_json::to_string_pretty(&payload).map_err(|err| PluginError::Generation {
                plugin: self.name().to_owned(),
                message: err.to_string(),
            })?;
        Ok(vec![GeneratedFile {
            path: ctx.target.output.clone(),
            contents: format!("{contents}\n"),
        }])
    }
}
