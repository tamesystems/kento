//! Language Server Protocol (LSP) server for DTCG 2025.10 design tokens.
//!
//! Provides live diagnostics (`publishDiagnostics`), `{alias}` autocomplete,
//! hover previews (resolved value, type, lineage, dependents), and go-to-definition.

use kento_compiler::load_snapshot;
use kento_core::{Diagnostic, Severity, TokenGraph, TokenPath, TokenType};
use kento_parser::{index_json_key_spans, parse_str};
use kento_resolver::{ResolvedToken, resolve_graph};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

#[derive(Debug, Deserialize)]
struct LspMessage {
    #[allow(dead_code)]
    jsonrpc: Option<String>,
    id: Option<Value>,
    method: Option<String>,
    #[serde(default)]
    params: Value,
}

/// Stateful Language Server holding open document buffers and optional workspace manifest.
#[derive(Debug, Default)]
pub struct LspServer {
    manifest_path: Option<PathBuf>,
    documents: BTreeMap<String, String>,
    shutdown_requested: bool,
}

impl LspServer {
    /// Creates a new LSP server optionally anchored to a `kento.toml` or `.resolver.json`.
    #[must_use]
    pub fn new(manifest_path: Option<PathBuf>) -> Self {
        Self {
            manifest_path,
            documents: BTreeMap::new(),
            shutdown_requested: false,
        }
    }

    /// Runs the standard LSP `Content-Length` framed stdio loop until `exit` or EOF.
    pub fn serve_stdio(&mut self) -> std::io::Result<()> {
        let stdin = std::io::stdin();
        let stdout = std::io::stdout();
        let mut reader = stdin.lock();
        let mut writer = stdout.lock();

        while let Some(body) = read_lsp_frame(&mut reader)? {
            let outbound = self.handle_message(&body);
            for msg in outbound {
                write_lsp_frame(&mut writer, &msg)?;
            }
            if self.shutdown_requested && body.contains("\"exit\"") {
                break;
            }
        }

        Ok(())
    }

