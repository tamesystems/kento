//! DTCG 2025.10 Resolver module and recursive token alias/type resolution.

pub mod document;

pub use document::{
    PreparedResolver, ResolverDocument, ResolverModifier, ResolverRunOutput, ResolverSet,
    SUPPORTED_RESOLVER_VERSION, resolve_document_file, resolve_document_in_memory,
    resolve_document_str,
};

use kento_core::role::{self, RoleFacts};
use kento_core::token::{TokenPathError, parse_inline_ref};
use kento_core::{
    Diagnostic, DiagnosticCode, RoleSource, TokenDeprecation, TokenGraph, TokenNode, TokenPath,
    TokenRole, TokenType, TokenValue, TypedValue,
};
use kento_parser::{is_valid_json_pointer, validate_typed_value, validate_typed_value_lenient};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::PathBuf;

/// A fully resolved token with its concrete JSON value, validated [`TypedValue`],
/// effective `$type`, alias provenance chain, and metadata.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolvedToken {
    pub path: TokenPath,
    pub token_type: Option<TokenType>,
    pub value: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub typed: Option<TypedValue>,
    /// Ordered list of alias paths traversed for top-level or nested sub-property aliases.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub alias_chain: Vec<TokenPath>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deprecated: Option<TokenDeprecation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extensions: BTreeMap<String, Value>,
    /// What the token is for (see [`kento_core::role`]). Set by the resolver and not part of
    /// the serialized form: a deserialized token is [`TokenRole::Unknown`].
    #[serde(skip)]
    pub role: TokenRole,
    /// Which precedence step produced [`Self::role`].
    #[serde(skip)]
    pub role_source: RoleSource,
    /// Keys of [`Self::extensions`] that came from an alias target, not from the token itself.
    #[serde(skip)]
    pub inherited_extensions: BTreeSet<String>,
}

/// Result of resolving an entire [`TokenGraph`].
#[derive(Debug, Default)]
pub struct ResolutionResult {
    pub tokens: BTreeMap<TokenPath, ResolvedToken>,
    pub diagnostics: Vec<Diagnostic>,
}

/// Resolves all tokens in `graph` (including nested composite sub-property aliases),
/// detects unresolved references and cycles, and validates every resolved value against
/// its DTCG 2025.10 `$type`.
#[must_use]
pub fn resolve_graph(graph: &TokenGraph, strict_types: bool) -> ResolutionResult {
    let mut result = ResolutionResult::default();

    for (path, node) in graph.iter() {
        let mut resolver = ValueResolver {
            graph,
            root: node,
            visiting: HashSet::new(),
            alias_chain: Vec::new(),
            diagnostics: &mut result.diagnostics,
            remaining_values: MAX_RESOLVED_VALUES,
        };
        let Some((resolved_val, effective_type)) = resolver.resolve_target(path, "", 0) else {
            continue;
        };
        let alias_chain = resolver.alias_chain;

        let has_custom_type = node.custom_type.is_some()
            || alias_chain
                .iter()
                .any(|p| graph.get(p).is_some_and(|n| n.custom_type.is_some()));

        if strict_types && effective_type.is_none() && !has_custom_type {
            let mut diag = Diagnostic::error(
                DiagnosticCode::MissingType,
                format!("token '{path}' has no resolved $type"),
            )
            .with_token_path(path.as_str());
            if let Some(src) = &node.source {
                diag = diag.with_source(src);
            }
            if let Some(span) = node.span {
                diag = diag.with_span(span);
            }
            result.diagnostics.push(diag);
        }

        let typed = if let Some(ty) = effective_type {
            match validate_typed_value(ty, &resolved_val) {
                Ok(tv) => Some(tv),
                Err(err_msg) => {
                    let code = if ty == TokenType::Color {
                        DiagnosticCode::InvalidColor
                    } else {
                        DiagnosticCode::InvalidValue
                    };
                    let mut diag = if strict_types {
                        Diagnostic::error(code, err_msg)
                    } else {
                        Diagnostic::warning(code, err_msg)
                    }
                    .with_token_path(path.as_str());
                    if let Some(src) = &node.source {
                        diag = diag.with_source(src);
                    }
                    if let Some(span) = node.span {
                        diag = diag.with_span(span);
                    }
                    result.diagnostics.push(diag);
                    if strict_types {
                        None
                    } else {
                        validate_typed_value_lenient(ty, &resolved_val)
                    }
                }
            }
        } else {
            None
        };

        // From each token's own metadata, before alias targets' extensions are merged in.
        let (role, role_source) = token_role(graph, node, effective_type, &resolved_val);
        result
            .diagnostics
            .extend(explicit_role_diagnostic(node, effective_type, strict_types));

        let mut extensions = node.extensions.clone();
        let mut inherited_extensions = BTreeSet::new();
        for alias_target in &alias_chain {
            if let Some(target_node) = graph.get(alias_target) {
                for (k, v) in &target_node.extensions {
                    if !extensions.contains_key(k) {
                        extensions.insert(k.clone(), v.clone());
                        inherited_extensions.insert(k.clone());
                    }
                }
            }
        }

        result.tokens.insert(
            path.clone(),
            ResolvedToken {
                path: path.clone(),
                token_type: effective_type,
                value: resolved_val,
                typed,
                alias_chain,
                description: node.description.clone(),
                deprecated: node.deprecated.clone(),
                source: node.source.clone(),
                extensions,
                role,
                role_source,
                inherited_extensions,
            },
        );
    }

    result
}

