//! DTCG 2025.10 Format parser for JSON design token documents.

pub mod extends;
pub mod spans;
pub mod validate;

use extends::exceeds_json_depth;
pub use extends::{
    InheritedToken, expand_extends, expand_extends_traced, merge_token_documents,
    merge_token_documents_checked, resolve_json_pointer,
};
pub use spans::index_json_key_spans;
pub use validate::{validate_typed_value, validate_typed_value_lenient};

use kento_core::token::{TokenPathError, parse_inline_ref};
use kento_core::{
    Diagnostic, DiagnosticCode, GroupMetadata, TokenDeprecation, TokenGraph, TokenNode, TokenPath,
    TokenType, TokenValue,
};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Checks the syntax of a JSON Pointer after removing any fragment marker.
#[must_use]
pub fn is_valid_json_pointer(pointer: &str) -> bool {
    (pointer.is_empty() || pointer.starts_with('/'))
        && pointer
            .match_indices('~')
            .all(|(index, _)| matches!(pointer.as_bytes().get(index + 1), Some(b'0' | b'1')))
}

/// Parses a `#/.../$value/...` property JSON Pointer into its target token path and
/// sub-value JSON Pointer (leading `/`). Returns `None` for non-property pointers.
#[must_use]
pub fn parse_property_pointer(
    pointer: &str,
) -> Option<Result<(TokenPath, String), TokenPathError>> {
    let raw = pointer.strip_prefix('#')?;
    if !raw.starts_with('/') || !is_valid_json_pointer(raw) {
        return None;
    }
    let (token, property) = pointer.split_once("/$value/")?;
    let target = if token == "#" {
        Err(TokenPathError::Empty)
    } else {
        TokenPath::from_json_pointer(token)
    };
    Some(target.map(|path| (path, format!("/{property}"))))
}

/// Parses a `{ "$ref": "#/.../$value/..." }` JSON object into its target token path and
/// sub-value JSON Pointer.
#[must_use]
pub fn parse_property_ref(val: &Value) -> Option<(TokenPath, String)> {
    let obj = val.as_object()?;
    if obj.len() != 1 {
        return None;
    }
    parse_property_pointer(obj.get("$ref")?.as_str()?)?.ok()
}

/// Output of parsing one or more DTCG token documents.
#[derive(Debug, Default)]
pub struct ParseOutput {
    pub graph: TokenGraph,
    pub diagnostics: Vec<Diagnostic>,
}

/// Parses a single DTCG JSON string into an existing [`TokenGraph`], expanding `$extends`
/// and appending diagnostics.
pub fn parse_str_into(
    input: &str,
    source: Option<&Path>,
    graph: &mut TokenGraph,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let mut root: Value = match serde_json::from_str(input) {
        Ok(v) => v,
        Err(err) => {
            let mut diag = Diagnostic::error(
                DiagnosticCode::InvalidJson,
                format!("invalid JSON document: {err}"),
            )
            .with_span(kento_core::SourceSpan::point(err.line(), err.column()));
            if let Some(src) = source {
                diag = diag.with_source(src);
            }
            diagnostics.push(diag);
            return;
        }
    };

    let spans = index_json_key_spans(input);
    let diag_start = diagnostics.len();
    parse_document::<true>(&mut root, source, graph, diagnostics, None);

    // Attach exact source spans to parsed nodes and diagnostics.
    graph.attach_spans(&spans);

    for diag in &mut diagnostics[diag_start..] {
        if diag.span.is_none()
            && let Some(tp) = diag.token_path.as_deref()
            && let Some(&span) = spans.get(tp)
        {
            diag.span = Some(span);
        }
    }
}

/// Parses an already-deserialized (and optionally pre-merged) DTCG JSON [`Value`]
/// into an existing [`TokenGraph`], expanding `$extends` group inheritance first.
pub fn parse_value_into(
    root: &mut Value,
    source: Option<&Path>,
    graph: &mut TokenGraph,
    diagnostics: &mut Vec<Diagnostic>,
) {
    parse_document::<false>(root, source, graph, diagnostics, None);
}

