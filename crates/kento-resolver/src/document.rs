//! DTCG 2025.10 Resolver module (`.resolver.json`) loader and execution engine.

use crate::{ResolutionResult, resolve_graph};
use kento_core::{Diagnostic, DiagnosticCode, TokenGraph};
use kento_parser::{merge_token_documents, parse_value_into, resolve_json_pointer};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

/// Supported DTCG Resolver specification version.
pub const SUPPORTED_RESOLVER_VERSION: &str = "2025.10";

/// Parsed DTCG 2025.10 `.resolver.json` document.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolverDocument {
    pub version: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub sets: BTreeMap<String, ResolverSet>,
    #[serde(default)]
    pub modifiers: BTreeMap<String, ResolverModifier>,
    #[serde(default)]
    pub resolution_order: Vec<Value>,
}

/// A named set of token sources in a DTCG Resolver document.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolverSet {
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub sources: Vec<Value>,
}

/// A contextual modifier (e.g. `theme: light | dark`) in a DTCG Resolver document.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolverModifier {
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub contexts: BTreeMap<String, Vec<Value>>,
    #[serde(default)]
    pub default: Option<String>,
}

/// Output of executing a DTCG 2025.10 Resolver document for a set of modifier inputs.
#[derive(Debug, Default)]
pub struct ResolverRunOutput {
    pub loaded_files: usize,
    pub active_contexts: BTreeMap<String, String>,
    pub graph: TokenGraph,
    pub resolution: ResolutionResult,
    pub diagnostics: Vec<Diagnostic>,
}

impl ResolverDocument {
    /// Parses a `.resolver.json` string into a [`ResolverDocument`].
    pub fn parse_str(input: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(input)
    }

    /// Loads and parses a `.resolver.json` file from disk.
    pub fn load(path: &Path) -> Result<Self, String> {
        let raw = std::fs::read_to_string(path)
            .map_err(|e| format!("failed to read resolver '{}': {e}", path.display()))?;
        Self::parse_str(&raw)
            .map_err(|e| format!("failed to parse resolver '{}': {e}", path.display()))
    }

    /// Returns all modifiers referenced or declared inline in `resolutionOrder`, preserving order.
    #[must_use]
    pub fn modifiers_in_order(&self) -> Vec<(String, ResolverModifier)> {
        let mut out = Vec::new();
        for item in &self.resolution_order {
            let Some(obj) = item.as_object() else {
                continue;
            };
            if let Some(ref_str) = obj.get("$ref").and_then(Value::as_str)
                && let Some(mod_name) = ref_str.strip_prefix("#/modifiers/")
            {
                let decoded = decode_pointer_segment(mod_name);
                if let Some(modifier) = self.modifiers.get(&decoded) {
                    out.push((decoded, modifier.clone()));
                }
            } else if obj.get("type").and_then(Value::as_str) == Some("modifier")
                && let Some(name) = obj.get("name").and_then(Value::as_str)
                && let Ok(modifier) = serde_json::from_value::<ResolverModifier>(item.clone())
            {
                out.push((name.to_owned(), modifier));
            }
        }
        out
    }

    /// Returns all unique external file paths referenced by sets and modifiers in this resolver.
    #[must_use]
    pub fn referenced_files(&self, base_dir: &Path) -> Vec<PathBuf> {
        let mut seen = HashSet::new();
        let mut files = Vec::new();
        let mut collect = |sources: &[Value]| {
            for src in sources {
                if let Some(ref_str) = src.get("$ref").and_then(Value::as_str)
                    && !ref_str.starts_with('#')
                {
                    let file_part = ref_str.split_once('#').map_or(ref_str, |(f, _)| f);
                    let full = base_dir.join(file_part);
                    if seen.insert(full.clone()) {
                        files.push(full);
                    }
                }
            }
        };

        for set in self.sets.values() {
            collect(&set.sources);
        }
        for modifier in self.modifiers.values() {
            for sources in modifier.contexts.values() {
                collect(sources);
            }
        }
        for item in &self.resolution_order {
            if let Some(sources) = item.get("sources").and_then(Value::as_array) {
                collect(sources);
            }
            if let Some(contexts) = item.get("contexts").and_then(Value::as_object) {
                for ctx_val in contexts.values() {
                    if let Some(sources) = ctx_val.as_array() {
                        collect(sources);
                    }
                }
            }
        }
        files
    }
}

