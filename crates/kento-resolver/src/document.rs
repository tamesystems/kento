//! DTCG 2025.10 Resolver module (`.resolver.json`) loader and execution engine.

use crate::{ResolutionResult, resolve_graph};
use kento_core::{Diagnostic, DiagnosticCode, TokenGraph, TokenPath};
use kento_parser::{
    is_valid_json_pointer, merge_token_documents_checked, parse_value_into, parse_value_into_traced,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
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
    /// For each modifier, the tokens that the sources of its active context supply
    /// themselves, in one of two ways:
    ///
    /// - The sources declare the token directly. It is listed whatever its value, including
    ///   one equal to the value it already had, and even when a later layer overrides it.
    /// - The sources declare a group's `$extends`, that directive is the one in force once
    ///   every layer is merged, and it is what places the token in the group. Inheritance is
    ///   followed after expansion: a token the group keeps from any layer's own declaration
    ///   is not listed on this account. Where a nested group has an `$extends` of its own,
    ///   independent of the outer one, a token only the nested directive brings is the
    ///   nested directive's, since it would still be there with the outer directive removed;
    ///   a token both would bring is the outer directive's, whose value is the one kept.
    ///
    /// Nothing else is listed. In particular a token that only depends on what the context
    /// declares is not: an alias to a token the context sets, or a group that extends, by a
    /// directive declared in another layer, a group the context changes.
    pub context_tokens: BTreeMap<String, BTreeSet<TokenPath>>,
    /// For each modifier, where its active context gets each of the tokens listed in
    /// `context_tokens`: the entry of the context's sources that declares the token (the
    /// last one that does, which is the one in force among them), as that entry is written
    /// named by its `$ref` where it is only a reference, and by its modifier, context and
    /// place in the list where it is written inline. Two contexts of a modifier that name
    /// the same `$ref` for a token take it from one declaration; a context that lists a
    /// token of its own, inline or in a file the other does not name, has another. A token
    /// an `$extends` brings is given an entry that names the context, which no other
    /// context shares.
    pub context_origins: BTreeMap<String, BTreeMap<TokenPath, String>>,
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
            if let Some(decoded) = obj
                .get("$ref")
                .and_then(Value::as_str)
                .and_then(|reference| named_reference(reference, "#/modifiers/"))
            {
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

    let ctx = ResolverCtx {
        raw_json: &raw_json,
        resolver_path: Some(resolver_path),
        base_dir,
        virtual_files: None,
        inputs,
    };
    execute_resolver(&doc, &ctx, strict_types, &mut out);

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
    resolve_document_with_vfs(input, base_dir, None, inputs, strict_types)
}

/// Executes an in-memory DTCG 2025.10 resolver JSON string against a virtual file map
/// (`relative_path -> file_contents`), performing zero filesystem I/O.
#[must_use]
pub fn resolve_document_in_memory(
    input: &str,
    virtual_files: &BTreeMap<String, String>,
    inputs: &BTreeMap<String, String>,
    strict_types: bool,
) -> ResolverRunOutput {
    resolve_document_with_vfs(
        input,
        Path::new("."),
        Some(virtual_files),
        inputs,
        strict_types,
    )
}

struct ResolverCtx<'a> {
    raw_json: &'a Value,
    resolver_path: Option<&'a Path>,
    base_dir: &'a Path,
    virtual_files: Option<&'a BTreeMap<String, String>>,
    inputs: &'a BTreeMap<String, String>,
}

fn resolve_document_with_vfs(
    input: &str,
    base_dir: &Path,
    virtual_files: Option<&BTreeMap<String, String>>,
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

    let ctx = ResolverCtx {
        raw_json: &raw_json,
        resolver_path: None,
        base_dir,
        virtual_files,
        inputs,
    };
    execute_resolver(&doc, &ctx, strict_types, &mut out);
    out
}