/// The diagnostic for an `$extensions["org.kento.role"]` that is not a role, or not one a
/// token of this type can have.
fn explicit_role_diagnostic(
    node: &TokenNode,
    token_type: Option<TokenType>,
    strict_types: bool,
) -> Option<Diagnostic> {
    let message = role::explicit_role(&node.extensions, token_type)?.err()?;
    let message = format!("token '{}': {message}", node.path);
    let mut diag = if strict_types {
        Diagnostic::error(DiagnosticCode::InvalidValue, message)
    } else {
        Diagnostic::warning(DiagnosticCode::InvalidValue, message)
    }
    .with_token_path(node.path.as_str());
    if let Some(src) = &node.source {
        diag = diag.with_source(src);
    }
    if let Some(span) = node.span {
        diag = diag.with_span(span);
    }
    Some(diag)
}

/// Classifies `node` (see [`kento_core::role::classify`]). A whole-token alias that names no
/// role itself takes the role of the token it points at, classified the same way.
fn token_role(
    graph: &TokenGraph,
    node: &TokenNode,
    token_type: Option<TokenType>,
    value: &Value,
) -> (TokenRole, RoleSource) {
    let number = matches!(token_type, Some(TokenType::Number) | None)
        .then(|| value.as_f64())
        .flatten();
    // Inheritance is the last precedence step. The first local decision
    // (including an explicit unknown) terminates the whole-token alias walk.
    let mut link = node;
    for depth in 0..=MAX_RESOLUTION_DEPTH {
        let facts = RoleFacts {
            path: link.path.as_str(),
            token_type,
            extensions: &link.extensions,
            number,
        };
        let found = role::classify(&facts, None);
        if found.1 != RoleSource::Fallback {
            return if depth == 0 {
                found
            } else {
                role::classify(
                    &RoleFacts {
                        path: node.path.as_str(),
                        extensions: &node.extensions,
                        ..facts
                    },
                    Some(found.0),
                )
            };
        }
        let TokenValue::Alias(target) = &link.value else {
            break;
        };
        let Some(next) = graph.get(target) else { break };
        link = next;
    }
    (TokenRole::Unknown, RoleSource::Fallback)
}

const MAX_RESOLUTION_DEPTH: usize = 256;
const MAX_RESOLVED_VALUES: usize = 1_000_000;

struct ValueResolver<'a> {
    graph: &'a TokenGraph,
    root: &'a TokenNode,
    visiting: HashSet<(TokenPath, String)>,
    alias_chain: Vec<TokenPath>,
    diagnostics: &'a mut Vec<Diagnostic>,
    remaining_values: usize,
}