/// Executes a DTCG 2025.10 `.resolver.json` file against the requested modifier `inputs`
/// (e.g. `{"theme": "dark"}`), merging all active sets and modifiers in `resolutionOrder`,
/// expanding `$extends`, parsing into a [`TokenGraph`], and resolving/validating all tokens.
#[must_use]
pub fn resolve_document_file(
    resolver_path: &Path,
    inputs: &BTreeMap<String, String>,
    strict_types: bool,
) -> ResolverRunOutput {
    let mut out = ResolverRunOutput::default();

    let raw = match std::fs::read_to_string(resolver_path) {
        Ok(s) => s,
        Err(err) => {
            out.diagnostics.push(
                Diagnostic::error(
                    DiagnosticCode::InvalidResolver,
                    format!("failed to read resolver document: {err}"),
                )
                .with_source(resolver_path),
            );
            return out;
        }
    };

    let raw_json: Value = match serde_json::from_str(&raw) {
        Ok(v) => v,
        Err(err) => {
            out.diagnostics.push(
                Diagnostic::error(
                    DiagnosticCode::InvalidJson,
                    format!("invalid resolver JSON: {err}"),
                )
                .with_source(resolver_path),
            );
            return out;
        }
    };

    let doc: ResolverDocument = match serde_json::from_value(raw_json.clone()) {
        Ok(d) => d,
        Err(err) => {
            out.diagnostics.push(
                Diagnostic::error(
                    DiagnosticCode::InvalidResolver,
                    format!("invalid DTCG resolver schema: {err}"),
                )
                .with_source(resolver_path),
            );
            return out;
        }
    };

    let base_dir = resolver_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));

    execute_resolver(
        &doc,
        &raw_json,
        Some(resolver_path),
        base_dir,
        inputs,
        strict_types,
        &mut out,
    );

    out
}

/// Executes an in-memory DTCG 2025.10 resolver JSON string (resolving any relative `$ref`
/// file paths against `base_dir`).
#[must_use]
pub fn resolve_document_str(
    input: &str,
    base_dir: &Path,
    inputs: &BTreeMap<String, String>,
    strict_types: bool,
) -> ResolverRunOutput {
    let mut out = ResolverRunOutput::default();

    let raw_json: Value = match serde_json::from_str(input) {
        Ok(v) => v,
        Err(err) => {
            out.diagnostics.push(Diagnostic::error(
                DiagnosticCode::InvalidJson,
                format!("invalid resolver JSON: {err}"),
            ));
            return out;
        }
    };

    let doc: ResolverDocument = match serde_json::from_value(raw_json.clone()) {
        Ok(d) => d,
        Err(err) => {
            out.diagnostics.push(Diagnostic::error(
                DiagnosticCode::InvalidResolver,
                format!("invalid DTCG resolver schema: {err}"),
            ));
            return out;
        }
    };

    execute_resolver(
        &doc,
        &raw_json,
        None,
        base_dir,
        inputs,
        strict_types,
        &mut out,
    );
    out
}

