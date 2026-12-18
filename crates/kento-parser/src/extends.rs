//! DTCG 2025.10 deep-merge and `$extends` group inheritance expansion.

use crate::is_valid_json_pointer;
use kento_core::{Diagnostic, DiagnosticCode, TokenPath, TokenType};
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

/// A merge accumulator whose depth has already been checked. Merging at
/// matching keys cannot produce a path deeper than either input, so only
/// the incoming layer needs a scan, even for a long sequence of files.
#[derive(Clone)]
pub struct TokenDocument(Value);

impl Default for TokenDocument {
    fn default() -> Self {
        Self(Value::Object(serde_json::Map::new()))
    }
}

impl TokenDocument {
    pub fn merge(&mut self, layer: &Value) -> Result<(), Diagnostic> {
        if exceeds_json_depth(layer) {
            return Err(Diagnostic::error(
                DiagnosticCode::InvalidJson,
                "token document merge exceeds the maximum JSON nesting depth",
            ));
        }
        merge(&mut self.0, layer);
        Ok(())
    }

    /// Like `merge_token_documents`, ignoring over-depth inputs. Take
    /// ownership of the first file so single-source projects need no copy.
    pub fn merge_owned(&mut self, layer: Value) {
        if self.0.as_object().is_some_and(serde_json::Map::is_empty) {
            if !exceeds_json_depth(&layer) {
                self.0 = layer;
            }
        } else {
            let _ = self.merge(&layer);
        }
    }

    #[must_use]
    pub fn has_group_extends(&self) -> bool {
        has_group_extends(&self.0)
    }

    #[must_use]
    pub fn value(&self) -> &Value {
        &self.0
    }

    #[must_use]
    pub fn into_value(self) -> Value {
        self.0
    }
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

/// A token that a group has because of its `$extends`, as [`expand_extends_traced`] reports
/// it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InheritedToken {
    /// The token's path in the expanded document, keys joined with `.`.
    pub path: String,
    /// JSON Pointer (without the `#`) of the group in the document whose `$extends` put the
    /// token there.
    pub group: String,
}

/// Expands group-level `$extends` references and reports invalid targets and cycles.
pub fn expand_extends(root: &mut Value, source: Option<&Path>, diagnostics: &mut Vec<Diagnostic>) {
    expand(root, source, diagnostics, None);
}

/// [`expand_extends`], also returning every token of the expanded document that is there
/// through an `$extends`, with the group that declares it.
///
/// A token belongs to the directive that actually places it: a group's own declarations win
/// over what it inherits, and what an outer group inherits wins over what a group nested in
/// it inherits through an `$extends` of its own. A token is reported for the group it ends up
/// in, not for the groups an inherited subtree was itself built from. The trace is collected
/// during the one expansion pass.
pub fn expand_extends_traced(
    root: &mut Value,
    source: Option<&Path>,
    diagnostics: &mut Vec<Diagnostic>,
) -> Vec<InheritedToken> {
    let mut inherited = Vec::new();
    expand(root, source, diagnostics, Some(&mut inherited));
    inherited
}