fn execute_resolver(
    doc: &ResolverDocument,
    ctx: &ResolverCtx<'_>,
    strict_types: bool,
    out: &mut ResolverRunOutput,
) {
    if doc.version != SUPPORTED_RESOLVER_VERSION {
        push_resolver_err(
            out,
            DiagnosticCode::UnsupportedResolverVersion,
            format!(
                "unsupported DTCG resolver version '{}'; expected '{SUPPORTED_RESOLVER_VERSION}'",
                doc.version
            ),
            ctx.resolver_path,
        );
        return;
    }

    let mut merged = Value::Object(Map::new());
    let mut seen = Seen::default();

    for (idx, item) in doc.resolution_order.iter().enumerate() {
        let Some(obj) = item.as_object() else {
            push_resolver_err(
                out,
                DiagnosticCode::InvalidResolver,
                format!("resolutionOrder[{idx}] must be an object"),
                ctx.resolver_path,
            );
            continue;
        };

        match obj.get("$ref") {
            Some(Value::String(reference)) => {
                resolve_order_ref(reference, doc, ctx, &mut seen, &mut merged, out);
            }
            Some(_) => push_resolver_err(
                out,
                DiagnosticCode::InvalidResolver,
                format!("resolutionOrder[{idx}].$ref must be a string"),
                ctx.resolver_path,
            ),
            None => {
                apply_inline_order_item(idx, item, obj, ctx, &mut seen, &mut merged, out);
            }
        }
    }

    for input_key in ctx.inputs.keys() {
        if !seen.modifiers.contains(input_key) {
            push_resolver_err(
                out,
                DiagnosticCode::UnknownModifierContext,
                format!("unknown modifier '{input_key}' supplied in resolver inputs"),
                ctx.resolver_path,
            );
        }
    }

    let directives = directives_in_force(&seen.extending, &merged);
    if directives.is_empty() {
        parse_value_into(
            &mut merged,
            ctx.resolver_path,
            &mut out.graph,
            &mut out.diagnostics,
        );
    } else {
        // One expansion, which says for each inherited token which group's `$extends` put
        // it there.
        let inherited = parse_value_into_traced(
            &mut merged,
            ctx.resolver_path,
            &mut out.graph,
            &mut out.diagnostics,
        );
        for token in inherited {
            let Some(modifiers) = directives.get(&token.group) else {
                continue;
            };
            let Ok(path) = TokenPath::parse(&token.path) else {
                continue;
            };
            for modifier in modifiers {
                if let Some(tokens) = out.context_tokens.get_mut(*modifier) {
                    tokens.insert(path.clone());
                }
                let context = out.active_contexts.get(*modifier).cloned();
                if let Some(origins) = out.context_origins.get_mut(*modifier) {
                    origins.insert(
                        path.clone(),
                        format!("$extends in context '{}'", context.unwrap_or_default()),
                    );
                }
            }
        }
    }
    if !strict_types {
        for diag in &mut out.diagnostics {
            if diag.code == DiagnosticCode::UnknownType {
                diag.severity = kento_core::Severity::Warning;
            }
        }
    }
    out.resolution = resolve_graph(&out.graph, strict_types);
    out.diagnostics.extend(out.resolution.diagnostics.clone());
}