fn execute_resolver(
    doc: &ResolverDocument,
    raw_json: &Value,
    resolver_path: Option<&Path>,
    base_dir: &Path,
    inputs: &BTreeMap<String, String>,
    strict_types: bool,
    out: &mut ResolverRunOutput,
) {
    if doc.version != SUPPORTED_RESOLVER_VERSION {
        let mut diag = Diagnostic::error(
            DiagnosticCode::UnsupportedResolverVersion,
            format!(
                "unsupported DTCG resolver version '{}'; expected '{SUPPORTED_RESOLVER_VERSION}'",
                doc.version
            ),
        );
        if let Some(p) = resolver_path {
            diag = diag.with_source(p);
        }
        out.diagnostics.push(diag);
        return;
    }

    let mut merged = Value::Object(Map::new());
    let mut known_modifiers = HashSet::new();

    for (idx, item) in doc.resolution_order.iter().enumerate() {
        let Some(obj) = item.as_object() else {
            push_resolver_err(
                out,
                DiagnosticCode::InvalidResolver,
                format!("resolutionOrder[{idx}] must be an object"),
                resolver_path,
            );
            continue;
        };

        if let Some(ref_str) = obj.get("$ref").and_then(Value::as_str) {
            resolve_order_ref(
                ref_str,
                doc,
                raw_json,
                resolver_path,
                base_dir,
                inputs,
                &mut known_modifiers,
                &mut merged,
                out,
            );
        } else {
            apply_inline_order_item(
                idx,
                item,
                obj,
                raw_json,
                resolver_path,
                base_dir,
                inputs,
                &mut known_modifiers,
                &mut merged,
                out,
            );
        }
    }

    // Warn/error if caller passed a modifier input that doesn't exist in resolutionOrder.
    for input_key in inputs.keys() {
        if !known_modifiers.contains(input_key) {
            push_resolver_err(
                out,
                DiagnosticCode::UnknownModifierContext,
                format!("unknown modifier '{input_key}' supplied in resolver inputs"),
                resolver_path,
            );
        }
    }

    // Parse merged DTCG token document (including `$extends` expansion) and resolve aliases.
    parse_value_into(
        &mut merged,
        resolver_path,
        &mut out.graph,
        &mut out.diagnostics,
    );
    out.resolution = resolve_graph(&out.graph, strict_types);
    out.diagnostics.extend(out.resolution.diagnostics.clone());
}