impl ValueResolver<'_> {
    fn error(&mut self, code: DiagnosticCode, message: impl Into<String>) {
        let mut diagnostic =
            Diagnostic::error(code, message).with_token_path(self.root.path.as_str());
        if let Some(source) = &self.root.source {
            diagnostic = diagnostic.with_source(source);
        }
        if let Some(span) = self.root.span {
            diagnostic = diagnostic.with_span(span);
        }
        self.diagnostics.push(diagnostic);
    }

    fn resolve_target(
        &mut self,
        path: &TokenPath,
        pointer: &str,
        depth: usize,
    ) -> Option<(Value, Option<TokenType>)> {
        if depth > MAX_RESOLUTION_DEPTH {
            self.error(
                DiagnosticCode::InvalidValue,
                "token resolution exceeds the maximum nesting depth",
            );
            return None;
        }

        // The root is already known. Compare recursive visits against it
        // directly, keeping the set allocation lazy for literal tokens.
        if depth == 0 {
            return self.resolve_target_value(path, pointer, depth);
        }
        let location = (path.clone(), pointer.to_owned());
        if (path == &self.root.path && pointer.is_empty())
            || !self.visiting.insert(location.clone())
        {
            self.error(
                DiagnosticCode::CircularAlias,
                format!(
                    "circular alias detected in '{}' through '{path}/$value{pointer}'",
                    self.root.path
                ),
            );
            return None;
        }

        let resolved = self.resolve_target_value(path, pointer, depth);
        self.visiting.remove(&location);
        resolved
    }

    fn resolve_target_value(
        &mut self,
        path: &TokenPath,
        pointer: &str,
        depth: usize,
    ) -> Option<(Value, Option<TokenType>)> {
        if let Some(node) = self.graph.get(path) {
            if pointer.is_empty() {
                return match &node.value {
                    TokenValue::Alias(target) => {
                        self.alias_chain.push(target.clone());
                        let (val, target_type) = self.resolve_target(target, "", depth + 1)?;
                        Some((val, node.token_type.or(target_type)))
                    }
                    TokenValue::Raw(raw) => {
                        let (val, target_type) = self.resolve_value_refs(raw, depth + 1)?;
                        Some((val, node.token_type.or(target_type)))
                    }
                };
            }
            if let TokenValue::Raw(raw) = &node.value
                && let Some(property) = raw.pointer(pointer)
            {
                return self
                    .resolve_value_refs(property, depth + 1)
                    .map(|(val, _)| (val, None));
            }
        }

        self.error(
            DiagnosticCode::UnresolvedAlias,
            format!(
                "unresolved alias '{}{suffix}' referenced by '{}'",
                path.to_json_pointer(),
                self.root.path,
                suffix = if pointer.is_empty() {
                    String::new()
                } else {
                    format!("/$value{pointer}")
                }
            ),
        );
        None
    }

    fn resolve_value_refs(
        &mut self,
        val: &Value,
        depth: usize,
    ) -> Option<(Value, Option<TokenType>)> {
        if depth > MAX_RESOLUTION_DEPTH || self.remaining_values == 0 {
            self.error(
                DiagnosticCode::InvalidValue,
                "token resolution exceeds the maximum nesting depth or value count",
            );
            return None;
        }
        self.remaining_values -= 1;

        if let Some(obj) = val.as_object()
            && obj.len() == 1
            && let Some(reference) = obj.get("$ref")
        {
            let Some(pointer) = reference.as_str().filter(|reference| {
                reference.strip_prefix('#').is_some_and(|pointer| {
                    pointer.starts_with('/') && is_valid_json_pointer(pointer)
                })
            }) else {
                self.error(
                    DiagnosticCode::InvalidPath,
                    match reference.as_str() {
                        Some(reference) => {
                            format!("invalid token JSON Pointer reference '{reference}'")
                        }
                        None => "token $ref must be a JSON Pointer string".to_owned(),
                    },
                );
                return None;
            };
            if let Some(parsed) = kento_parser::parse_property_pointer(pointer) {
                return match parsed {
                    Ok((target, property)) => self.follow_reference(Ok(target), &property, depth),
                    Err(err) => self.follow_reference(Err(err), "", depth),
                };
            }
        }

        if let Some(reference) = parse_inline_ref(val) {
            return self.follow_reference(
                reference.map(|reference| reference.target().clone()),
                "",
                depth,
            );
        }

        let resolved = match val {
            Value::Array(items) => Value::Array(
                items
                    .iter()
                    .map(|item| self.resolve_value_refs(item, depth + 1).map(|(val, _)| val))
                    .collect::<Option<_>>()?,
            ),
            Value::Object(map) => Value::Object(
                map.iter()
                    .map(|(key, item)| {
                        self.resolve_value_refs(item, depth + 1)
                            .map(|(val, _)| (key.clone(), val))
                    })
                    .collect::<Option<_>>()?,
            ),
            _ => val.clone(),
        };
        Some((resolved, None))
    }

    fn follow_reference(
        &mut self,
        target: Result<TokenPath, TokenPathError>,
        pointer: &str,
        depth: usize,
    ) -> Option<(Value, Option<TokenType>)> {
        match target {
            Ok(target) => {
                self.alias_chain.push(target.clone());
                self.resolve_target(&target, pointer, depth + 1)
            }
            Err(err) => {
                self.error(
                    DiagnosticCode::InvalidPath,
                    format!("invalid token reference: {err}"),
                );
                None
            }
        }
    }
}