fn apply_inline_order_item(
    idx: usize,
    item: &Value,
    obj: &Map<String, Value>,
    ctx: &ResolverCtx<'_>,
    seen: &mut Seen,
    merged: &mut Value,
    out: &mut ResolverRunOutput,
) {
    match obj.get("type").and_then(Value::as_str) {
        Some("set") => {
            let set_name = obj
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("<inline-set>");
            let Some(sources) = obj.get("sources").and_then(Value::as_array) else {
                push_resolver_err(
                    out,
                    DiagnosticCode::InvalidResolver,
                    format!(
                        "inline set '{set_name}' at resolutionOrder[{idx}] requires a sources array"
                    ),
                    ctx.resolver_path,
                );
                return;
            };
            apply_sources(sources, ctx, set_name, merged, out, None);
        }
        Some("modifier") => {
            let Some(mod_name) = obj.get("name").and_then(Value::as_str) else {
                push_resolver_err(
                    out,
                    DiagnosticCode::InvalidResolver,
                    format!("inline modifier at resolutionOrder[{idx}] is missing 'name'"),
                    ctx.resolver_path,
                );
                return;
            };
            match serde_json::from_value::<ResolverModifier>(item.clone()) {
                Ok(modifier) => {
                    seen.modifiers.insert(mod_name.to_owned());
                    apply_modifier(mod_name, &modifier, ctx, seen, merged, out);
                }
                Err(err) => {
                    push_resolver_err(
                        out,
                        DiagnosticCode::InvalidResolver,
                        format!("invalid inline modifier '{mod_name}': {err}"),
                        ctx.resolver_path,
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
                ctx.resolver_path,
            );
        }
    }
}

fn resolve_order_ref(
    ref_str: &str,
    doc: &ResolverDocument,
    ctx: &ResolverCtx<'_>,
    seen: &mut Seen,
    merged: &mut Value,
    out: &mut ResolverRunOutput,
) {
    if let Some(decoded) = named_reference(ref_str, "#/sets/") {
        if let Some(set) = doc.sets.get(&decoded) {
            apply_sources(&set.sources, ctx, &decoded, merged, out, None);
        } else {
            push_resolver_err(
                out,
                DiagnosticCode::UnresolvedRef,
                format!("resolver set reference '{ref_str}' not found"),
                ctx.resolver_path,
            );
        }
        return;
    }

    if let Some(decoded) = named_reference(ref_str, "#/modifiers/") {
        if let Some(modifier) = doc.modifiers.get(&decoded) {
            seen.modifiers.insert(decoded.clone());
            apply_modifier(&decoded, modifier, ctx, seen, merged, out);
        } else {
            push_resolver_err(
                out,
                DiagnosticCode::UnresolvedRef,
                format!("resolver modifier reference '{ref_str}' not found"),
                ctx.resolver_path,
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
        ctx.resolver_path,
    );
}

fn apply_modifier(
    name: &str,
    modifier: &ResolverModifier,
    ctx: &ResolverCtx<'_>,
    seen: &mut Seen,
    merged: &mut Value,
    out: &mut ResolverRunOutput,
) {
    let selected = ctx.inputs.get(name).or(modifier.default.as_ref()).cloned();

    let Some(ctx_name) = selected else {
        push_resolver_err(
            out,
            DiagnosticCode::MissingModifierContext,
            format!("modifier '{name}' requires an input context (no 'default' specified)"),
            ctx.resolver_path,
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
            ctx.resolver_path,
        );
        return;
    };

    let mut declared = Declared {
        context: ctx_name.clone(),
        ..Declared::default()
    };
    out.active_contexts.insert(name.to_owned(), ctx_name);
    apply_sources(sources, ctx, name, merged, out, Some(&mut declared));
    out.context_tokens.insert(name.to_owned(), declared.tokens);
    out.context_origins
        .insert(name.to_owned(), declared.origins);
    seen.extending.extend(
        declared
            .extends
            .into_iter()
            .map(|(group, target)| (name.to_owned(), group, target)),
    );
}

/// What the resolution order has gone through so far.
#[derive(Default)]
struct Seen {
    modifiers: HashSet<String>,
    /// Every `$extends` an active context's sources declare: modifier, group keys, target.
    extending: Vec<(String, Vec<String>, Value)>,
}

/// What the sources of one context declare themselves.
#[derive(Default)]
struct Declared {
    tokens: BTreeSet<TokenPath>,
    /// For each of `tokens`, the source entry that declares it (the last one that does).
    origins: BTreeMap<TokenPath, String>,
    /// The context these are the sources of.
    context: String,
    extends: Vec<(Vec<String>, Value)>,
}

/// Adds every group of a source document that declares `$extends`, with the target it names.
fn collect_extends(value: &Value, keys: &mut Vec<String>, into: &mut Vec<(Vec<String>, Value)>) {
    let Some(object) = value.as_object() else {
        return;
    };
    if object.contains_key("$value") {
        return;
    }
    if let Some(target) = object.get("$extends") {
        into.push((keys.clone(), target.clone()));
    }
    for (key, child) in object {
        if !key.starts_with('$') {
            keys.push(key.clone());
            collect_extends(child, keys, into);
            keys.pop();
        }
    }
}

fn group_at<'a>(root: &'a Value, keys: &[String]) -> Option<&'a Value> {
    keys.iter()
        .try_fold(root, |node, key| node.as_object()?.get(key))
}

/// Calls `visit` with the path and the object of every token below `value`.
fn each_token<'a>(value: &'a Value, prefix: &str, visit: &mut impl FnMut(&str, &'a Value)) {
    let Some(object) = value.as_object() else {
        return;
    };
    if object.contains_key("$value") {
        visit(prefix, value);
        return;
    }
    for (key, child) in object {
        if key.starts_with('$') && key != "$root" {
            continue;
        }
        let path = if prefix.is_empty() {
            key.clone()
        } else {
            format!("{prefix}.{key}")
        };
        each_token(child, &path, visit);
    }
}

/// The `$extends` directives of active contexts that are still their group's once every
/// layer is merged: the group's JSON Pointer, with the modifiers that declare it. A directive
/// that a later layer replaced supplies nothing.
fn directives_in_force<'a>(
    extending: &'a [(String, Vec<String>, Value)],
    merged: &Value,
) -> HashMap<String, Vec<&'a str>> {
    let mut directives: HashMap<String, Vec<&'a str>> = HashMap::new();
    for (modifier, keys, target) in extending {
        let in_force = group_at(merged, keys)
            .and_then(Value::as_object)
            .is_some_and(|group| {
                !group.contains_key("$value") && group.get("$extends") == Some(target)
            });
        if in_force {
            let mut pointer = String::new();
            for key in keys {
                pointer.push('/');
                pointer.push_str(&key.replace('~', "~0").replace('/', "~1"));
            }
            let modifiers = directives.entry(pointer).or_default();
            if !modifiers.contains(&modifier.as_str()) {
                modifiers.push(modifier);
            }
        }
    }
    directives
}