    /// Processes a single JSON-RPC LSP message and returns zero or more serialized outbound
    /// responses/notifications (e.g. `publishDiagnostics`).
    pub fn handle_message(&mut self, raw: &str) -> Vec<String> {
        let msg: LspMessage = match serde_json::from_str(raw) {
            Ok(m) => m,
            Err(err) => {
                return vec![
                    json!({
                        "jsonrpc": "2.0",
                        "id": Value::Null,
                        "error": { "code": -32700, "message": format!("Parse error: {err}") }
                    })
                    .to_string(),
                ];
            }
        };

        let Some(method) = msg.method.as_deref() else {
            return Vec::new();
        };

        match method {
            "initialize" => Self::on_initialize(msg.id),
            "initialized" | "exit" => Vec::new(),
            "shutdown" => {
                self.shutdown_requested = true;
                msg.id.map_or_else(Vec::new, |id| {
                    vec![json!({ "jsonrpc": "2.0", "id": id, "result": Value::Null }).to_string()]
                })
            }
            "textDocument/didOpen" => self.on_did_open(&msg.params),
            "textDocument/didChange" => self.on_did_change(&msg.params),
            "textDocument/didClose" => {
                if let Some(uri) = msg
                    .params
                    .pointer("/textDocument/uri")
                    .and_then(Value::as_str)
                {
                    self.documents.remove(uri);
                }
                Vec::new()
            }
            "textDocument/completion" => self.on_completion(msg.id, &msg.params),
            "textDocument/hover" => self.on_hover(msg.id, &msg.params),
            "textDocument/definition" => self.on_definition(msg.id, &msg.params),
            other => msg.id.map_or_else(Vec::new, |id| {
                vec![
                    json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "error": { "code": -32601, "message": format!("Method not found: '{other}'") }
                    })
                    .to_string(),
                ]
            }),
        }
    }

    fn on_initialize(id: Option<Value>) -> Vec<String> {
        let Some(id) = id else {
            return Vec::new();
        };
        vec![
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "capabilities": {
                        "textDocumentSync": 1,
                        "hoverProvider": true,
                        "definitionProvider": true,
                        "completionProvider": {
                            "triggerCharacters": ["{", "."]
                        }
                    },
                    "serverInfo": {
                        "name": "kento-lsp",
                        "version": env!("CARGO_PKG_VERSION")
                    }
                }
            })
            .to_string(),
        ]
    }

    fn on_did_open(&mut self, params: &Value) -> Vec<String> {
        let Some(uri) = params.pointer("/textDocument/uri").and_then(Value::as_str) else {
            return Vec::new();
        };
        let Some(text) = params.pointer("/textDocument/text").and_then(Value::as_str) else {
            return Vec::new();
        };
        self.documents.insert(uri.to_owned(), text.to_owned());
        vec![Self::build_diagnostics_notification(uri, text)]
    }

    fn on_did_change(&mut self, params: &Value) -> Vec<String> {
        let Some(uri) = params.pointer("/textDocument/uri").and_then(Value::as_str) else {
            return Vec::new();
        };
        let Some(text) = params
            .pointer("/contentChanges/0/text")
            .and_then(Value::as_str)
        else {
            return Vec::new();
        };
        self.documents.insert(uri.to_owned(), text.to_owned());
        vec![Self::build_diagnostics_notification(uri, text)]
    }

    fn build_diagnostics_notification(uri: &str, text: &str) -> String {
        let parsed = parse_str(text, None);
        let resolved = resolve_graph(&parsed.graph, false);
        let mut all_diags = parsed.diagnostics;
        all_diags.extend(resolved.diagnostics);

        let lsp_diags: Vec<Value> = all_diags
            .iter()
            .map(|d| to_lsp_diagnostic(d, text))
            .collect();

        json!({
            "jsonrpc": "2.0",
            "method": "textDocument/publishDiagnostics",
            "params": {
                "uri": uri,
                "diagnostics": lsp_diags
            }
        })
        .to_string()
    }

    fn on_completion(&self, id: Option<Value>, params: &Value) -> Vec<String> {
        let Some(id) = id else {
            return Vec::new();
        };
        let uri = params
            .pointer("/textDocument/uri")
            .and_then(Value::as_str)
            .unwrap_or("");
        let line = params
            .pointer("/position/line")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let character = params
            .pointer("/position/character")
            .and_then(Value::as_u64)
            .unwrap_or(0);

        let prefix = self
            .documents
            .get(uri)
            .and_then(|text| extract_alias_prefix(text, line, character))
            .unwrap_or_default();

        let (_graph, resolved) = self.effective_graph(uri);
        let items: Vec<Value> = resolved
            .iter()
            .filter(|(path, _)| prefix.is_empty() || path.as_str().starts_with(&prefix))
            .map(|(path, tok)| {
                let kind = if tok.token_type == Some(TokenType::Color) {
                    16 // CompletionItemKind.Color
                } else {
                    21 // CompletionItemKind.Constant
                };
                let ty = tok.token_type.map_or("token", |t| t.as_dtcg_str());
                let detail = format!("{ty} = {}", tok.value);
                json!({
                    "label": path.as_str(),
                    "kind": kind,
                    "detail": detail,
                    "documentation": tok.description,
                })
            })
            .collect();

        vec![
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": { "isIncomplete": false, "items": items }
            })
            .to_string(),
        ]
    }

    fn on_hover(&self, id: Option<Value>, params: &Value) -> Vec<String> {
        let Some(id) = id else {
            return Vec::new();
        };
        let uri = params
            .pointer("/textDocument/uri")
            .and_then(Value::as_str)
            .unwrap_or("");
        let line = params
            .pointer("/position/line")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let character = params
            .pointer("/position/character")
            .and_then(Value::as_u64)
            .unwrap_or(0);

        let result = self
            .documents
            .get(uri)
            .and_then(|text| extract_alias_at(text, line, character))
            .and_then(|alias| TokenPath::parse(&alias).ok())
            .and_then(|path| {
                let (graph, resolved) = self.effective_graph(uri);
                let tok = resolved.get(&path)?;
                let ty = tok.token_type.map_or("unknown", |t| t.as_dtcg_str());
                let deps = graph.transitive_dependents(&path).len();
                let mut md = format!(
                    "**`{path}`** (`{ty}`)\n\nResolved: `{}`\n\nDependents: **{deps}**",
                    tok.value
                );
                if !tok.alias_chain.is_empty() {
                    let chain: Vec<&str> = tok.alias_chain.iter().map(TokenPath::as_str).collect();
                    let _ = write!(md, "\n\nAliases: `{}`", chain.join(" -> "));
                }
                if let Some(desc) = &tok.description {
                    let _ = write!(md, "\n\n{desc}");
                }
                Some(json!({
                    "contents": {
                        "kind": "markdown",
                        "value": md
                    }
                }))
            })
            .unwrap_or(Value::Null);

        vec![json!({ "jsonrpc": "2.0", "id": id, "result": result }).to_string()]
    }

    fn on_definition(&self, id: Option<Value>, params: &Value) -> Vec<String> {
        let Some(id) = id else {
            return Vec::new();
        };
        let uri = params
            .pointer("/textDocument/uri")
            .and_then(Value::as_str)
            .unwrap_or("");
        let line = params
            .pointer("/position/line")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let character = params
            .pointer("/position/character")
            .and_then(Value::as_u64)
            .unwrap_or(0);

        let location = self
            .documents
            .get(uri)
            .and_then(|text| {
                let alias = extract_alias_at(text, line, character)?;
                let range = find_token_range(text, &alias)?;
                Some(json!({ "uri": uri, "range": range }))
            })
            .unwrap_or(Value::Null);

        vec![json!({ "jsonrpc": "2.0", "id": id, "result": location }).to_string()]
    }

    fn effective_graph(&self, uri: &str) -> (TokenGraph, BTreeMap<TokenPath, ResolvedToken>) {
        if let Some(text) = self.documents.get(uri) {
            let parsed = parse_str(text, None);
            let res = resolve_graph(&parsed.graph, false);
            if !parsed.graph.is_empty() && res.diagnostics.is_empty() {
                return (parsed.graph, res.tokens);
            }
            // If standalone file references external primitives, merge with workspace manifest.
            if let Some(manifest) = &self.manifest_path
                && let Ok(ws) = load_snapshot(manifest, &BTreeMap::new(), false)
            {
                let mut combined = ws.graph;
                for (_, node) in parsed.graph.iter() {
                    combined.insert(node.clone());
                }
                let combined_res = resolve_graph(&combined, false);
                return (combined, combined_res.tokens);
            }
            return (parsed.graph, res.tokens);
        }

        if let Some(manifest) = &self.manifest_path
            && let Ok(ws) = load_snapshot(manifest, &BTreeMap::new(), false)
        {
            return (ws.graph, ws.resolved);
        }

        (TokenGraph::new(), BTreeMap::new())
    }
}

