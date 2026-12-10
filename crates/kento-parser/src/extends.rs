//! DTCG 2025.10 deep-merge and `$extends` group inheritance expansion.

use crate::is_valid_json_pointer;
use kento_core::{Diagnostic, DiagnosticCode, TokenPath};
use serde_json::Value;
use std::collections::HashSet;
use std::path::Path;

const MAX_JSON_DEPTH: usize = 128;
const MAX_EXTENDS_STEPS: usize = 128;
const MAX_INHERITED_VALUES: usize = 1_000_000;

/// Resolves an RFC 6901 JSON Pointer (`#/a/b` or `""`) within `doc`.
#[must_use]
pub fn resolve_json_pointer<'a>(doc: &'a Value, pointer: &str) -> Option<&'a Value> {
    let pointer = pointer.strip_prefix('#').unwrap_or(pointer);
    if is_valid_json_pointer(pointer) {
        doc.pointer(pointer)
    } else {
        None
    }
}

pub(crate) fn exceeds_json_depth(root: &Value) -> bool {
    let mut pending = vec![(root, 0)];
    while let Some((value, depth)) = pending.pop() {
        if depth > MAX_JSON_DEPTH {
            return true;
        }
        match value {
            Value::Object(map) => pending.extend(map.values().map(|value| (value, depth + 1))),
            Value::Array(array) => pending.extend(array.iter().map(|value| (value, depth + 1))),
            _ => {}
        }
    }
    false
}

/// Deep-merges bounded DTCG documents. Leaves `base` unchanged when either input
/// exceeds the nesting limit. Use [`merge_token_documents_checked`] for a diagnostic.
pub fn merge_token_documents(base: &mut Value, overlay: &Value) {
    let _ = merge_token_documents_checked(base, overlay);
}

/// Deep-merges DTCG documents, with later values winning and tokens replaced atomically.
/// Returns a diagnostic if either input exceeds the nesting limit.
pub fn merge_token_documents_checked(base: &mut Value, overlay: &Value) -> Result<(), Diagnostic> {
    if exceeds_json_depth(base) || exceeds_json_depth(overlay) {
        return Err(Diagnostic::error(
            DiagnosticCode::InvalidJson,
            "token document merge exceeds the maximum JSON nesting depth",
        ));
    }
    merge(base, overlay);
    Ok(())
}

fn merge(base: &mut Value, overlay: &Value) {
    match (base, overlay) {
        (Value::Object(base_map), Value::Object(over_map))
            if !base_map.contains_key("$value") && !over_map.contains_key("$value") =>
        {
            for (key, value) in over_map {
                match base_map.get_mut(key) {
                    Some(existing) => merge(existing, value),
                    None => {
                        base_map.insert(key.clone(), value.clone());
                    }
                }
            }
        }
        (slot, over) => {
            *slot = over.clone();
        }
    }
}

/// Expands group-level `$extends` references and reports invalid targets and cycles.
pub fn expand_extends(root: &mut Value, source: Option<&Path>, diagnostics: &mut Vec<Diagnostic>) {
    if exceeds_json_depth(root) {
        let mut diagnostic = Diagnostic::error(
            DiagnosticCode::InvalidJson,
            "token document exceeds the maximum JSON nesting depth",
        );
        if let Some(source) = source {
            diagnostic = diagnostic.with_source(source);
        }
        diagnostics.push(diagnostic);
        return;
    }

    let snapshot = root.clone();
    let mut expansion = GroupExpansion {
        snapshot: &snapshot,
        source,
        diagnostics,
        visiting: HashSet::new(),
        remaining: MAX_INHERITED_VALUES,
    };
    expansion.expand(root, "", "");
}

struct GroupExpansion<'a> {
    snapshot: &'a Value,
    source: Option<&'a Path>,
    diagnostics: &'a mut Vec<Diagnostic>,
    visiting: HashSet<String>,
    remaining: usize,
}