/// Adds the path of every token object (`{ "$value": ... }`) in a source document.
fn collect_token_paths(value: &Value, prefix: &str, into: &mut BTreeSet<TokenPath>) {
    each_token(value, prefix, &mut |path, _| {
        if let Ok(path) = TokenPath::parse(path) {
            into.insert(path);
        }
    });
}

fn apply_sources(
    sources: &[Value],
    ctx: &ResolverCtx<'_>,
    owner_name: &str,
    merged: &mut Value,
    out: &mut ResolverRunOutput,
    mut declared: Option<&mut Declared>,
) {
    let mut refs = SourceRefs {
        active: HashSet::new(),
        remaining: MAX_SOURCE_EXPANSIONS,
    };
    for (index, src) in sources.iter().enumerate() {
        if let Some(doc_val) = load_source_value(src, ctx, owner_name, &mut refs, out) {
            if let Some(declared) = declared.as_deref_mut() {
                let mut tokens = BTreeSet::new();
                collect_token_paths(&doc_val, "", &mut tokens);
                let entry = source_identity(src, owner_name, &declared.context, index);
                for path in &tokens {
                    declared.origins.insert(path.clone(), entry.clone());
                }
                declared.tokens.append(&mut tokens);
                collect_extends(&doc_val, &mut Vec::new(), &mut declared.extends);
            }
            merge_source(merged, &doc_val, ctx, out);
        }
        if refs.remaining == 0 {
            break;
        }
    }
}