fn to_lsp_diagnostic(diag: &Diagnostic, text: &str) -> Value {
    let severity = match diag.severity {
        Severity::Error => 1,
        Severity::Warning => 2,
        Severity::Info => 3,
    };
    let range = diag
        .span
        .map(|sp| {
            json!({
                "start": { "line": sp.line.saturating_sub(1), "character": sp.column.saturating_sub(1) },
                "end": { "line": sp.end_line.saturating_sub(1), "character": sp.end_column.saturating_sub(1) }
            })
        })
        .or_else(|| {
            diag.token_path
                .as_deref()
                .and_then(|p| find_token_range(text, p))
        })
        .unwrap_or_else(|| {
            json!({
                "start": { "line": 0, "character": 0 },
                "end": { "line": 0, "character": 1 }
            })
        });

    json!({
        "range": range,
        "severity": severity,
        "code": diag.code.to_string(),
        "source": "kento",
        "message": diag.message
    })
}

/// Extracts the full token path inside `{...}` surrounding `(line, character)`.
fn extract_alias_at(text: &str, line: u64, character: u64) -> Option<String> {
    let line_str = text.lines().nth(usize::try_from(line).ok()?)?;
    let col = usize::try_from(character).ok()?.min(line_str.len());
    let before = &line_str[..col];
    let open = before.rfind('{')?;
    if before[open + 1..].contains('}') {
        return None;
    }
    let after = &line_str[open + 1..];
    let close_rel = after.find('}')?;
    let inner = &after[..close_rel];
    if inner.is_empty() {
        None
    } else {
        Some(inner.to_owned())
    }
}

