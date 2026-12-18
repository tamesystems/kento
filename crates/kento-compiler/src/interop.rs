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
use crate::import_names::{ImportOptions, NameHint};
use crate::react_native::{REM_TO_DP, dimension_to_dp_with_base};
use crate::tokens_studio_heights;
use crate::tokens_studio_values::{References, export_value, import_value};
use kento_color::{ColorComponent, ColorSpace, ColorValue};
use kento_core::{
    DurationUnit, FontFamilyValue, TokenGraph, TokenPath, TokenRole, TokenValue, TypedValue, role,
};
use kento_plugin::{GenerateContext, GeneratedFile, Generator, PluginError};
use kento_resolver::ResolvedToken;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet, HashSet};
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
    #[error("invalid root key: {0}")]
    InvalidRootKey(String),
}

/// Output of importing an external design tool payload into a canonical Kento project.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportedProject {
    /// Relative path -> formatted file contents (`.tokens.json`, `system.resolver.json`, `kento.toml`).
    pub files: BTreeMap<PathBuf, String>,
    pub token_count: usize,
    pub sets_imported: usize,
    pub modes_imported: usize,
    /// What the import could not carry over and left for `kento check` to report, one
    /// message each. Empty for an input that came through whole.
    #[serde(default)]
    pub warnings: Vec<String>,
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

impl FigmaVariable {
    fn has_scope(&self, wanted: &[&str]) -> bool {
        self.scopes
            .iter()
            .flatten()
            .any(|scope| wanted.contains(&scope.as_str()))
    }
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
    /// `None` when the variable has no `scopes` key, which is not the same as an empty array
    /// (a variable hidden from every picker).
    #[serde(default)]
    scopes: Option<Vec<String>>,
    #[serde(default)]
    values_by_mode: BTreeMap<String, Value>,
}

/// Imports a Figma Variables REST API JSON export into canonical DTCG 2025.10 files,
/// a `system.resolver.json`, and a starter `kento.toml`.
pub fn import_figma_variables(raw_json: &str) -> Result<ImportedProject, InteropError> {
    import_figma_variables_with(raw_json, ImportOptions::default())
}

/// [`import_figma_variables`] with [`ImportOptions`].
///
/// With `roles`, whether a FLOAT variable is a `px` dimension or a number is decided in
/// this order:
///
/// 1. Its scopes, when they are unambiguous: a length scope (`GAP`, `WIDTH_HEIGHT`,
///    `CORNER_RADIUS`, `STROKE_FLOAT`, `FONT_SIZE`, `LINE_HEIGHT`, `LETTER_SPACING`,
///    `PARAGRAPH_SPACING`, `EFFECT_FLOAT`, `PARAGRAPH_INDENT`) makes a dimension, a
///    plain-number scope (`OPACITY`, `FONT_WEIGHT`) a number. Scopes of both kinds decide
///    nothing, whichever length scope it is: `GAP` beside `FONT_WEIGHT` is as undecided as
///    `EFFECT_FLOAT` beside `OPACITY`.
/// 2. Otherwise its name, read as words (see [`crate::import_names`]).
///
/// An alias and its target have one type, so variables linked by aliases, in any mode, are
/// decided together: scopes anywhere in the chain beat names, a length named anywhere makes
/// the others lengths, and a chain with a length-scoped and a number-scoped variable is an
/// error ([`InteropError::InvalidFigma`]), because no project with both could build.
#[allow(clippy::too_many_lines)]
pub fn import_figma_variables_with(
    raw_json: &str,
    options: ImportOptions,
) -> Result<ImportedProject, InteropError> {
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

    let kinds = FloatKinds::of(&variables, options)?;
    let kinds = &kinds;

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
                    && let Some(token_obj) = figma_var_to_dtcg(var, raw_val, &id_to_path, kinds)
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
                        && let Some(token_obj) = figma_var_to_dtcg(var, raw_val, &id_to_path, kinds)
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
        warnings: Vec::new(),
    })
}

/// [`export_figma_variables`], checked like `kento export figma`: two tokens that would be one
/// variable name in a collection are an error instead of a silent overwrite.
///
/// `destination` only labels the diagnostics.
///
/// # Errors
/// The collisions among the exported variables.
pub fn export_figma_variables_checked(
    graph: &TokenGraph,
    default_mode_name: &str,
    modes: &BTreeMap<String, BTreeMap<TokenPath, ResolvedToken>>,
    preserve_references: bool,
    destination: &std::path::Path,
) -> Result<Value, crate::ledger::CollisionReport> {
    crate::ledger::checked_export("export", "figma", destination, || {
        export_figma_variables(graph, default_mode_name, modes, preserve_references)
    })
}

/// Exports resolved Kento tokens (optionally across multiple modifier contexts) into a
/// Figma Variables REST API-compatible JSON payload (`meta.variableCollections` + `meta.variables`).
///
/// This returns the document as written, without checking it: inside a build the emission
/// ledger does that, and on its own nothing does. Call [`export_figma_variables_checked`]
/// (or wrap any export in [`ledger::checked_export`](crate::ledger::checked_export)) to get
/// the collision check `kento export` runs.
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
#[must_use]
pub fn export_figma_variables_with_base(
    graph: &TokenGraph,
    default_mode_name: &str,
    modes: &BTreeMap<String, BTreeMap<TokenPath, ResolvedToken>>,
    preserve_references: bool,
    rem_base: f64,
) -> Value {
    export_figma(
        graph,
        default_mode_name,
        modes,
        preserve_references,
        rem_base,
        false,
    )
}