/// What tells one source entry of a context from another, for
/// [`ResolverRunOutput::context_origins`]. An entry that is only a `$ref` is the thing it
/// names, which another context may name too: the two then share one declaration. Anything
/// else is written in this context's own list, and is that context's alone, whatever it
/// says: two contexts that each spell out the same tokens have two declarations, edited
/// apart.
fn source_identity(src: &Value, modifier: &str, context: &str, index: usize) -> String {
    match src.as_object() {
        Some(object) if object.len() == 1 => match object.get("$ref").and_then(Value::as_str) {
            Some(reference) => format!("$ref {reference}"),
            None => format!("{modifier}/{context}#{index}"),
        },
        _ => format!("{modifier}/{context}#{index}"),
    }
}

const MAX_SOURCE_REF_DEPTH: usize = 128;
const MAX_SOURCE_EXPANSIONS: usize = 16_384;

struct SourceRefs<'a> {
    active: HashSet<&'a str>,
    remaining: usize,
}

fn load_source_value<'a>(
    src: &'a Value,
    ctx: &ResolverCtx<'a>,
    owner_name: &str,
    refs: &mut SourceRefs<'a>,
    out: &mut ResolverRunOutput,
) -> Option<Value> {
    if refs.active.len() == MAX_SOURCE_REF_DEPTH || refs.remaining <= 1 {
        refs.remaining = refs.remaining.saturating_sub(1);
        push_resolver_err(
            out,
            DiagnosticCode::InvalidResolver,
            format!(
                "source expansion in '{owner_name}' exceeds the maximum reference depth or source count"
            ),
            ctx.resolver_path,
        );
        return None;
    }
    refs.remaining -= 1;

    let Some(obj) = src.as_object() else {
        push_resolver_err(
            out,
            DiagnosticCode::InvalidResolver,
            format!("source entry in '{owner_name}' must be an object or {{ \"$ref\": ... }}"),
            ctx.resolver_path,
        );
        return None;
    };

    let Some(reference) = obj.get("$ref") else {
        return Some(src.clone());
    };
    let Some(ref_str) = reference.as_str().filter(|reference| !reference.is_empty()) else {
        push_resolver_err(
            out,
            DiagnosticCode::InvalidResolver,
            format!("source $ref in '{owner_name}' must be a nonempty string"),
            ctx.resolver_path,
        );
        return None;
    };

    if !refs.active.insert(ref_str) {
        report_circular_ref(ref_str, ctx, out);
        return None;
    }

    let value = if let Some(pointer) = ref_str.strip_prefix('#') {
        load_internal_ref(src, pointer, ctx, owner_name, refs, out)
    } else {
        load_external_ref(ref_str, ctx, out)
    };
    refs.active.remove(ref_str);
    value
}

fn load_internal_ref<'a>(
    src: &Value,
    pointer: &str,
    ctx: &ResolverCtx<'a>,
    owner_name: &str,
    refs: &mut SourceRefs<'a>,
    out: &mut ResolverRunOutput,
) -> Option<Value> {
    if matches!(
        pointer.split('/').nth(1),
        Some("modifiers" | "resolutionOrder")
    ) {
        push_resolver_err(
            out,
            DiagnosticCode::UnresolvedRef,
            format!("source JSON Pointer '#{pointer}' targets a modifier or resolutionOrder"),
            ctx.resolver_path,
        );
        return None;
    }
    if let Some(target) = ctx
        .raw_json
        .pointer(pointer)
        .filter(|_| is_valid_json_pointer(pointer))
    {
        if let Some(name) = named_reference(pointer, "/sets/")
            && let Some(sources) = target.get("sources").and_then(Value::as_array)
        {
            let mut combined = Value::Object(Map::new());
            for nested in sources {
                if let Some(val) = load_source_value(nested, ctx, &name, refs, out) {
                    merge_source(&mut combined, &val, ctx, out);
                }
                if refs.remaining == 0 {
                    break;
                }
            }
            return Some(combined);
        }

        // A source reference cannot select an enclosing node that contains itself.
        if pointer.is_empty() || contains_referrer(target, src) {
            report_circular_ref(&format!("#{pointer}"), ctx, out);
            return None;
        }

        return load_source_value(target, ctx, owner_name, refs, out);
    }

    push_resolver_err(
        out,
        DiagnosticCode::UnresolvedRef,
        format!("invalid or unresolved internal JSON Pointer '#{pointer}'"),
        ctx.resolver_path,
    );
    None
}