/// Extracts the partial alias prefix typed after `{` up to the cursor position.
fn extract_alias_prefix(text: &str, line: u64, character: u64) -> Option<String> {
    let line_str = text.lines().nth(usize::try_from(line).ok()?)?;
    let col = usize::try_from(character).ok()?.min(line_str.len());
    let before = &line_str[..col];
    let open = before.rfind('{')?;
    let typed = &before[open + 1..];
    if typed.contains('}') {
        None
    } else {
        Some(typed.to_owned())
    }
}

/// Locates the exact 0-based LSP line/character range of a token path using Kento's JSON span
/// indexer, falling back to leaf-key search if needed.
fn find_token_range(text: &str, token_path: &str) -> Option<Value> {
    let spans = index_json_key_spans(text);
    if let Some(sp) = spans.get(token_path) {
        return Some(json!({
            "start": { "line": sp.line.saturating_sub(1), "character": sp.column.saturating_sub(1) },
            "end": { "line": sp.end_line.saturating_sub(1), "character": sp.end_column.saturating_sub(1) }
        }));
    }
    let leaf = token_path.rsplit('.').next()?;
    let needle = format!("\"{leaf}\"");
    for (line_idx, line) in text.lines().enumerate() {
        if let Some(col) = line.find(&needle) {
            return Some(json!({
                "start": { "line": line_idx, "character": col },
                "end": { "line": line_idx, "character": col + needle.len() }
            }));
        }
    }
    None
}

/// Reads a single `Content-Length` framed LSP JSON message from `reader`.
pub fn read_lsp_frame<R: BufRead>(reader: &mut R) -> std::io::Result<Option<String>> {
    let mut content_length: Option<usize> = None;
    let mut header = String::new();

    loop {
        header.clear();
        let n = reader.read_line(&mut header)?;
        if n == 0 {
            return Ok(None);
        }
        let trimmed = header.trim();
        if trimmed.is_empty() {
            break;
        }
        if let Some(val) = trimmed
            .strip_prefix("Content-Length:")
            .or_else(|| trimmed.strip_prefix("content-length:"))
        {
            content_length = val.trim().parse().ok();
        }
    }

    let Some(len) = content_length else {
        return Ok(None);
    };

    let mut buf = vec![0u8; len];
    reader.read_exact(&mut buf)?;
    Ok(Some(String::from_utf8_lossy(&buf).into_owned()))
}

/// Writes a single `Content-Length` framed LSP JSON message to `writer`.
pub fn write_lsp_frame<W: Write>(writer: &mut W, payload: &str) -> std::io::Result<()> {
    write!(writer, "Content-Length: {}\r\n\r\n{payload}", payload.len())?;
    writer.flush()
}

/// Helper to create a `file://` URI from a path.
#[must_use]
pub fn path_to_uri(path: &Path) -> String {
    format!("file://{}", path.display())
}