/// [`export_figma_variables_with_base`]; with `roles`, each variable's scopes come from its
/// imported scopes or its token role in place of the fixed per-type list.
#[allow(clippy::too_many_lines)]
pub(crate) fn export_figma(
    graph: &TokenGraph,
    default_mode_name: &str,
    modes: &BTreeMap<String, BTreeMap<TokenPath, ResolvedToken>>,
    preserve_references: bool,
    rem_base: f64,
    roles: bool,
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
        let scopes: Vec<String> = if roles {
            figma_role_scopes(sample_tok, resolved_type)
        } else {
            scopes.into_iter().map(ToOwned::to_owned).collect()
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
                crate::ledger::role_seen(
                    path,
                    mode_name,
                    tok.token_type,
                    tok.role,
                    !roles && roles_change(sample_tok),
                );
                values_by_mode.insert(mode_id.clone(), val);
            }
        }

        if values_by_mode.is_empty() {
            continue;
        }

        variable_ids.push(Value::String(var_id.clone()));
        let figma_name = path.as_str().replace('.', "/");
        // Figma identifies a variable to designers by its name within the collection.
        crate::ledger::record(path, || {
            crate::ledger::Emit::new(
                crate::ledger::Scope::file("Figma variable names (collection 'Design Tokens')"),
                &figma_name,
            )
        });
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
        let payload = export_figma(
            ctx.graph,
            "default",
            &modes,
            ctx.target.preserve_references,
            ctx.target.rem_base,
            ctx.target.roles,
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
pub fn import_tokens_studio(raw_json: &str) -> Result<ImportedProject, InteropError> {
    import_tokens_studio_with(raw_json, None)
}

/// [`import_tokens_studio`], reading a document exported with a [`RootKey`]: a token at the
/// child key `root_key` becomes its group's `$root` token again, and every reference to it
/// (`{color.blue.DEFAULT}`) is rewritten to match (`{color.blue.$root}`). A group at that key
/// is left as it is.
#[allow(clippy::too_many_lines)]
pub fn import_tokens_studio_with(
    raw_json: &str,
    root_key: Option<&RootKey>,
) -> Result<ImportedProject, InteropError> {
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
    // The token document of each set, by the path it is written at.
    let mut documents: BTreeMap<String, Value> = BTreeMap::new();
    let mut natives: BTreeSet<tokens_studio_heights::Place> = BTreeSet::new();
    let mut set_file_paths: BTreeMap<String, String> = BTreeMap::new();
    let mut token_count = 0usize;

    // Which tokens sit at the root key, in any set: a reference names one of them whichever
    // set it is written in.
    let mut roots = BTreeSet::new();
    if let Some(root_key) = root_key {
        for set_name in &set_names {
            if let Some(set_val) = root_obj.get(set_name) {
                collect_root_key_tokens(set_val, "", root_key.as_str(), &mut roots);
            }
        }
    }
    for set_name in &set_names {
        let Some(set_val) = root_obj.get(set_name) else {
            continue;
        };
        let mut upgrade = StudioUpgrade {
            set: set_name,
            root_key,
            roots: &roots,
            count: &mut token_count,
            at: Vec::new(),
            natives: Vec::new(),
        };
        let upgraded = upgrade.node(set_val, None, "")?;
        let slug = slugify(set_name);
        let rel_path = format!("tokens/{slug}.tokens.json");
        natives.extend(
            upgrade
                .natives
                .into_iter()
                .map(|path| (rel_path.clone(), path)),
        );
        documents.insert(rel_path.clone(), upgraded);
        set_file_paths.insert(set_name.clone(), rel_path);
    }

    let mut resolver_sets = Map::new();
    let mut resolver_modifiers = Map::new();
    let mut resolution_order: Vec<Value> = Vec::new();
    let mut modes_imported = 0usize;
    let mut theme_contexts: Vec<String> = Vec::new();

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
                theme_contexts.push(theme_slug.clone());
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
    let settled = tokens_studio_heights::settle(
        &mut documents,
        &natives,
        |kept| collect_inherited_tokens(root_obj, &set_names, &set_file_paths, root_key, kept),
        &resolver_val,
        &theme_contexts,
    );
    for (rel_path, document) in &documents {
        files.insert(PathBuf::from(rel_path), format_pretty_json(document));
    }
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
        warnings: settled.warnings,
    })
}

fn is_tokens_studio_token(node: &Value) -> bool {
    node.as_object()
        .is_some_and(|object| object.contains_key("$value") || object.contains_key("value"))
}

fn child_path(group: &str, key: &str) -> String {
    if group.is_empty() {
        key.to_owned()
    } else {
        format!("{group}.{key}")
    }
}

/// The dotted document path of every token at child key `root_key` under `node`.
fn collect_root_key_tokens(node: &Value, at: &str, root_key: &str, out: &mut BTreeSet<String>) {
    let Some(object) = node.as_object() else {
        return;
    };
    if is_tokens_studio_token(node) {
        return;
    }
    for (key, child) in object {
        let path = child_path(at, key);
        if key == root_key && is_tokens_studio_token(child) {
            out.insert(path);
        } else {
            collect_root_key_tokens(child, &path, root_key, out);
        }
    }
}