/// [`parse_value_into`], also returning the tokens that are in the document through a
/// group's `$extends` (see [`expand_extends_traced`]).
pub fn parse_value_into_traced(
    root: &mut Value,
    source: Option<&Path>,
    graph: &mut TokenGraph,
    diagnostics: &mut Vec<Diagnostic>,
) -> Vec<InheritedToken> {
    let mut inherited = Vec::new();
    parse_document::<false>(root, source, graph, diagnostics, Some(&mut inherited));
    inherited
}

/// Consume a checked merge result, moving token values and extensions into
/// the graph. The public borrowed-value functions keep the expanded JSON intact.
pub fn parse_merged_into(
    document: extends::TokenDocument,
    source: Option<&Path>,
    graph: &mut TokenGraph,
    diagnostics: &mut Vec<Diagnostic>,
) {
    parse_document::<true>(&mut document.into_value(), source, graph, diagnostics, None);
}

fn parse_document<const TAKE: bool>(
    root: &mut Value,
    source: Option<&Path>,
    graph: &mut TokenGraph,
    diagnostics: &mut Vec<Diagnostic>,
    inherited: Option<&mut Vec<InheritedToken>>,
) {
    let invalid = if !root.is_object() {
        Some("DTCG token document root must be a JSON object")
    } else if exceeds_json_depth(root) {
        Some("DTCG token document exceeds the maximum JSON nesting depth")
    } else {
        None
    };
    if let Some(message) = invalid {
        let mut diag = Diagnostic::error(DiagnosticCode::InvalidJson, message);
        if let Some(src) = source {
            diag = diag.with_source(src);
        }
        diagnostics.push(diag);
        return;
    }

    if extends::expand_bounded(root, source, diagnostics, inherited) && exceeds_json_depth(root) {
        let mut diag = Diagnostic::error(
            DiagnosticCode::InvalidJson,
            "expanded token document exceeds the maximum JSON nesting depth",
        );
        if let Some(src) = source {
            diag = diag.with_source(src);
        }
        diagnostics.push(diag);
        return;
    }

    let Some(obj) = root.as_object_mut() else {
        return;
    };

    let src_buf = source.map(Path::to_path_buf);
    walk_group::<TAKE>(obj, None, None, None, src_buf.as_ref(), graph, diagnostics);
}

/// Parses a single DTCG JSON string into a new [`ParseOutput`].
#[must_use]
pub fn parse_str(input: &str, source: Option<&Path>) -> ParseOutput {
    let mut output = ParseOutput::default();
    parse_str_into(input, source, &mut output.graph, &mut output.diagnostics);
    output
}

