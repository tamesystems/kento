//! DTCG 2025.10 Resolver module and recursive token alias/type resolution.

pub mod document;

pub use document::{
    ResolverDocument, ResolverModifier, ResolverRunOutput, ResolverSet, SUPPORTED_RESOLVER_VERSION,
    resolve_document_file, resolve_document_in_memory, resolve_document_str,
};

use kento_core::token::parse_inline_ref;
use kento_core::{
    Diagnostic, DiagnosticCode, TokenDeprecation, TokenGraph, TokenPath, TokenType, TokenValue,
    TypedValue,
};
use kento_parser::validate_typed_value;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};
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
        let mut visiting = HashSet::new();
        visiting.insert(path.clone());

        let mut alias_chain = Vec::new();
        let Some((resolved_val, effective_type)) = resolve_token_value(
            graph,
            path,
            node.source.as_ref(),
            path,
            &mut visiting,
            &mut alias_chain,
            &mut result.diagnostics,
        ) else {
            continue;
        };

        if strict_types && effective_type.is_none() {
            let mut diag = Diagnostic::error(
                DiagnosticCode::MissingType,
                format!("token '{path}' has no resolved $type"),
            )
            .with_token_path(path.as_str());
            if let Some(src) = &node.source {
                diag = diag.with_source(src);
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
                    let mut diag = Diagnostic::error(code, err_msg).with_token_path(path.as_str());
                    if let Some(src) = &node.source {
                        diag = diag.with_source(src);
                    }
                    result.diagnostics.push(diag);
                    None
                }
            }
        } else {
            None
        };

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
            },
        );
    }

    result
}

fn resolve_token_value(
    graph: &TokenGraph,
    root_path: &TokenPath,
    root_source: Option<&PathBuf>,
    path: &TokenPath,
    visiting: &mut HashSet<TokenPath>,
    alias_chain: &mut Vec<TokenPath>,
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<(Value, Option<TokenType>)> {
    let node = graph.get(path)?;

    match &node.value {
        TokenValue::Alias(target) => {
            if !visiting.insert(target.clone()) {
                let via = if path == root_path {
                    String::new()
                } else {
                    format!(" (via '{path}')")
                };
                let mut diag = Diagnostic::error(
                    DiagnosticCode::CircularAlias,
                    format!(
                        "circular alias detected: '{root_path}' cycles back through '{target}'{via}"
                    ),
                )
                .with_token_path(root_path.as_str());
                if let Some(src) = root_source {
                    diag = diag.with_source(src);
                }
                diagnostics.push(diag);
                return None;
            }

            if graph.get(target).is_none() {
                let via = if path == root_path {
                    String::new()
                } else {
                    format!(" (via '{path}')")
                };
                let mut diag = Diagnostic::error(
                    DiagnosticCode::UnresolvedAlias,
                    format!("unresolved alias '{{{target}}}' referenced by '{root_path}'{via}"),
                )
                .with_token_path(root_path.as_str());
                if let Some(src) = root_source {
                    diag = diag.with_source(src);
                }
                diagnostics.push(diag);
                visiting.remove(target);
                return None;
            }

            alias_chain.push(target.clone());
            let resolved = resolve_token_value(
                graph,
                root_path,
                root_source,
                target,
                visiting,
                alias_chain,
                diagnostics,
            );
            visiting.remove(target);

            let (val, target_type) = resolved?;
            let effective_type = node.token_type.or(target_type);
            Some((val, effective_type))
        }
        TokenValue::Raw(raw) => {
            let resolved_val = resolve_nested_value(
                graph,
                root_path,
                root_source,
                raw,
                visiting,
                alias_chain,
                diagnostics,
            )?;
            Some((resolved_val, node.token_type))
        }
    }
}

fn resolve_nested_value(
    graph: &TokenGraph,
    root_path: &TokenPath,
    root_source: Option<&PathBuf>,
    val: &Value,
    visiting: &mut HashSet<TokenPath>,
    alias_chain: &mut Vec<TokenPath>,
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<Value> {
    if let Some(ref_res) = parse_inline_ref(val) {
        match ref_res {
            Ok(token_ref) => {
                let target = token_ref.target();
                if !visiting.insert(target.clone()) {
                    let mut diag = Diagnostic::error(
                        DiagnosticCode::CircularAlias,
                        format!(
                            "circular alias detected in '{root_path}' referencing '{{{target}}}'"
                        ),
                    )
                    .with_token_path(root_path.as_str());
                    if let Some(src) = root_source {
                        diag = diag.with_source(src);
                    }
                    diagnostics.push(diag);
                    return None;
                }

                if graph.get(target).is_none() {
                    let mut diag = Diagnostic::error(
                        DiagnosticCode::UnresolvedAlias,
                        format!(
                            "unresolved nested alias '{{{target}}}' referenced by '{root_path}'"
                        ),
                    )
                    .with_token_path(root_path.as_str());
                    if let Some(src) = root_source {
                        diag = diag.with_source(src);
                    }
                    diagnostics.push(diag);
                    visiting.remove(target);
                    return None;
                }

                alias_chain.push(target.clone());
                let resolved = resolve_token_value(
                    graph,
                    root_path,
                    root_source,
                    target,
                    visiting,
                    alias_chain,
                    diagnostics,
                );
                visiting.remove(target);
                return resolved.map(|(v, _)| v);
            }
            Err(err) => {
                let mut diag = Diagnostic::error(
                    DiagnosticCode::InvalidPath,
                    format!("invalid nested token reference: {err}"),
                )
                .with_token_path(root_path.as_str());
                if let Some(src) = root_source {
                    diag = diag.with_source(src);
                }
                diagnostics.push(diag);
                return None;
            }
        }
    }

    match val {
        Value::Array(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(resolve_nested_value(
                    graph,
                    root_path,
                    root_source,
                    item,
                    visiting,
                    alias_chain,
                    diagnostics,
                )?);
            }
            Some(Value::Array(out))
        }
        Value::Object(map) => {
            let mut out = serde_json::Map::with_capacity(map.len());
            for (k, v) in map {
                out.insert(
                    k.clone(),
                    resolve_nested_value(
                        graph,
                        root_path,
                        root_source,
                        v,
                        visiting,
                        alias_chain,
                        diagnostics,
                    )?,
                );
            }
            Some(Value::Object(out))
        }
        primitive => Some(primitive.clone()),
    }
}