thread_local! {
    static EXPANSIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many documents this thread has expanded, with either function. Expanding is the
/// costly part of reading a document, so a test can pin how often a caller does it.
#[doc(hidden)]
#[must_use]
pub fn expansion_count() -> usize {
    EXPANSIONS.with(std::cell::Cell::get)
}

/// Whether expansion could visit a group with an inheritance directive.
#[must_use]
fn has_group_extends(value: &Value) -> bool {
    value.as_object().is_some_and(|group| {
        !group.contains_key("$value")
            && (group.contains_key("$extends")
                || group
                    .iter()
                    .any(|(key, child)| !key.starts_with('$') && has_group_extends(child)))
    })
}

fn expand(
    root: &mut Value,
    source: Option<&Path>,
    diagnostics: &mut Vec<Diagnostic>,
    trace: Option<&mut Vec<InheritedToken>>,
) {
    if exceeds_json_depth(root) {
        EXPANSIONS.with(|count| count.set(count.get() + 1));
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

    expand_bounded(root, source, diagnostics, trace);
}

/// The parser has checked the input depth already. Only expansion can
/// increase it, so report whether the caller needs to check again.
pub(crate) fn expand_bounded(
    root: &mut Value,
    source: Option<&Path>,
    diagnostics: &mut Vec<Diagnostic>,
    trace: Option<&mut Vec<InheritedToken>>,
) -> bool {
    EXPANSIONS.with(|count| count.set(count.get() + 1));
    if !has_group_extends(root) {
        return false;
    }

    let snapshot = root.clone();
    let mut expansion = GroupExpansion {
        snapshot: &snapshot,
        source,
        diagnostics,
        visiting: HashSet::new(),
        remaining: MAX_INHERITED_VALUES,
        trace,
        inheriting: 0,
    };
    expansion.expand(root, "", "");
    true
}

struct GroupExpansion<'a> {
    snapshot: &'a Value,
    source: Option<&'a Path>,
    diagnostics: &'a mut Vec<Diagnostic>,
    visiting: HashSet<String>,
    remaining: usize,
    trace: Option<&'a mut Vec<InheritedToken>>,
    /// How many targets are being expanded for a group that extends them. What is inherited
    /// in there is traced once, for the group of the document it ends up in.
    inheriting: usize,
}

/// Records the tokens of `inherited` that survive a merge of `local` over it.
fn trace_inherited(
    inherited: &Value,
    local: Option<&Value>,
    path: &str,
    group: &str,
    into: &mut Vec<InheritedToken>,
) {
    let Some(object) = inherited.as_object() else {
        return;
    };
    if object.contains_key("$value") {
        if local.is_none() {
            into.push(InheritedToken {
                path: path.to_owned(),
                group: group.to_owned(),
            });
        }
        return;
    }
    let local = match local {
        None => None,
        Some(Value::Object(local)) if !local.contains_key("$value") => Some(local),
        // Anything else replaces the inherited group whole.
        Some(_) => return,
    };
    for (key, child) in object {
        if key.starts_with('$') && key != "$root" {
            continue;
        }
        let child_path = if path.is_empty() {
            key.clone()
        } else {
            format!("{path}.{key}")
        };
        let local = local.and_then(|local| local.get(key));
        trace_inherited(child, local, &child_path, group, into);
    }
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
            if self.inheriting == 0
                && let Some(trace) = self.trace.as_deref_mut()
            {
                trace_inherited(&inherited, Some(node), path, pointer, trace);
            }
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
        self.inheriting += 1;
        self.expand(&mut inherited, &pointer, &target_path);
        self.inheriting -= 1;
        if self.diagnostics.len() == before {
            if let Some(map) = inherited.as_object_mut()
                && !map.get("$type").is_some_and(is_standard_type)
                && let Some(ancestor_type) = effective_ancestor_type(self.snapshot, &pointer)
                && (!map.contains_key("$type") || is_standard_type(&ancestor_type))
            {
                map.insert("$type".to_owned(), ancestor_type);
            }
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

fn is_standard_type(value: &Value) -> bool {
    value.as_str().and_then(TokenType::from_dtcg_str).is_some()
}

/// The `$type` a group at `pointer` inherits from its proper ancestors in `snapshot`
/// (including through an ancestor's own `$extends`), with a standard DTCG type taking
/// precedence over a custom one, matching [`crate::parse_value_into`].
fn effective_ancestor_type(snapshot: &Value, pointer: &str) -> Option<Value> {
    effective_ancestor_type_inner(snapshot, pointer, &mut HashSet::new())
}

fn effective_ancestor_type_inner(
    snapshot: &Value,
    pointer: &str,
    visiting: &mut HashSet<String>,
) -> Option<Value> {
    let segments: Vec<&str> = pointer.split('/').skip(1).collect();
    if segments.is_empty() {
        return None;
    }
    let mut current = snapshot;
    let mut current_ptr = String::new();
    let mut std_type: Option<Value> = None;
    let mut any_type: Option<Value> = None;
    for (idx, segment) in segments.iter().enumerate() {
        if let Some(found) = group_effective_type(snapshot, current, &current_ptr, visiting) {
            if is_standard_type(&found) {
                std_type = Some(found.clone());
            }
            any_type = Some(found);
        }
        if idx + 1 == segments.len() {
            break;
        }
        let group = current.as_object()?;
        if group.contains_key("$value") {
            return None;
        }
        current_ptr.push('/');
        current_ptr.push_str(segment);
        current = group.get(&segment.replace("~1", "/").replace("~0", "~"))?;
    }
    std_type.or(any_type)
}

fn group_effective_type(
    snapshot: &Value,
    node: &Value,
    pointer: &str,
    visiting: &mut HashSet<String>,
) -> Option<Value> {
    let obj = node.as_object()?;
    if obj.contains_key("$value") {
        return None;
    }
    let own = obj.get("$type").cloned();
    if own.as_ref().is_some_and(is_standard_type)
        || visiting.len() >= MAX_EXTENDS_STEPS
        || !visiting.insert(pointer.to_owned())
    {
        return own;
    }
    let inherited = obj
        .get("$extends")
        .and_then(Value::as_str)
        .and_then(group_pointer)
        .and_then(|target_ptr| {
            let target = lookup_group_target(snapshot, &target_ptr)?;
            let target_own = group_effective_type(snapshot, target, &target_ptr, visiting);
            if target_own.as_ref().is_some_and(is_standard_type) {
                return target_own;
            }
            effective_ancestor_type_inner(snapshot, &target_ptr, visiting).or(target_own)
        });
    visiting.remove(pointer);
    if inherited.as_ref().is_some_and(is_standard_type) {
        inherited
    } else {
        own.or(inherited)
    }
}
