//! DTCG 2025.10 deep-merge and `$extends` group inheritance expansion.

use kento_core::{Diagnostic, DiagnosticCode};
use serde_json::{Map, Value};
use std::collections::HashSet;
use std::path::Path;

/// Resolves an RFC 6901 JSON Pointer (`#/a/b` or `""`) within `doc`.
#[must_use]
pub fn resolve_json_pointer<'a>(doc: &'a Value, pointer: &str) -> Option<&'a Value> {
    if pointer.is_empty() || pointer == "#" {
        return Some(doc);
    }
    let path = pointer
        .strip_prefix("#/")
        .or_else(|| pointer.strip_prefix('/'))?;
    let mut current = doc;
    for raw_segment in path.split('/') {
        let segment = raw_segment.replace("~1", "/").replace("~0", "~");
        match current {
            Value::Object(map) => current = map.get(&segment)?,
            Value::Array(arr) => {
                let idx: usize = segment.parse().ok()?;
                current = arr.get(idx)?;
            }
            _ => return None,
        }
    }
    Some(current)
}

/// Deep-merges `overlay` into `base` following DTCG 2025.10 semantics:
/// - If either side is a token (an object containing `$value`), `overlay` replaces `base` atomically.
/// - Otherwise, group objects are merged recursively key-by-key, with `overlay` winning on conflicts.
pub fn merge_token_documents(base: &mut Value, overlay: &Value) {
    match (base, overlay) {
        (Value::Object(base_map), Value::Object(over_map))
            if !base_map.contains_key("$value") && !over_map.contains_key("$value") =>
        {
            for (k, v) in over_map {
                match base_map.get_mut(k) {
                    Some(existing) => merge_token_documents(existing, v),
                    None => {
                        base_map.insert(k.clone(), v.clone());
                    }
                }
            }
        }
        (slot, over) => {
            *slot = over.clone();
        }
    }
}

/// Expands all group-level `$extends` references in `root`, performing deep-merge inheritance
/// and emitting diagnostics for missing targets or circular `$extends` chains.
pub fn expand_extends(root: &mut Value, source: Option<&Path>, diagnostics: &mut Vec<Diagnostic>) {
    let snapshot = root.clone();
    if let Value::Object(map) = root {
        let keys: Vec<String> = map.keys().cloned().collect();
        for key in keys {
            if key.starts_with('$') {
                continue;
            }
            if let Some(child) = map.get_mut(&key) {
                let mut visiting = HashSet::new();
                expand_node(child, &key, &snapshot, source, &mut visiting, diagnostics);
            }
        }
    }
}

fn push_extends_err(
    diagnostics: &mut Vec<Diagnostic>,
    code: DiagnosticCode,
    message: impl Into<String>,
    current_path: &str,
    source: Option<&Path>,
) {
    let mut diag = Diagnostic::error(code, message).with_token_path(current_path);
    if let Some(src) = source {
        diag = diag.with_source(src);
    }
    diagnostics.push(diag);
}

fn expand_node(
    node: &mut Value,
    current_path: &str,
    root_snapshot: &Value,
    source: Option<&Path>,
    visiting: &mut HashSet<String>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let Some(obj) = node.as_object() else {
        return;
    };
    if obj.contains_key("$value") {
        return;
    }

    if let Some(extends_val) = obj.get("$extends").cloned() {
        let Some(extends_str) = extends_val.as_str() else {
            push_extends_err(
                diagnostics,
                DiagnosticCode::InvalidExtends,
                "$extends must be a group reference string (e.g. '{base.group}' or '#/base/group')",
                current_path,
                source,
            );
            return;
        };

        let Some(target_path) = parse_group_ref(extends_str) else {
            push_extends_err(
                diagnostics,
                DiagnosticCode::InvalidExtends,
                format!("invalid $extends reference '{extends_str}'"),
                current_path,
                source,
            );
            return;
        };

        visiting.insert(current_path.to_owned());

        if visiting.contains(&target_path) {
            push_extends_err(
                diagnostics,
                DiagnosticCode::CircularExtends,
                format!("circular $extends detected: '{current_path}' extends '{target_path}'"),
                current_path,
                source,
            );
            visiting.remove(current_path);
            return;
        }

        let Some(target_val) = lookup_group(root_snapshot, &target_path) else {
            push_extends_err(
                diagnostics,
                DiagnosticCode::InvalidExtends,
                format!("$extends target '{target_path}' does not exist"),
                current_path,
                source,
            );
            visiting.remove(current_path);
            return;
        };

        if !target_val.is_object()
            || target_val
                .as_object()
                .is_some_and(|m| m.contains_key("$value"))
        {
            push_extends_err(
                diagnostics,
                DiagnosticCode::InvalidExtends,
                format!("$extends target '{target_path}' must be a token group, not a token"),
                current_path,
                source,
            );
            visiting.remove(current_path);
            return;
        }

        let mut inherited = target_val.clone();
        expand_node(
            &mut inherited,
            &target_path,
            root_snapshot,
            source,
            visiting,
            diagnostics,
        );

        // Local properties override inherited properties; strip $extends from merged overlay.
        let mut local_without_extends: Map<String, Value> = obj.clone();
        local_without_extends.remove("$extends");
        merge_token_documents(&mut inherited, &Value::Object(local_without_extends));
        *node = inherited;

        visiting.remove(current_path);
    }

    // Recurse into child groups.
    if let Some(map) = node.as_object_mut() {
        let keys: Vec<String> = map.keys().cloned().collect();
        for key in keys {
            if key.starts_with('$') {
                continue;
            }
            if let Some(child) = map.get_mut(&key) {
                let child_path = format!("{current_path}.{key}");
                expand_node(
                    child,
                    &child_path,
                    root_snapshot,
                    source,
                    visiting,
                    diagnostics,
                );
            }
        }
    }
}

fn parse_group_ref(raw: &str) -> Option<String> {
    if raw.starts_with('{') && raw.ends_with('}') && raw.len() > 2 {
        return Some(raw[1..raw.len() - 1].to_owned());
    }
    if let Some(stripped) = raw.strip_prefix("#/") {
        if stripped.is_empty() {
            return None;
        }
        let path = stripped
            .split('/')
            .map(|seg| seg.replace("~1", "/").replace("~0", "~"))
            .collect::<Vec<_>>()
            .join(".");
        return Some(path);
    }
    None
}

fn lookup_group<'a>(root: &'a Value, dot_path: &str) -> Option<&'a Value> {
    let mut current = root;
    for seg in dot_path.split('.') {
        current = current.as_object()?.get(seg)?;
    }
    Some(current)
}