impl GroupExpansion<'_> {
    fn expand(&mut self, node: &mut Value, pointer: &str, path: &str) {
        let Some(group) = node
            .as_object_mut()
            .filter(|group| !group.contains_key("$value"))
        else {
            return;
        };
        if self.visiting.len() >= MAX_EXTENDS_STEPS {
            self.error(
                DiagnosticCode::InvalidExtends,
                "group expansion exceeds the maximum nesting depth",
                path,
            );
            return;
        }

        self.visiting.insert(pointer.to_owned());
        if let Some(mut inherited) = group
            .get("$extends")
            .and_then(|reference| self.inherit(reference, path))
        {
            group.remove("$extends");
            merge(&mut inherited, node);
            *node = inherited;
        }

        if let Some(group) = node.as_object_mut() {
            for (key, child) in group.iter_mut().filter(|(key, _)| !key.starts_with('$')) {
                let child_pointer =
                    format!("{pointer}/{}", key.replace('~', "~0").replace('/', "~1"));
                let child_path = if path.is_empty() {
                    key.clone()
                } else {
                    format!("{path}.{key}")
                };
                self.expand(child, &child_pointer, &child_path);
            }
        }
        self.visiting.remove(pointer);
    }

    fn inherit(&mut self, reference: &Value, path: &str) -> Option<Value> {
        let Some(pointer) = reference.as_str().and_then(group_pointer) else {
            self.error(
                DiagnosticCode::InvalidExtends,
                format!("invalid $extends group reference {reference}"),
                path,
            );
            return None;
        };
        if self.visiting.contains(&pointer) {
            self.error(
                DiagnosticCode::CircularExtends,
                format!("circular $extends detected through '#{pointer}'"),
                path,
            );
            return None;
        }

        let Some(target) = lookup_group_target(self.snapshot, &pointer) else {
            self.error(
                DiagnosticCode::InvalidExtends,
                format!("$extends target {reference} does not exist"),
                path,
            );
            return None;
        };
        if !target.is_object() || target.get("$value").is_some() {
            self.error(
                DiagnosticCode::InvalidExtends,
                format!("$extends target {reference} must be a token group"),
                path,
            );
            return None;
        }
        if !self.charge(target) {
            self.error(
                DiagnosticCode::InvalidExtends,
                "group inheritance exceeds the maximum number of inherited values",
                path,
            );
            return None;
        }
        let target_path = pointer
            .split('/')
            .skip(1)
            .map(|key| key.replace("~1", "/").replace("~0", "~"))
            .collect::<Vec<_>>()
            .join(".");
        let mut inherited = target.clone();
        let before = self.diagnostics.len();
        self.expand(&mut inherited, &pointer, &target_path);
        if self.diagnostics.len() == before {
            Some(inherited)
        } else {
            None
        }
    }

    fn charge(&mut self, value: &Value) -> bool {
        let mut pending = vec![value];
        while let Some(value) = pending.pop() {
            let Some(remaining) = self.remaining.checked_sub(1) else {
                return false;
            };
            self.remaining = remaining;
            match value {
                Value::Object(map) => pending.extend(map.values()),
                Value::Array(array) => pending.extend(array),
                _ => {}
            }
        }
        true
    }

    fn error(&mut self, code: DiagnosticCode, message: impl Into<String>, path: &str) {
        let mut diagnostic = Diagnostic::error(code, message);
        if !path.is_empty() {
            diagnostic = diagnostic.with_token_path(path);
        }
        if let Some(source) = self.source {
            diagnostic = diagnostic.with_source(source);
        }
        self.diagnostics.push(diagnostic);
    }
}

fn group_pointer(reference: &str) -> Option<String> {
    if let Some(path) = reference
        .strip_prefix('{')
        .and_then(|s| s.strip_suffix('}'))
    {
        let path = TokenPath::parse(path).ok()?;
        return (!path.is_root_token()).then(|| path.to_json_pointer()[1..].to_owned());
    }
    let pointer = reference.strip_prefix('#')?;
    if !is_valid_json_pointer(pointer)
        || pointer
            .split('/')
            .skip(1)
            .any(|segment| segment.is_empty() || segment.starts_with('$'))
    {
        return None;
    }
    Some(pointer.to_owned())
}

fn lookup_group_target<'a>(root: &'a Value, pointer: &str) -> Option<&'a Value> {
    let mut current = root;
    for segment in pointer.split('/').skip(1) {
        let group = current.as_object()?;
        if group.contains_key("$value") {
            return None;
        }
        current = group.get(&segment.replace("~1", "/").replace("~0", "~"))?;
    }
    Some(current)
}