/// Tokens whose `$type` is not their own (written from an enclosing group of the same
/// set), collected lazily only when line-height settlement runs, and pruned to `kept` when
/// reachability pruning is active.
fn collect_inherited_tokens(
    root_obj: &Map<String, Value>,
    set_names: &[String],
    set_file_paths: &BTreeMap<String, String>,
    root_key: Option<&RootKey>,
    kept: Option<&HashSet<String>>,
) -> HashSet<tokens_studio_heights::Place> {
    let mut out = HashSet::new();
    let root_key = root_key.map(RootKey::as_str);
    let mut path = Vec::new();
    let mut dotted = String::new();
    for set_name in set_names {
        let Some(set_val) = root_obj.get(set_name) else {
            continue;
        };
        let Some(rel_path) = set_file_paths.get(set_name) else {
            continue;
        };
        collect_inherited_node(
            set_val,
            None,
            root_key,
            rel_path,
            kept,
            &mut path,
            &mut dotted,
            &mut out,
        );
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn collect_inherited_node(
    node: &Value,
    inherited_type: Option<&str>,
    root_key: Option<&str>,
    rel_path: &str,
    kept: Option<&HashSet<String>>,
    path: &mut Vec<String>,
    dotted: &mut String,
    out: &mut HashSet<tokens_studio_heights::Place>,
) {
    let Some(obj) = node.as_object() else {
        return;
    };
    let own_type = obj
        .get("$type")
        .or_else(|| obj.get("type"))
        .and_then(Value::as_str);
    if obj.contains_key("$value") || obj.contains_key("value") {
        if own_type.is_none() && inherited_type.is_some() {
            out.insert((rel_path.to_owned(), path.clone()));
        }
        return;
    }
    let effective_type = own_type.or(inherited_type);
    let renamed = root_key.filter(|key| obj.get(*key).is_some_and(is_tokens_studio_token));
    for (k, v) in obj {
        if matches!(
            k.as_str(),
            "$type" | "type" | "$description" | "description"
        ) || (k.starts_with('$') && k != "$root")
        {
            continue;
        }
        let key = if renamed == Some(k.as_str()) {
            "$root"
        } else {
            k.as_str()
        };
        let prev_len = dotted.len();
        if prev_len > 0 {
            dotted.push('.');
        }
        dotted.push_str(key);
        if kept.is_none_or(|kept| kept.contains(dotted.as_str())) {
            path.push(key.to_owned());
            collect_inherited_node(
                v,
                effective_type,
                root_key,
                rel_path,
                kept,
                path,
                dotted,
                out,
            );
            path.pop();
        }
        dotted.truncate(prev_len);
    }
}

/// One set of a Tokens Studio document on its way to DTCG.
struct StudioUpgrade<'a> {
    set: &'a str,
    root_key: Option<&'a RootKey>,
    /// See [`collect_root_key_tokens`], over every set.
    roots: &'a BTreeSet<String>,
    count: &'a mut usize,
    /// The keys, as they are written out, from the root of the set to the node being read.
    at: Vec<String>,
    /// Where the set itself says `lineHeights`: on a token, or on a group.
    natives: Vec<Vec<String>>,
}

impl StudioUpgrade<'_> {
    /// `path` is where `node` sits in the set, in the document's own keys.
    fn node(
        &mut self,
        node: &Value,
        inherited_type: Option<&str>,
        path: &str,
    ) -> Result<Value, InteropError> {
        let Some(obj) = node.as_object() else {
            return Ok(node.clone());
        };

        let own_type = obj
            .get("$type")
            .or_else(|| obj.get("type"))
            .and_then(Value::as_str);
        let effective_type = own_type.or(inherited_type);

        if let Some(raw_val) = obj.get("$value").or_else(|| obj.get("value")) {
            let is_dtcg = obj.contains_key("$value");
            *self.count += 1;
            let mut out = Map::new();
            let canonical_type = effective_type.map(normalize_tokens_studio_type);
            if let Some(t) = canonical_type {
                out.insert("$type".to_owned(), Value::String(t.to_owned()));
            }
            let mut upgraded_val = upgrade_tokens_studio_value(raw_val, canonical_type, is_dtcg);
            if let Some(root_key) = self.root_key {
                root_key.restore_references(&mut upgraded_val, self.roots);
            }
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
            // Tokens Studio reads a `lineHeights` token as pixels, which the DTCG type does
            // not say: the typography that refers to it is settled once every set is read,
            // by the type the token has in each theme.
            if own_type == Some("lineHeights") {
                self.natives.push(self.at.clone());
            }
            return Ok(Value::Object(out));
        }

        // The token at the root key becomes this group's `$root`: a `$root` already here
        // (a document that mixes both spellings) would be the same key twice.
        let root_key = self.root_key.map(RootKey::as_str);
        let renamed = root_key.filter(|key| obj.get(*key).is_some_and(is_tokens_studio_token));
        if let Some(key) = renamed
            && obj.contains_key("$root")
        {
            let (keyed, root) = (child_path(path, key), child_path(path, "$root"));
            return Err(InteropError::InvalidTokensStudio(format!(
                "set '{}': tokens '{keyed}' and '{root}' would both be imported as '{root}' \
                 (with root key `{key}` a token at that key is its group's `$root`); remove \
                 or rename one of them, or import with another root key",
                self.set
            )));
        }

        let mut out = Map::new();
        if let Some(t) = own_type {
            out.insert(
                "$type".to_owned(),
                Value::String(normalize_tokens_studio_type(t).to_owned()),
            );
            // The same for a group: its untyped tokens, in this set or another, are pixels.
            if t == "lineHeights" {
                self.natives.push(self.at.clone());
            }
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
            let key = if renamed == Some(k.as_str()) {
                "$root"
            } else {
                k.as_str()
            };
            self.at.push(key.to_owned());
            let child = self.node(v, effective_type, &child_path(path, k));
            self.at.pop();
            out.insert(key.to_owned(), child?);
        }
        Ok(Value::Object(out))
    }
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

fn upgrade_tokens_studio_value(val: &Value, token_type: Option<&str>, is_dtcg: bool) -> Value {
    if let Some(read) = import_value(val, token_type, is_dtcg) {
        return read;
    }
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
    kinds: &FloatKinds,
) -> Option<Value> {
    let mut obj = Map::new();

    // Check VARIABLE_ALIAS first.
    if let Some(val_obj) = raw_val.as_object()
        && val_obj.get("type").and_then(Value::as_str) == Some("VARIABLE_ALIAS")
        && let Some(target_id) = val_obj.get("id").and_then(Value::as_str)
        && let Some(target_path) = id_to_path.get(target_id)
    {
        if let Some(dtcg_type) = figma_type_to_dtcg(var, kinds) {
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
        keep_figma_scopes(var, &mut obj);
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
            if kinds.is_dimension(var) {
                obj.insert("$type".to_owned(), Value::String("dimension".to_owned()));
                obj.insert("$value".to_owned(), json!({ "value": n, "unit": "px" }));
            } else {
                obj.insert("$type".to_owned(), Value::String("number".to_owned()));
                obj.insert("$value".to_owned(), json!(n));
            }
        }
        "STRING" => {
            let s = raw_val.as_str()?;
            if var.has_scope(&["FONT_FAMILY"]) {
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

    keep_figma_scopes(var, &mut obj);
    Some(Value::Object(obj))
}

/// Keeps the variable's scopes, verbatim, under `$extensions["org.kento.figmaScopes"]`: they
/// say what the variable is for, which its type does not. An empty array is kept too; only a
/// variable without a `scopes` key gets no extension.
fn keep_figma_scopes(var: &FigmaVariable, token: &mut Map<String, Value>) {
    if let Some(scopes) = &var.scopes {
        token.insert(
            "$extensions".to_owned(),
            json!({ role::FIGMA_SCOPES_EXTENSION: scopes }),
        );
    }
}

fn figma_type_to_dtcg(var: &FigmaVariable, kinds: &FloatKinds) -> Option<&'static str> {
    match var.resolved_type.as_str() {
        "COLOR" => Some("color"),
        "FLOAT" => {
            if kinds.is_dimension(var) {
                Some("dimension")
            } else {
                Some("number")
            }
        }
        "STRING" if var.has_scope(&["FONT_FAMILY"]) => Some("fontFamily"),
        _ => None,
    }
}

/// Scopes that have always made a FLOAT a dimension.
const LENGTH_SCOPES: &[&str] = &[
    "GAP",
    "WIDTH_HEIGHT",
    "CORNER_RADIUS",
    "STROKE_FLOAT",
    "FONT_SIZE",
    "LINE_HEIGHT",
    "LETTER_SPACING",
    "PARAGRAPH_SPACING",
];
/// Scopes that are lengths too (a blur radius, an indent), read with `roles` only.
const MORE_LENGTH_SCOPES: &[&str] = &["EFFECT_FLOAT", "PARAGRAPH_INDENT"];
/// Scopes of a plain number, read with `roles` only.
const NUMBER_SCOPES: &[&str] = &["OPACITY", "FONT_WEIGHT"];

/// What says that a FLOAT variable is a length or a number, strongest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FloatEvidence {
    ScopeLength,
    ScopeNumber,
    NameLength,
    Nothing,
}

impl FloatEvidence {
    fn of(var: &FigmaVariable, options: ImportOptions) -> Self {
        let length = var.has_scope(LENGTH_SCOPES) || var.has_scope(MORE_LENGTH_SCOPES);
        let number = var.has_scope(NUMBER_SCOPES);
        match (length, number) {
            (true, false) => Self::ScopeLength,
            (false, true) => Self::ScopeNumber,
            // No such scope, or both kinds: the scopes do not decide.
            _ if NameHint::new(&var.name, options).length() => Self::NameLength,
            _ => Self::Nothing,
        }
    }
}

/// The representative of `at`'s group in a union-find forest.
fn group_of(group: &mut [usize], mut at: usize) -> usize {
    while group[at] != at {
        group[at] = group[group[at]];
        at = group[at];
    }
    at
}

/// Which FLOAT variables are dimensions.
struct FloatKinds {
    /// With `roles`: the variables decided to be dimensions, by address. A variable does
    /// not know its key in the payload, and its `id` may be absent or repeated.
    decided: Option<BTreeSet<*const FigmaVariable>>,
}

impl FloatKinds {
    /// Without `roles` every variable is judged alone, as it always was. With `roles`,
    /// variables linked by aliases are decided together (see
    /// [`import_figma_variables_with`]).
    fn of(
        variables: &BTreeMap<String, FigmaVariable>,
        options: ImportOptions,
    ) -> Result<Self, InteropError> {
        if !options.roles {
            return Ok(Self { decided: None });
        }
        let floats: Vec<&FigmaVariable> = variables
            .values()
            .filter(|var| var.resolved_type == "FLOAT")
            .collect();
        let mut index_of: BTreeMap<&str, usize> = BTreeMap::new();
        for (index, (key, var)) in variables
            .iter()
            .filter(|(_, var)| var.resolved_type == "FLOAT")
            .enumerate()
        {
            index_of.insert(key, index);
            if !var.id.is_empty() {
                index_of.insert(&var.id, index);
            }
        }

        // Union the two ends of every alias, in every mode.
        let mut group: Vec<usize> = (0..floats.len()).collect();
        for (index, var) in floats.iter().enumerate() {
            for value in var.values_by_mode.values() {
                let target = value
                    .as_object()
                    .filter(|alias| {
                        alias.get("type").and_then(Value::as_str) == Some("VARIABLE_ALIAS")
                    })
                    .and_then(|alias| alias.get("id").and_then(Value::as_str))
                    .and_then(|id| index_of.get(id));
                if let Some(&target) = target {
                    let (a, b) = (group_of(&mut group, index), group_of(&mut group, target));
                    group[a.max(b)] = a.min(b);
                }
            }
        }

        let evidence: Vec<FloatEvidence> = floats
            .iter()
            .map(|var| FloatEvidence::of(var, options))
            .collect();
        let mut members: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for index in 0..floats.len() {
            members
                .entry(group_of(&mut group, index))
                .or_default()
                .push(index);
        }
        let mut decided = BTreeSet::new();
        for members in members.values() {
            let first =
                |wanted: FloatEvidence| members.iter().copied().find(|&m| evidence[m] == wanted);
            let length = match (
                first(FloatEvidence::ScopeLength),
                first(FloatEvidence::ScopeNumber),
            ) {
                (Some(length), Some(number)) => {
                    let scopes =
                        |var: &FigmaVariable| var.scopes.as_deref().unwrap_or_default().join(", ");
                    let (length, number) = (floats[length], floats[number]);
                    return Err(InteropError::InvalidFigma(format!(
                        "variables '{}' and '{}' are linked by an alias, which gives them one \
                         type, but '{}' is scoped as a length ({}) and '{}' as a plain number \
                         ({}); change the scopes of one of them, or import without --roles",
                        length.name,
                        number.name,
                        length.name,
                        scopes(length),
                        number.name,
                        scopes(number),
                    )));
                }
                (Some(_), None) => true,
                (None, Some(_)) => false,
                (None, None) => first(FloatEvidence::NameLength).is_some(),
            };
            if length {
                decided.extend(members.iter().map(|&m| std::ptr::from_ref(floats[m])));
            }
        }
        Ok(Self {
            decided: Some(decided),
        })
    }

    fn is_dimension(&self, var: &FigmaVariable) -> bool {
        match &self.decided {
            Some(decided) => decided.contains(&std::ptr::from_ref(var)),
            None => {
                var.has_scope(LENGTH_SCOPES)
                    || NameHint::new(&var.name, ImportOptions::default()).length()
            }
        }
    }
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

/// The scopes Figma accepts on a variable of each resolved type.
fn figma_scopes_of(resolved_type: &str) -> &'static [&'static str] {
    match resolved_type {
        "COLOR" => &[
            "ALL_SCOPES",
            "ALL_FILLS",
            "FRAME_FILL",
            "SHAPE_FILL",
            "TEXT_FILL",
            "STROKE_COLOR",
            "EFFECT_COLOR",
        ],
        "FLOAT" => &[
            "ALL_SCOPES",
            "TEXT_CONTENT",
            "CORNER_RADIUS",
            "WIDTH_HEIGHT",
            "GAP",
            "STROKE_FLOAT",
            "OPACITY",
            "EFFECT_FLOAT",
            "FONT_WEIGHT",
            "FONT_SIZE",
            "LINE_HEIGHT",
            "LETTER_SPACING",
            "PARAGRAPH_SPACING",
            "PARAGRAPH_INDENT",
        ],
        "STRING" => &[
            "ALL_SCOPES",
            "TEXT_CONTENT",
            "FONT_FAMILY",
            "FONT_STYLE",
            "FONT_VARIATIONS",
        ],
        _ => &[],
    }
}

/// Scopes for a variable with `roles = true`: the array imported for this very variable, as
/// it was (empty included), when every scope in it is valid for the variable's type;
/// otherwise the scopes the token's role stands for. An alias target's array is not the
/// alias's own, and an explicit `org.kento.role` on the token overrides its imported array.
fn figma_role_scopes(tok: &ResolvedToken, resolved_type: &str) -> Vec<String> {
    let valid = figma_scopes_of(resolved_type);
    let own = tok.role_source != kento_core::RoleSource::Explicit
        && !tok
            .inherited_extensions
            .contains(role::FIGMA_SCOPES_EXTENSION);
    let imported: Option<Vec<&str>> = tok
        .extensions
        .get(role::FIGMA_SCOPES_EXTENSION)
        .filter(|_| own)
        .and_then(Value::as_array)
        .and_then(|scopes| scopes.iter().map(Value::as_str).collect());
    if let Some(scopes) = imported
        && scopes.iter().all(|scope| valid.contains(scope))
    {
        return scopes.into_iter().map(ToOwned::to_owned).collect();
    }
    let scopes: &[&str] = match tok.role {
        TokenRole::Color => &["ALL_FILLS", "STROKE_COLOR"],
        TokenRole::Spacing => &["GAP"],
        TokenRole::Size | TokenRole::Breakpoint => &["WIDTH_HEIGHT"],
        TokenRole::Radius => &["CORNER_RADIUS"],
        TokenRole::BorderWidth => &["STROKE_FLOAT"],
        TokenRole::FontSize => &["FONT_SIZE"],
        TokenRole::LetterSpacing => &["LETTER_SPACING"],
        TokenRole::LineHeight => &["LINE_HEIGHT"],
        TokenRole::Blur => &["EFFECT_FLOAT"],
        TokenRole::Opacity | TokenRole::OpacityPercent => &["OPACITY"],
        TokenRole::FontWeight => &["FONT_WEIGHT"],
        TokenRole::FontFamily => &["FONT_FAMILY"],
        _ => &["ALL_SCOPES"],
    };
    scopes.iter().map(|scope| (*scope).to_owned()).collect()
}

/// Whether `roles = true` would change this token's exported scopes.
pub(crate) fn roles_change(tok: &ResolvedToken) -> bool {
    dtcg_to_figma_type(tok)
        .is_some_and(|(resolved_type, scopes)| figma_role_scopes(tok, resolved_type) != scopes)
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

/// [`export_tokens_studio`], checked like `kento export tokens-studio`: a tree the format
/// cannot represent (a token that is also a group, a token named like one of the format's own
/// fields, a set named `$themes` or `$metadata`) is an error instead of a lossy document.
///
/// `destination` only labels the diagnostics.
///
/// # Errors
/// The collisions among what the export would write.
pub fn export_tokens_studio_checked(
    graph: &TokenGraph,
    default_set: &str,
    sets: &BTreeMap<String, BTreeMap<TokenPath, ResolvedToken>>,
    preserve_references: bool,
    destination: &std::path::Path,
) -> Result<Value, crate::ledger::CollisionReport> {
    let options = TokensStudioOptions {
        preserve_references,
        ..TokensStudioOptions::default()
    };
    export_tokens_studio_checked_with(graph, default_set, sets, &options, destination)
}

/// [`export_tokens_studio_checked`] with [`TokensStudioOptions`].
///
/// # Errors
/// The collisions among what the export would write. With a [`RootKey`] that includes a
/// `$root` token beside a real token or group of that name.
pub fn export_tokens_studio_checked_with(
    graph: &TokenGraph,
    default_set: &str,
    sets: &BTreeMap<String, BTreeMap<TokenPath, ResolvedToken>>,
    options: &TokensStudioOptions<'_>,
    destination: &std::path::Path,
) -> Result<Value, crate::ledger::CollisionReport> {
    crate::ledger::checked_export("export", "tokens-studio", destination, || {
        export_tokens_studio_with(graph, default_set, sets, options)
    })
}

/// The child key that `$root` tokens are written at in a Tokens Studio document.
///
/// Tokens Studio reads an object with a `value` key as one token, so a token cannot also be
/// a group: `color.blue.$root` beside `color.blue.500` has nowhere to go. With a root key
/// every `$root` token is written as a child of its group instead (`color.blue.DEFAULT`),
/// and references to it name that key. That goes for a `$root` without siblings, too, which
/// is otherwise written at the group's own key (`color.blue`): one rule for all of them is
/// what lets [`import_tokens_studio_with`] turn each back into `$root` and nothing else.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RootKey(String);

impl RootKey {
    /// Checks `name` as a key for `$root` tokens.
    ///
    /// # Errors
    /// [`InteropError::InvalidRootKey`] for a name the format keeps for itself (`value`,
    /// `type`, `description`, anything starting with `$`), an empty one, or one that is not
    /// a single path segment (`.`, `{`, `}`).
    pub fn new(name: &str) -> Result<Self, InteropError> {
        let why = if name.is_empty() {
            "is empty"
        } else if matches!(name, "value" | "type" | "description") {
            "is a field of a Tokens Studio token object"
        } else if name.starts_with('$') {
            "starts with `$`, which Tokens Studio and DTCG keep for their own keys"
        } else if name.contains(['.', '{', '}']) {
            "is not a single path segment (it contains `.`, `{` or `}`)"
        } else if name.trim() != name {
            "has leading or trailing whitespace"
        } else {
            return Ok(Self(name.to_owned()));
        };
        Err(InteropError::InvalidRootKey(format!(
            "'{name}' {why}; choose a plain name such as `DEFAULT`"
        )))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Rewrites every reference in `value` to one of `roots` (the tokens at this key, by
    /// the dotted path they have in the document) to name the group's `$root` token:
    /// `{a.b.DEFAULT}` becomes `{a.b.$root}`. Only a whole `{...}` span that names such a
    /// token is a reference; any other text is left as it is.
    fn restore_references(&self, value: &mut Value, roots: &BTreeSet<String>) {
        match value {
            Value::String(text) => {
                if let Some(restored) = self.restore_text(text, roots) {
                    *text = restored;
                }
            }
            Value::Array(items) => items
                .iter_mut()
                .for_each(|item| self.restore_references(item, roots)),
            Value::Object(fields) => {
                if fields.len() == 1
                    && let Some(Value::String(pointer)) = fields.get_mut("$ref")
                    && let Some(restored) = self.restore_pointer(pointer, roots)
                {
                    *pointer = restored;
                }
                fields
                    .values_mut()
                    .for_each(|field| self.restore_references(field, roots));
            }
            _ => {}
        }
    }

    /// The same for a `$ref` pointer to a whole token or to its `$value`:
    /// `#/a/b/DEFAULT/$value` becomes `#/a/b/$root/$value`. A pointer to anything else, or
    /// into a value, is left as it is.
    fn restore_pointer(&self, pointer: &str, roots: &BTreeSet<String>) -> Option<String> {
        let raw_ptr = pointer.strip_prefix('#')?;
        if !kento_parser::is_valid_json_pointer(raw_ptr) {
            return None;
        }
        let path = raw_ptr.strip_prefix('/')?;
        let (token, tail) = match path.strip_suffix("/$value") {
            Some(token) => (token, "/$value"),
            None => (path, ""),
        };
        let (group, key) = match token.rsplit_once('/') {
            Some((group, key)) => (Some(group), key),
            None => (None, token),
        };
        let decoded_key = key.replace("~1", "/").replace("~0", "~");
        let dotted = kento_core::TokenPath::from_json_pointer(token).ok()?;
        (decoded_key == self.0 && roots.contains(dotted.as_str())).then(|| match group {
            Some(group) => format!("#/{group}/$root{tail}"),
            None => format!("#/$root{tail}"),
        })
    }

    fn restore_text(&self, text: &str, roots: &BTreeSet<String>) -> Option<String> {
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        let mut changed = false;
        while let Some(open) = rest.find('{') {
            let after = &rest[open + 1..];
            let Some(end) = after.find(['{', '}']) else {
                break;
            };
            if after[end..].starts_with('{') {
                // Not a span: look again from the inner brace.
                out.push_str(&rest[..=open + end]);
                rest = &after[end..];
                continue;
            }
            let inner = &after[..end];
            out.push_str(&rest[..=open]);
            if roots.contains(inner) {
                out.push_str(&inner[..inner.len() - self.0.len()]);
                out.push_str("$root");
                changed = true;
            } else {
                out.push_str(inner);
            }
            out.push('}');
            rest = &after[end + 1..];
        }
        out.push_str(rest);
        changed.then_some(out)
    }
}

/// How [`export_tokens_studio_with`] writes a document.
#[derive(Debug, Clone, Default)]
pub struct TokensStudioOptions<'a> {
    /// Write a token that is an alias in the source as a reference, where its target is in
    /// the same set.
    pub preserve_references: bool,
    /// Write `$root` tokens at this child key (see [`RootKey`]). Without one a `$root`
    /// token is written at its group's key, which fails the checked export when the group
    /// has other tokens.
    pub root_key: Option<RootKey>,
    /// The token graph of each set besides the default one, by set name: what says which
    /// of the set's tokens are references there. With `preserve_references`, a set whose
    /// graph is given inherits a reference it leaves unchanged, and writes a reference of
    /// its own where it points a token somewhere else (or the default set has a plain
    /// value). A set without a graph writes plain values, as every set did before.
    pub set_graphs: BTreeMap<String, &'a TokenGraph>,
    /// Where each set gets the tokens its own sources set, by set name, the default
    /// set's included: for a resolver project, a run's `context_origins` for the modifier
    /// the sets are the contexts of. A set listed here inherits from the default set only a
    /// token the two take from one declaration (neither sets it, or both name the same
    /// source entry for it), and writes everything else, including a value equal to the
    /// default set's: that value is the mode's own, and must not follow the default set
    /// when it changes. A set that is not listed leaves out any value equal to the default
    /// set's, as every set did before: nothing says which of them it set itself.
    pub set_origins: BTreeMap<String, &'a BTreeMap<TokenPath, String>>,
}

/// Exports a single- or multi-context DTCG 2025.10 token graph into Tokens Studio JSON
/// (`{ global: { ... }, <context>: { ... }, $themes: [...], $metadata: { tokenSetOrder: [...] } }`).
///
/// This returns the document as written, without checking it: inside a build the emission
/// ledger does that, and on its own nothing does. Call [`export_tokens_studio_checked`] (or
/// wrap any export in [`ledger::checked_export`](crate::ledger::checked_export)) to get the
/// check `kento export` runs; an unchecked document can have lost tokens.
#[must_use]
pub fn export_tokens_studio(
    graph: &TokenGraph,
    default_set: &str,
    sets: &BTreeMap<String, BTreeMap<TokenPath, ResolvedToken>>,
    preserve_references: bool,
) -> Value {
    let options = TokensStudioOptions {
        preserve_references,
        ..TokensStudioOptions::default()
    };
    export_tokens_studio_with(graph, default_set, sets, &options)
}

/// [`export_tokens_studio`] with [`TokensStudioOptions`]. Unchecked, like it.
#[must_use]
pub fn export_tokens_studio_with(
    graph: &TokenGraph,
    default_set: &str,
    sets: &BTreeMap<String, BTreeMap<TokenPath, ResolvedToken>>,
    options: &TokensStudioOptions<'_>,
) -> Value {
    let root_key = options.root_key.as_ref().map(RootKey::as_str);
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
    let base_values = base_tokens.map_or_default(|base| {
        let set = SetValues {
            options,
            graph: Some(graph),
            tokens: base,
        };
        set.all()
    });
    for set_name in &ordered_keys {
        let Some(tokens) = sets.get(set_name) else {
            continue;
        };
        let is_base = set_name == default_set;
        let mut set_obj = Map::new();

        let set = SetValues {
            options,
            graph: if is_base {
                Some(graph)
            } else {
                options.set_graphs.get(set_name).copied()
            },
            tokens,
        };
        for (path, tok) in tokens {
            let ts_val = set.value(path, tok);
            if !is_base
                && let Some(base) = base_tokens.and_then(|base| base.get(path))
                && let Some(base_value) = base_values.get(path)
                && set.inherits(
                    graph,
                    (set_name, default_set),
                    path,
                    (base, base_value),
                    (tok, &ts_val),
                )
            {
                continue;
            }

            let key = tokens_studio_key(path, root_key);
            reserve_root_key(set_name, path, &key, root_key);
            let entry = tokens_studio_entry(tok, ts_val);
            insert_tokens_studio_entry(&mut set_obj, set_name, path, &key, entry);
        }

        // A mode that inherits every token has no set of its own to write, and is still a
        // mode: its theme selects the default set alone, so it is there to choose after
        // import and resolves to what it resolves to here.
        let has_set = !set_obj.is_empty() || is_base;
        if has_set {
            reserve_set_key(set_name);
            root.insert(set_name.clone(), Value::Object(set_obj));
            set_order.push(Value::String(set_name.clone()));
        }
        themes.push(tokens_studio_theme(
            set_name,
            default_set,
            has_set && !is_base,
        ));
    }

    // Both names are Tokens Studio's own whether or not this document carries the list: a
    // set called `$themes` is never read back as a set.
    crate::ledger::reserve(|| {
        (
            document_keys(),
            "$themes".to_owned(),
            "the `$themes` list of the document",
        )
    });
    if ordered_keys.len() > 1 {
        root.insert("$themes".to_owned(), Value::Array(themes));
    }
    crate::ledger::reserve(|| {
        (
            document_keys(),
            "$metadata".to_owned(),
            "the generated `$metadata` object",
        )
    });
    root.insert(
        "$metadata".to_owned(),
        json!({ "tokenSetOrder": set_order }),
    );
    Value::Object(root)
}

/// Claims a set's name among the top-level keys of the document.
fn reserve_set_key(set_name: &String) {
    // A set is a key of the document, next to the generated `$themes` and `$metadata`.
    // Tokens Studio keeps every `$`-prefixed key for itself, so a set named like one
    // is not read back as a set.
    if set_name.starts_with('$') && set_name != "$themes" && set_name != "$metadata" {
        crate::ledger::reserve(|| {
            (
                document_keys(),
                set_name.clone(),
                "a `$`-prefixed key, which Tokens Studio reads as its own metadata and \
                 not as a token set",
            )
        });
    }
    crate::ledger::reserve_for(set_name, || {
        (document_keys(), set_name.clone(), "a token set")
    });
}

/// The top-level keys of an exported Tokens Studio document.
fn document_keys() -> crate::ledger::Scope {
    crate::ledger::Scope::file("Tokens Studio document keys")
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

/// The token objects of one exported set. In Tokens Studio an object is a token exactly when
/// it has a `value` key, and `type` and `description` are fields of the object they sit in.
/// So a token cannot also be a group, and no key on the way to a token may be one of those
/// three words: the format has no way to say either, and an importer would read one token
/// and lose the rest.
fn tokens_studio_set(set_name: &str) -> crate::ledger::Scope {
    crate::ledger::Scope::file(format!("Tokens Studio set '{set_name}'"))
        .rule(crate::ledger::NameRule::Nested)
        .reserved_keys(
            &["value", "type", "description"],
            "the token object's own fields: Tokens Studio reads an object with a `value` key \
             as one token, and `type` and `description` as that object's fields, so this token \
             (or its siblings) would be misread or lost on import",
        )
}

/// The dotted key a token is written at in a Tokens Studio set, which is also how a
/// reference names it: `a.$root` is the token at `a`, or at `a.<root key>` with one.
fn tokens_studio_key(path: &TokenPath, root_key: Option<&str>) -> String {
    let dot_path = path.as_str();
    match root_key {
        // A `$root` at the top of the document has no group whose key it could take, so
        // without a root key it keeps its own name.
        None => dot_path
            .strip_suffix(".$root")
            .unwrap_or(dot_path)
            .to_owned(),
        Some(key) => match dot_path.strip_suffix("$root") {
            Some(group) if group.is_empty() || group.ends_with('.') => format!("{group}{key}"),
            _ => dot_path.to_owned(),
        },
    }
}

/// A token as a set holds it: its written value, type and description.
fn tokens_studio_entry(tok: &ResolvedToken, value: Value) -> Value {
    let mut entry = Map::new();
    entry.insert("value".to_owned(), value);
    if let Some(ty) = tok.token_type {
        entry.insert(
            "type".to_owned(),
            Value::String(tokens_studio_type_name(ty).to_owned()),
        );
    }
    if let Some(desc) = &tok.description {
        entry.insert("description".to_owned(), Value::String(desc.clone()));
    }
    Value::Object(entry)
}

/// The theme of a mode: the default set, and over it the mode's own set where it has one.
fn tokens_studio_theme(set_name: &str, default_set: &str, own_set: bool) -> Value {
    let mut selected = Map::new();
    selected.insert(default_set.to_owned(), Value::String("enabled".to_owned()));
    if own_set {
        selected.insert(set_name.to_owned(), Value::String("enabled".to_owned()));
    }
    json!({
        "id": format!("kento-theme-{set_name}"),
        "name": set_name,
        "selectedTokenSets": Value::Object(selected),
    })
}

/// One set being written: its tokens, and the graph that says which of them are references.
struct SetValues<'a> {
    options: &'a TokensStudioOptions<'a>,
    /// This set's own graph: the default set's, or the one the caller gave for a mode.
    graph: Option<&'a TokenGraph>,
    tokens: &'a BTreeMap<TokenPath, ResolvedToken>,
}

impl<'a> SetValues<'a> {
    fn all(&self) -> BTreeMap<&'a TokenPath, Value> {
        self.tokens
            .iter()
            .map(|(path, tok)| (path, self.value(path, tok)))
            .collect()
    }

    /// Whether this set (a mode) leaves a token to the default set, given what each of the
    /// two would write for it.
    ///
    /// A mode inherits a token it takes from the declaration the default mode takes it
    /// from: one neither of them sets, or one both get from the same source entry. Where
    /// that declaration is written with references they are read against the mode's tokens
    /// and give the mode's value. Anything else is written, even when it comes to the
    /// same text as the default set's (two colors one hex step apart, a value restated, or
    /// the value a reference happens to give in the default set): it is the mode's, and
    /// must not follow the default set when that changes. The one exception is the same
    /// reference in both, which is the same either way.
    fn inherits(
        &self,
        default_graph: &TokenGraph,
        (set_name, default_set): (&str, &str),
        path: &TokenPath,
        (base, base_value): (&ResolvedToken, &Value),
        (tok, value): (&ResolvedToken, &Value),
    ) -> bool {
        if base_value != value
            || base.token_type != tok.token_type
            || base.description != tok.description
        {
            return false;
        }
        let Some(origins) = self.options.set_origins.get(set_name) else {
            // Nothing says what this mode's sources set: as before, it leaves out a value
            // equal to the default set's.
            return base.value == tok.value;
        };
        let by_default = self
            .options
            .set_origins
            .get(default_set)
            .and_then(|origins| origins.get(path));
        if origins.get(path) == by_default {
            return true;
        }
        matches!(
            (
                self.graph.and_then(|g| g.get(path)).map(|node| &node.value),
                default_graph.get(path).map(|node| &node.value),
            ),
            (Some(TokenValue::Alias(a)), Some(TokenValue::Alias(b))) if a == b
        )
    }

    /// What the set writes for a token: a reference, where references are kept and the
    /// token is one in this set; otherwise its value in Tokens Studio's form, with a
    /// reference in each field of a composite that is one. A reference names the key its
    /// target is written at (`a.$root` is the token at `a`, or at `a.<root key>`), and only
    /// a target this set holds: anything else would dangle on import.
    fn value(&self, path: &TokenPath, tok: &ResolvedToken) -> Value {
        let root_key = self.options.root_key.as_ref().map(RootKey::as_str);
        let reference = |target: &TokenPath| {
            self.tokens
                .contains_key(target)
                .then(|| format!("{{{}}}", tokens_studio_key(target, root_key)))
        };
        let field = |target: &str| reference(&TokenPath::parse(target).ok()?);
        let graph = self.graph.filter(|_| self.options.preserve_references);
        // The value at the end of a chain of references, however long: a chain that comes
        // back on itself has none (and does not resolve, so is not exported at all).
        let source_of = |target: &str| {
            let mut path = TokenPath::parse(target).ok()?;
            let mut seen = BTreeSet::new();
            loop {
                match &graph?.get(&path)?.value {
                    TokenValue::Raw(raw) => return Some(raw),
                    TokenValue::Alias(next) => {
                        if !seen.insert(path) {
                            return None;
                        }
                        path = next.clone();
                    }
                }
            }
        };
        let references = References {
            reference: &field,
            source_of: &source_of,
        };
        let node = graph.and_then(|graph| graph.get(path));
        match node.map(|node| &node.value) {
            Some(TokenValue::Alias(target)) => reference(target)
                .map_or_else(|| export_value(tok, None, &references), Value::String),
            Some(TokenValue::Raw(raw)) => export_value(tok, Some(raw), &references),
            None => export_value(tok, None, &references),
        }
    }
}

/// Import turns every token at the root key back into a `$root`, so a token that really has
/// that name would come back as another token: its key is kept for `$root` tokens. (Beside
/// a `$root` of its own group the two collide at one key, and that error names both.)
fn reserve_root_key(set_name: &str, path: &TokenPath, key: &str, root_key: Option<&str>) {
    if root_key.is_some() && path.as_str().rsplit('.').next() == root_key {
        crate::ledger::reserve(|| {
            (
                tokens_studio_set(set_name),
                key.to_owned(),
                "the root key: importing with it reads a token at this key as the `$root` \
                 token of its group, so this token would come back under another name \
                 (choose a root key that no token uses as its name)",
            )
        });
    }
}

/// Writes one token object at its group path (`a.$root` is the token at `a`).
///
/// The ledger gets the key the object is written at before the tree is touched. Its check is
/// over all tokens of the set, whatever order they arrive in: a token whose key another token
/// needs as a group (`a.$root` beside `a.child`), two tokens at one key, and a key that uses
/// one of the format's own field names are all reported, with both paths. What is written
/// here when that happens does not matter: the export fails.
fn insert_tokens_studio_entry(
    root: &mut Map<String, Value>,
    set_name: &str,
    path: &TokenPath,
    key: &str,
    value: Value,
) {
    let segments: Vec<&str> = key.split('.').collect();
    let Some((leaf, groups)) = segments.split_last().filter(|_| !key.is_empty()) else {
        return;
    };
    crate::ledger::record(path, || {
        crate::ledger::Emit::new(tokens_studio_set(set_name), key)
    });

    let mut cursor = root;
    for seg in groups {
        let Some(next) = cursor
            .entry((*seg).to_owned())
            .or_insert_with(|| Value::Object(Map::new()))
            .as_object_mut()
        else {
            return;
        };
        cursor = next;
    }
    // A group already here stays: replacing it would also drop its tokens from the output.
    if cursor.get(*leaf).is_some_and(Value::is_object) {
        return;
    }
    cursor.insert((*leaf).to_owned(), value);
}

/// The export options a `tokens-studio` target asks for.
pub(crate) fn tokens_studio_options(
    target: &kento_core::TargetConfig,
) -> Result<TokensStudioOptions<'static>, PluginError> {
    let root_key = target
        .root_key
        .as_deref()
        .map(RootKey::new)
        .transpose()
        .map_err(|err| PluginError::Generation {
            plugin: "tokens-studio".to_owned(),
            message: err.to_string(),
        })?;
    Ok(TokensStudioOptions {
        preserve_references: target.preserve_references,
        root_key,
        set_graphs: BTreeMap::new(),
        set_origins: BTreeMap::new(),
    })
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
        let options = tokens_studio_options(ctx.target)?;
        let payload = export_tokens_studio_with(ctx.graph, "global", &sets, &options);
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