fn walk_group<const TAKE: bool>(
    obj: &mut Map<String, Value>,
    prefix: Option<&TokenPath>,
    inherited_type: Option<TokenType>,
    inherited_custom_type: Option<&str>,
    source: Option<&PathBuf>,
    graph: &mut TokenGraph,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let (own_type, own_custom_type) = parse_type_field(obj, prefix, source, diagnostics);
    let group_type = own_type.or(inherited_type);
    let group_custom_type = if own_type.is_some() {
        None
    } else {
        own_custom_type.as_deref().or(inherited_custom_type)
    };

    if let Some(group_path) = prefix {
        let meta = GroupMetadata {
            token_type: group_type,
            description: obj
                .get("$description")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned),
            deprecated: parse_deprecated_field(obj),
            extends: obj
                .get("$extends")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned),
            extensions: parse_extensions_field::<TAKE>(obj),
        };
        graph.insert_group(group_path.clone(), meta);
    }

    // Per DTCG 2025.10, a group may declare a `$root` token alongside sibling tokens/subgroups.
    if let Some(root_val) = obj.get_mut("$root") {
        parse_root_token::<TAKE>(
            root_val,
            prefix,
            group_type,
            group_custom_type,
            source,
            graph,
            diagnostics,
        );
    }

    for (key, value) in obj {
        // Group-level DTCG metadata properties start with '$' (`$root` is handled above).
        if key.starts_with('$') {
            continue;
        }

        let path_result = match prefix {
            Some(parent) => parent.join(key),
            None => TokenPath::parse(key),
        };

        let path = match path_result {
            Ok(p) => p,
            Err(err) => {
                let mut diag = Diagnostic::error(DiagnosticCode::InvalidPath, err.to_string());
                if let Some(src) = source {
                    diag = diag.with_source(src);
                }
                diagnostics.push(diag);
                continue;
            }
        };

        let Some(child_obj) = value.as_object_mut() else {
            let mut diag = Diagnostic::error(
                DiagnosticCode::InvalidJson,
                format!("expected token or group object at '{path}'"),
            )
            .with_token_path(path.as_str());
            if let Some(src) = source {
                diag = diag.with_source(src);
            }
            diagnostics.push(diag);
            continue;
        };

        if child_obj.contains_key("$value") {
            parse_token::<TAKE>(
                child_obj,
                &path,
                group_type,
                group_custom_type,
                source,
                graph,
                diagnostics,
            );
        } else {
            walk_group::<TAKE>(
                child_obj,
                Some(&path),
                group_type,
                group_custom_type,
                source,
                graph,
                diagnostics,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn parse_root_token<const TAKE: bool>(
    root_val: &mut Value,
    prefix: Option<&TokenPath>,
    group_type: Option<TokenType>,
    group_custom_type: Option<&str>,
    source: Option<&PathBuf>,
    graph: &mut TokenGraph,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let root_path_res = match prefix {
        Some(parent) => parent.join("$root"),
        None => TokenPath::parse("$root"),
    };
    match root_path_res {
        Ok(root_path) => {
            if let Some(root_obj) = root_val.as_object_mut()
                && root_obj.contains_key("$value")
            {
                parse_token::<TAKE>(
                    root_obj,
                    &root_path,
                    group_type,
                    group_custom_type,
                    source,
                    graph,
                    diagnostics,
                );
            } else {
                let mut diag = Diagnostic::error(
                    DiagnosticCode::InvalidJson,
                    format!("'$root' at '{root_path}' must be a token object with '$value'"),
                )
                .with_token_path(root_path.as_str());
                if let Some(src) = source {
                    diag = diag.with_source(src);
                }
                diagnostics.push(diag);
            }
        }
        Err(err) => {
            let mut diag = Diagnostic::error(DiagnosticCode::InvalidPath, err.to_string());
            if let Some(src) = source {
                diag = diag.with_source(src);
            }
            diagnostics.push(diag);
        }
    }
}

fn parse_token<const TAKE: bool>(
    obj: &mut Map<String, Value>,
    path: &TokenPath,
    inherited_type: Option<TokenType>,
    inherited_custom_type: Option<&str>,
    source: Option<&PathBuf>,
    graph: &mut TokenGraph,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let (own_type, own_custom_type) = parse_type_field(obj, Some(path), source, diagnostics);
    let token_type = own_type.or(inherited_type);
    let custom_type = if token_type.is_some() {
        None
    } else {
        own_custom_type.or_else(|| inherited_custom_type.map(ToOwned::to_owned))
    };
    let raw_val = &mut obj["$value"];

    let value = parse_value::<TAKE>(raw_val, path, source, diagnostics);

    let description = obj
        .get("$description")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);

    let deprecated = parse_deprecated_field(obj);
    let extensions = parse_extensions_field::<TAKE>(obj);

    let node = TokenNode {
        path: path.clone(),
        token_type,
        custom_type,
        value,
        description,
        deprecated,
        extensions,
        source: source.cloned(),
        span: None,
    };

    if graph.insert(node).is_some() {
        let mut diag = Diagnostic::warning(
            DiagnosticCode::DuplicateToken,
            format!("token '{path}' was redefined; later definition takes precedence"),
        )
        .with_token_path(path.as_str());
        if let Some(src) = source {
            diag = diag.with_source(src);
        }
        diagnostics.push(diag);
    }
}

fn parse_deprecated_field(obj: &Map<String, Value>) -> Option<TokenDeprecation> {
    obj.get("$deprecated").and_then(|v| match v {
        Value::Bool(b) => Some(TokenDeprecation::Flag(*b)),
        Value::String(s) => Some(TokenDeprecation::Reason(s.clone())),
        _ => None,
    })
}

fn parse_extensions_field<const TAKE: bool>(
    obj: &mut Map<String, Value>,
) -> BTreeMap<String, Value> {
    if TAKE {
        return match obj.remove("$extensions") {
            Some(Value::Object(entries)) => entries.into_iter().collect(),
            _ => BTreeMap::new(),
        };
    }
    obj.get("$extensions")
        .and_then(Value::as_object)
        .map_or_else(BTreeMap::new, |m| {
            m.iter().map(|(k, v)| (k.clone(), v.clone())).collect()
        })
}

fn parse_type_field(
    obj: &Map<String, Value>,
    path: Option<&TokenPath>,
    source: Option<&PathBuf>,
    diagnostics: &mut Vec<Diagnostic>,
) -> (Option<TokenType>, Option<String>) {
    let Some(type_val) = obj.get("$type") else {
        return (None, None);
    };
    let Some(type_str) = type_val.as_str() else {
        let mut diag = Diagnostic::error(
            DiagnosticCode::UnknownType,
            "$type property must be a string",
        );
        if let Some(p) = path {
            diag = diag.with_token_path(p.as_str());
        }
        if let Some(src) = source {
            diag = diag.with_source(src);
        }
        diagnostics.push(diag);
        return (None, Some("<non-string>".to_owned()));
    };

    if let Some(parsed) = TokenType::from_dtcg_str(type_str) {
        (Some(parsed), None)
    } else {
        let mut diag = Diagnostic::error(
            DiagnosticCode::UnknownType,
            format!("unknown DTCG token type '{type_str}'"),
        );
        if let Some(p) = path {
            diag = diag.with_token_path(p.as_str());
        }
        if let Some(src) = source {
            diag = diag.with_source(src);
        }
        diagnostics.push(diag);
        (None, Some(type_str.to_owned()))
    }
}

fn parse_value<const TAKE: bool>(
    raw: &mut Value,
    path: &TokenPath,
    source: Option<&PathBuf>,
    diagnostics: &mut Vec<Diagnostic>,
) -> TokenValue {
    // Preserve property pointers for the resolver. TokenPath can only represent whole tokens.
    if raw.as_object().is_some_and(|object| object.len() == 1)
        && let Some(pointer) = raw.get("$ref").and_then(Value::as_str)
        && let Some(pointer) = pointer.strip_prefix('#')
        && (pointer.contains("/$value/") || !is_valid_json_pointer(pointer))
    {
        return TokenValue::Raw(if TAKE { raw.take() } else { raw.clone() });
    }

    if let Some(ref_res) = parse_inline_ref(raw) {
        match ref_res {
            Ok(r) => return TokenValue::Alias(r.target().clone()),
            Err(err) => {
                let mut diag = Diagnostic::error(
                    DiagnosticCode::InvalidPath,
                    format!("invalid token reference: {err}"),
                )
                .with_token_path(path.as_str());
                if let Some(src) = source {
                    diag = diag.with_source(src);
                }
                diagnostics.push(diag);
            }
        }
    }

    TokenValue::Raw(if TAKE { raw.take() } else { raw.clone() })
}