fn contains_referrer(root: &Value, source: &Value) -> bool {
    let mut pending = vec![root];
    while let Some(value) = pending.pop() {
        if value.get("$ref").is_some() && value == source {
            return true;
        }
        match value {
            Value::Object(map) => pending.extend(map.values()),
            Value::Array(array) => pending.extend(array),
            _ => {}
        }
    }
    false
}

fn merge_source(
    base: &mut Value,
    source: &Value,
    ctx: &ResolverCtx<'_>,
    out: &mut ResolverRunOutput,
) {
    if let Err(mut diagnostic) = merge_token_documents_checked(base, source) {
        if let Some(path) = ctx.resolver_path {
            diagnostic = diagnostic.with_source(path);
        }
        out.diagnostics.push(diagnostic);
    }
}

fn report_circular_ref(reference: &str, ctx: &ResolverCtx<'_>, out: &mut ResolverRunOutput) {
    push_resolver_err(
        out,
        DiagnosticCode::CircularRef,
        format!("circular $ref detected: '{reference}'"),
        ctx.resolver_path,
    );
}

fn load_external_ref(
    ref_str: &str,
    ctx: &ResolverCtx<'_>,
    out: &mut ResolverRunOutput,
) -> Option<Value> {
    let (file_part, fragment) = match ref_str.split_once('#') {
        Some((f, frag)) => (f, Some(frag)),
        None => (ref_str, None),
    };

    let full_path: PathBuf = ctx.base_dir.join(file_part);
    let raw_file = if let Some(vfs) = ctx.virtual_files {
        let normalized = file_part.trim_start_matches("./").replace('\\', "/");
        if let Some(content) = vfs.get(&normalized).or_else(|| vfs.get(file_part)).cloned() {
            content
        } else {
            push_resolver_err(
                out,
                DiagnosticCode::UnresolvedRef,
                format!("referenced source '{normalized}' not found in virtual files"),
                ctx.resolver_path,
            );
            return None;
        }
    } else {
        match std::fs::read_to_string(&full_path) {
            Ok(content) => content,
            Err(err) => {
                push_resolver_err(
                    out,
                    DiagnosticCode::UnresolvedRef,
                    format!(
                        "failed to read referenced source '{}': {err}",
                        full_path.display()
                    ),
                    ctx.resolver_path,
                );
                return None;
            }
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
        let Some(sub) = parsed.pointer(ptr).filter(|_| is_valid_json_pointer(ptr)) else {
            out.diagnostics.push(
                Diagnostic::error(
                    DiagnosticCode::UnresolvedRef,
                    format!(
                        "JSON Pointer '#{ptr}' not found in '{}'",
                        full_path.display()
                    ),
                )
                .with_source(&full_path),
            );
            return None;
        };
        if sub.is_object() {
            return Some(sub.clone());
        }
    } else if parsed.is_object() {
        return Some(parsed);
    }

    push_resolver_err(
        out,
        DiagnosticCode::InvalidResolver,
        format!("source reference '{ref_str}' must point to a JSON object"),
        Some(&full_path),
    );
    None
}

fn named_reference(reference: &str, prefix: &str) -> Option<String> {
    let name = reference.strip_prefix(prefix)?;
    if name.contains('/') || !is_valid_json_pointer(reference.trim_start_matches('#')) {
        return None;
    }
    Some(name.replace("~1", "/").replace("~0", "~"))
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