#[allow(clippy::too_many_arguments)]
fn apply_inline_order_item(
    idx: usize,
    item: &Value,
    obj: &Map<String, Value>,
    raw_json: &Value,
    resolver_path: Option<&Path>,
    base_dir: &Path,
    inputs: &BTreeMap<String, String>,
    known_modifiers: &mut HashSet<String>,
    merged: &mut Value,
    out: &mut ResolverRunOutput,
) {
    match obj.get("type").and_then(Value::as_str) {
        Some("set") => {
            let set_name = obj
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("<inline-set>");
            let sources = obj
                .get("sources")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            apply_sources(
                &sources,
                raw_json,
                resolver_path,
                base_dir,
                set_name,
                merged,
                out,
            );
        }
        Some("modifier") => {
            let Some(mod_name) = obj.get("name").and_then(Value::as_str) else {
                push_resolver_err(
                    out,
                    DiagnosticCode::InvalidResolver,
                    format!("inline modifier at resolutionOrder[{idx}] is missing 'name'"),
                    resolver_path,
                );
                return;
            };
            match serde_json::from_value::<ResolverModifier>(item.clone()) {
                Ok(modifier) => {
                    known_modifiers.insert(mod_name.to_owned());
                    apply_modifier(
                        mod_name,
                        &modifier,
                        raw_json,
                        resolver_path,
                        base_dir,
                        inputs,
                        merged,
                        out,
                    );
                }
                Err(err) => {
                    push_resolver_err(
                        out,
                        DiagnosticCode::InvalidResolver,
                        format!("invalid inline modifier '{mod_name}': {err}"),
                        resolver_path,
                    );
                }
            }
        }
        other => {
            push_resolver_err(
                out,
                DiagnosticCode::InvalidResolver,
                format!(
                    "resolutionOrder[{idx}] must have '$ref' or type 'set'|'modifier' (got {other:?})"
                ),
                resolver_path,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn resolve_order_ref(
    ref_str: &str,
    doc: &ResolverDocument,
    raw_json: &Value,
    resolver_path: Option<&Path>,
    base_dir: &Path,
    inputs: &BTreeMap<String, String>,
    known_modifiers: &mut HashSet<String>,
    merged: &mut Value,
    out: &mut ResolverRunOutput,
) {
    if let Some(set_name) = ref_str.strip_prefix("#/sets/") {
        let decoded = decode_pointer_segment(set_name);
        if let Some(set) = doc.sets.get(&decoded) {
            apply_sources(
                &set.sources,
                raw_json,
                resolver_path,
                base_dir,
                &decoded,
                merged,
                out,
            );
        } else {
            push_resolver_err(
                out,
                DiagnosticCode::UnresolvedRef,
                format!("resolver set reference '{ref_str}' not found"),
                resolver_path,
            );
        }
        return;
    }

    if let Some(mod_name) = ref_str.strip_prefix("#/modifiers/") {
        let decoded = decode_pointer_segment(mod_name);
        if let Some(modifier) = doc.modifiers.get(&decoded) {
            known_modifiers.insert(decoded.clone());
            apply_modifier(
                &decoded,
                modifier,
                raw_json,
                resolver_path,
                base_dir,
                inputs,
                merged,
                out,
            );
        } else {
            push_resolver_err(
                out,
                DiagnosticCode::UnresolvedRef,
                format!("resolver modifier reference '{ref_str}' not found"),
                resolver_path,
            );
        }
        return;
    }

    push_resolver_err(
        out,
        DiagnosticCode::UnresolvedRef,
        format!(
            "resolutionOrder $ref '{ref_str}' must target '#/sets/<name>' or '#/modifiers/<name>'"
        ),
        resolver_path,
    );
}

#[allow(clippy::too_many_arguments)]
fn apply_modifier(
    name: &str,
    modifier: &ResolverModifier,
    raw_json: &Value,
    resolver_path: Option<&Path>,
    base_dir: &Path,
    inputs: &BTreeMap<String, String>,
    merged: &mut Value,
    out: &mut ResolverRunOutput,
) {
    let selected = inputs.get(name).or(modifier.default.as_ref()).cloned();

    let Some(ctx_name) = selected else {
        push_resolver_err(
            out,
            DiagnosticCode::MissingModifierContext,
            format!("modifier '{name}' requires an input context (no 'default' specified)"),
            resolver_path,
        );
        return;
    };

    let Some(sources) = modifier.contexts.get(&ctx_name) else {
        let available: Vec<&str> = modifier.contexts.keys().map(String::as_str).collect();
        push_resolver_err(
            out,
            DiagnosticCode::UnknownModifierContext,
            format!(
                "unknown context '{ctx_name}' for modifier '{name}' (available: {})",
                available.join(", ")
            ),
            resolver_path,
        );
        return;
    };

    out.active_contexts.insert(name.to_owned(), ctx_name);
    apply_sources(
        sources,
        raw_json,
        resolver_path,
        base_dir,
        name,
        merged,
        out,
    );
}

fn apply_sources(
    sources: &[Value],
    raw_json: &Value,
    resolver_path: Option<&Path>,
    base_dir: &Path,
    owner_name: &str,
    merged: &mut Value,
    out: &mut ResolverRunOutput,
) {
    for src in sources {
        let mut ref_stack = HashSet::new();
        if let Some(doc_val) = load_source_value(
            src,
            raw_json,
            resolver_path,
            base_dir,
            owner_name,
            &mut ref_stack,
            out,
        ) {
            merge_token_documents(merged, &doc_val);
        }
    }
}

fn load_source_value(
    src: &Value,
    raw_json: &Value,
    resolver_path: Option<&Path>,
    base_dir: &Path,
    owner_name: &str,
    ref_stack: &mut HashSet<String>,
    out: &mut ResolverRunOutput,
) -> Option<Value> {
    let Some(obj) = src.as_object() else {
        push_resolver_err(
            out,
            DiagnosticCode::InvalidResolver,
            format!("source entry in '{owner_name}' must be an object or {{ \"$ref\": ... }}"),
            resolver_path,
        );
        return None;
    };

    let Some(ref_str) = obj.get("$ref").and_then(Value::as_str) else {
        // Inline token document object.
        return Some(src.clone());
    };

    if !ref_stack.insert(ref_str.to_owned()) {
        push_resolver_err(
            out,
            DiagnosticCode::CircularRef,
            format!("circular $ref detected: '{ref_str}'"),
            resolver_path,
        );
        return None;
    }

    // Internal reference inside the resolver document (`#/sets/...` or `#/...`).
    if let Some(set_name) = ref_str.strip_prefix("#/sets/") {
        let decoded = decode_pointer_segment(set_name);
        if let Some(target_sources) = raw_json
            .get("sets")
            .and_then(|s| s.get(&decoded))
            .and_then(|s| s.get("sources"))
            .and_then(Value::as_array)
        {
            let mut combined = Value::Object(Map::new());
            for nested in target_sources {
                if let Some(val) = load_source_value(
                    nested,
                    raw_json,
                    resolver_path,
                    base_dir,
                    &decoded,
                    ref_stack,
                    out,
                ) {
                    merge_token_documents(&mut combined, &val);
                }
            }
            ref_stack.remove(ref_str);
            return Some(combined);
        }
        push_resolver_err(
            out,
            DiagnosticCode::UnresolvedRef,
            format!("unresolved internal set $ref '{ref_str}'"),
            resolver_path,
        );
        ref_stack.remove(ref_str);
        return None;
    }

    if ref_str.starts_with("#/") {
        let target = resolve_json_pointer(raw_json, ref_str).cloned();
        ref_stack.remove(ref_str);
        if target.is_none() {
            push_resolver_err(
                out,
                DiagnosticCode::UnresolvedRef,
                format!("unresolved internal JSON Pointer '{ref_str}'"),
                resolver_path,
            );
        }
        return target;
    }

    // External file reference, optionally with a JSON Pointer fragment (`file.json#/sub/group`).
    let result = load_external_ref(ref_str, resolver_path, base_dir, out);
    ref_stack.remove(ref_str);
    result
}

fn load_external_ref(
    ref_str: &str,
    resolver_path: Option<&Path>,
    base_dir: &Path,
    out: &mut ResolverRunOutput,
) -> Option<Value> {
    let (file_part, fragment) = match ref_str.split_once('#') {
        Some((f, frag)) => (f, Some(format!("#{frag}"))),
        None => (ref_str, None),
    };

    let full_path: PathBuf = base_dir.join(file_part);
    let raw_file = match std::fs::read_to_string(&full_path) {
        Ok(content) => content,
        Err(err) => {
            push_resolver_err(
                out,
                DiagnosticCode::UnresolvedRef,
                format!(
                    "failed to read referenced source '{}': {err}",
                    full_path.display()
                ),
                resolver_path,
            );
            return None;
        }
    };

    let parsed: Value = match serde_json::from_str(&raw_file) {
        Ok(v) => v,
        Err(err) => {
            out.diagnostics.push(
                Diagnostic::error(
                    DiagnosticCode::InvalidJson,
                    format!("invalid JSON in referenced source: {err}"),
                )
                .with_source(&full_path),
            );
            return None;
        }
    };

    out.loaded_files += 1;

    if let Some(ptr) = fragment {
        let Some(sub) = resolve_json_pointer(&parsed, &ptr).cloned() else {
            out.diagnostics.push(
                Diagnostic::error(
                    DiagnosticCode::UnresolvedRef,
                    format!(
                        "JSON Pointer '{ptr}' not found in '{}'",
                        full_path.display()
                    ),
                )
                .with_source(&full_path),
            );
            return None;
        };
        Some(sub)
    } else {
        Some(parsed)
    }
}

fn decode_pointer_segment(raw: &str) -> String {
    raw.replace("~1", "/").replace("~0", "~")
}

fn push_resolver_err(
    out: &mut ResolverRunOutput,
    code: DiagnosticCode,
    message: String,
    source: Option<&Path>,
) {
    let mut diag = Diagnostic::error(code, message);
    if let Some(p) = source {
        diag = diag.with_source(p);
    }
    out.diagnostics.push(diag);
}
