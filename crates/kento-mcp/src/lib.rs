//! Model Context Protocol (MCP) JSON-RPC 2.0 server exposing Kento's live design token graph
//! so AI coding agents can query, inspect, search, and verify design tokens accurately.

use kento_compiler::{CheckOutput, load_snapshot, project_stylesheet_ledger};
use kento_core::{TokenPath, TypedValue};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

/// MCP protocol version advertised during `initialize`.
pub const MCP_PROTOCOL_VERSION: &str = "2024-11-05";

/// Incoming JSON-RPC 2.0 request/notification envelope.
#[derive(Debug, Deserialize)]
struct RpcRequest {
    #[allow(dead_code)]
    jsonrpc: Option<String>,
    id: Option<Value>,
    method: String,
    #[serde(default)]
    params: Value,
}

/// Outgoing JSON-RPC 2.0 response envelope.
#[derive(Debug, Serialize)]
struct RpcResponse {
    jsonrpc: &'static str,
    id: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<RpcError>,
}

#[derive(Debug, Serialize)]
struct RpcError {
    code: i32,
    message: String,
}

/// Stateless MCP server bound to a Kento project manifest, resolver, or token file.
pub struct McpServer {
    manifest_path: PathBuf,
}

impl McpServer {
    /// Creates an MCP server targeting `manifest_path` (`kento.toml`, `.resolver.json`, or `.tokens.json`).
    #[must_use]
    pub fn new(manifest_path: impl AsRef<Path>) -> Self {
        Self {
            manifest_path: manifest_path.as_ref().to_path_buf(),
        }
    }

    /// Runs a blocking JSON-RPC 2.0 line-delimited stdio loop until EOF.
    pub fn serve_stdio(&self) -> std::io::Result<()> {
        let stdin = std::io::stdin();
        let stdout = std::io::stdout();
        let mut out = stdout.lock();

        for line_res in stdin.lock().lines() {
            let line = line_res?;
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Some(reply) = self.handle_message(trimmed) {
                writeln!(out, "{reply}")?;
                out.flush()?;
            }
        }

        Ok(())
    }

    /// Handles a single JSON-RPC 2.0 message line and returns an optional serialized JSON reply
    /// (`None` for notifications that carry no `id`).
    #[must_use]
    pub fn handle_message(&self, raw: &str) -> Option<String> {
        let req: RpcRequest = match serde_json::from_str(raw) {
            Ok(r) => r,
            Err(err) => {
                let resp = RpcResponse {
                    jsonrpc: "2.0",
                    id: Value::Null,
                    result: None,
                    error: Some(RpcError {
                        code: -32700,
                        message: format!("Parse error: {err}"),
                    }),
                };
                return serde_json::to_string(&resp).ok();
            }
        };

        // Notifications (no `id`) receive no response per JSON-RPC 2.0.
        let id = req.id?;

        let response = match req.method.as_str() {
            "initialize" => ok_response(
                id,
                json!({
                    "protocolVersion": MCP_PROTOCOL_VERSION,
                    "capabilities": {
                        "tools": {}
                    },
                    "serverInfo": {
                        "name": "kento",
                        "version": env!("CARGO_PKG_VERSION")
                    }
                }),
            ),
            "ping" => ok_response(id, json!({})),
            "tools/list" => ok_response(id, json!({ "tools": tool_definitions() })),
            "tools/call" => self.handle_tool_call(id, &req.params),
            other => err_response(id, -32601, format!("Method not found: '{other}'")),
        };

        serde_json::to_string(&response).ok()
    }

    fn handle_tool_call(&self, id: Value, params: &Value) -> RpcResponse {
        let Some(name) = params.get("name").and_then(Value::as_str) else {
            return err_response(id, -32602, "Missing required 'name' parameter".to_owned());
        };
        let args = params
            .get("arguments")
            .cloned()
            .unwrap_or_else(|| json!({}));

        let contexts = extract_context_map(&args);

        let result = match name {
            "list_tokens" => self.tool_list_tokens(&args, &contexts),
            "inspect_token" => self.tool_inspect_token(&args, &contexts),
            "search_tokens" => self.tool_search_tokens(&args, &contexts),
            "resolve_context" => self.tool_resolve_context(&contexts),
            "check_contrast" => self.tool_check_contrast(&args, &contexts),
            other => Err(format!("Unknown tool '{other}'")),
        };

        match result {
            Ok(payload) => ok_response(
                id,
                json!({
                    "content": [{
                        "type": "text",
                        "text": serde_json::to_string_pretty(&payload).unwrap_or_default()
                    }],
                    "isError": false
                }),
            ),
            Err(msg) => ok_response(
                id,
                json!({
                    "content": [{
                        "type": "text",
                        "text": msg
                    }],
                    "isError": true
                }),
            ),
        }
    }

    fn load(&self, contexts: &BTreeMap<String, String>) -> Result<CheckOutput, String> {
        load_snapshot(&self.manifest_path, contexts, false).map_err(|e| e.to_string())
    }

    /// [`Self::load`] for tools that report tokens: a context that does not resolve is an
    /// error naming the context and the resolver diagnostics, not a partial token list.
    fn load_resolved(&self, contexts: &BTreeMap<String, String>) -> Result<CheckOutput, String> {
        let out = self.load(contexts)?;
        if out.error_count() == 0 {
            return Ok(out);
        }
        let errors: Vec<String> = out
            .diagnostics
            .iter()
            .filter(|d| d.severity == kento_core::Severity::Error)
            .map(ToString::to_string)
            .collect();
        let which = if contexts.is_empty() {
            "the default context".to_owned()
        } else {
            contexts
                .iter()
                .map(|(axis, context)| format!("axis '{axis}', context '{context}'"))
                .collect::<Vec<_>>()
                .join(" combined with ")
        };
        Err(format!("{which} failed to resolve: {}", errors.join("; ")))
    }

    /// The custom property each token of `out` is declared as by the project's stylesheet
    /// targets in a default build, for the requested `contexts` (`null` in responses for
    /// tokens the build does not declare there). Contexts that fail to resolve are skipped:
    /// the requested snapshot was validated by [`Self::load_resolved`] already.
    fn css_vars(
        &self,
        out: &CheckOutput,
        contexts: &BTreeMap<String, String>,
    ) -> Result<BTreeMap<TokenPath, String>, String> {
        let ledger = project_stylesheet_ledger(&self.manifest_path).map_err(|e| e.to_string())?;
        let names = ledger.css_names();
        let wanted: Vec<String> = contexts.iter().map(|(k, v)| format!("{k}={v}")).collect();
        let wanted: Vec<&str> = wanted.iter().map(String::as_str).collect();
        Ok(out
            .resolved
            .keys()
            .filter_map(|path| {
                let name = names.get(path, &wanted, wanted.is_empty())?;
                Some((path.clone(), name.to_owned()))
            })
            .collect())
    }

    fn tool_list_tokens(
        &self,
        args: &Value,
        contexts: &BTreeMap<String, String>,
    ) -> Result<Value, String> {
        let out = self.load_resolved(contexts)?;
        let css_vars = self.css_vars(&out, contexts)?;
        let filter_type = args.get("type").and_then(Value::as_str);
        let filter_prefix = args.get("prefix").and_then(Value::as_str);

        let items: Vec<Value> = out
            .resolved
            .iter()
            .filter(|(path, tok)| {
                if let Some(prefix) = filter_prefix
                    && !path.as_str().starts_with(prefix)
                {
                    return false;
                }
                if let Some(ty) = filter_type
                    && tok.token_type.map(|t| t.as_dtcg_str()) != Some(ty)
                {
                    return false;
                }
                true
            })
            .map(|(path, tok)| {
                json!({
                    "path": path.as_str(),
                    "cssVar": css_vars.get(path),
                    "type": tok.token_type.map(|t| t.as_dtcg_str()),
                    "value": tok.value,
                    "description": tok.description,
                    "deprecated": tok.deprecated,
                })
            })
            .collect();

        Ok(json!({
            "activeContexts": out.active_contexts,
            "count": items.len(),
            "tokens": items
        }))
    }

    fn tool_inspect_token(
        &self,
        args: &Value,
        contexts: &BTreeMap<String, String>,
    ) -> Result<Value, String> {
        let raw_path = args
            .get("path")
            .and_then(Value::as_str)
            .ok_or_else(|| "Missing required 'path' argument".to_owned())?;
        let path = TokenPath::parse(raw_path).map_err(|e| e.to_string())?;
        let out = self.load_resolved(contexts)?;

        let resolved = out
            .resolved
            .get(&path)
            .ok_or_else(|| format!("Token '{path}' not found"))?;
        let dependencies: Vec<&str> = out
            .graph
            .dependencies_of(&path)
            .map_or_default(|s| s.iter().map(TokenPath::as_str).collect());
        let dependents: Vec<String> = out
            .graph
            .transitive_dependents(&path)
            .into_iter()
            .map(|p| p.as_str().to_owned())
            .collect();

        Ok(json!({
            "path": path.as_str(),
            "cssVar": self.css_vars(&out, contexts)?.get(&path),
            "activeContexts": out.active_contexts,
            "token": resolved,
            "directDependencies": dependencies,
            "transitiveDependents": dependents,
        }))
    }

    fn tool_search_tokens(
        &self,
        args: &Value,
        contexts: &BTreeMap<String, String>,
    ) -> Result<Value, String> {
        let query = args
            .get("query")
            .and_then(Value::as_str)
            .ok_or_else(|| "Missing required 'query' argument".to_owned())?
            .to_lowercase();
        let filter_type = args.get("type").and_then(Value::as_str);

        let out = self.load_resolved(contexts)?;
        let css_vars = self.css_vars(&out, contexts)?;
        let matches: Vec<Value> = out
            .resolved
            .iter()
            .filter(|(path, tok)| {
                if let Some(ty) = filter_type
                    && tok.token_type.map(|t| t.as_dtcg_str()) != Some(ty)
                {
                    return false;
                }
                let in_path = path.as_str().to_lowercase().contains(&query);
                let in_desc = tok
                    .description
                    .as_deref()
                    .is_some_and(|d| d.to_lowercase().contains(&query));
                let in_val = tok.value.to_string().to_lowercase().contains(&query);
                in_path || in_desc || in_val
            })
            .map(|(path, tok)| {
                json!({
                    "path": path.as_str(),
                    "cssVar": css_vars.get(path),
                    "type": tok.token_type.map(|t| t.as_dtcg_str()),
                    "value": tok.value,
                    "description": tok.description,
                })
            })
            .collect();

        Ok(json!({
            "query": query,
            "activeContexts": out.active_contexts,
            "count": matches.len(),
            "matches": matches,
        }))
    }

    fn tool_resolve_context(&self, contexts: &BTreeMap<String, String>) -> Result<Value, String> {
        let out = self.load(contexts)?;
        Ok(json!({
            "activeContexts": out.active_contexts,
            "tokenCount": out.resolved.len(),
            "diagnostics": out.diagnostics,
            "tokens": out.resolved,
        }))
    }

    fn tool_check_contrast(
        &self,
        args: &Value,
        contexts: &BTreeMap<String, String>,
    ) -> Result<Value, String> {
        let fg_raw = args
            .get("foreground")
            .and_then(Value::as_str)
            .ok_or_else(|| "Missing required 'foreground' token path".to_owned())?;
        let bg_raw = args
            .get("background")
            .and_then(Value::as_str)
            .ok_or_else(|| "Missing required 'background' token path".to_owned())?;

        let fg_path = TokenPath::parse(fg_raw).map_err(|e| e.to_string())?;
        let bg_path = TokenPath::parse(bg_raw).map_err(|e| e.to_string())?;
        let out = self.load_resolved(contexts)?;

        let fg_tok = out
            .resolved
            .get(&fg_path)
            .ok_or_else(|| format!("Foreground token '{fg_path}' not found"))?;
        let bg_tok = out
            .resolved
            .get(&bg_path)
            .ok_or_else(|| format!("Background token '{bg_path}' not found"))?;

        let Some(TypedValue::Color(fg_color)) = &fg_tok.typed else {
            return Err(format!("Token '{fg_path}' is not a valid color token"));
        };
        let Some(TypedValue::Color(bg_color)) = &bg_tok.typed else {
            return Err(format!("Token '{bg_path}' is not a valid color token"));
        };

        let over_raw = args.get("over").and_then(Value::as_str);
        let effective_bg = if let Some(over_str) = over_raw {
            let over_path = TokenPath::parse(over_str).map_err(|e| e.to_string())?;
            let over_tok = out
                .resolved
                .get(&over_path)
                .ok_or_else(|| format!("Backdrop 'over' token '{over_path}' not found"))?;
            let Some(TypedValue::Color(over_color)) = &over_tok.typed else {
                return Err(format!(
                    "Backdrop 'over' token '{over_path}' is not a valid color token"
                ));
            };
            bg_color
                .composite_over(over_color)
                .map_err(|e| e.to_string())?
        } else {
            bg_color.clone()
        };

        let ratio = fg_color
            .contrast_ratio_over(&effective_bg)
            .map_err(|e| e.to_string())?;

        Ok(json!({
            "activeContexts": out.active_contexts,
            "foreground": fg_path.as_str(),
            "background": bg_path.as_str(),
            "over": over_raw,
            "effectiveBackground": effective_bg.to_css(),
            "ratio": (ratio * 100.0).round() / 100.0,
            "wcag": {
                "aaNormal": ratio >= 4.5,
                "aaLarge": ratio >= 3.0,
                "aaaNormal": ratio >= 7.0,
                "aaaLarge": ratio >= 4.5
            }
        }))
    }
}

fn extract_context_map(args: &Value) -> BTreeMap<String, String> {
    args.get("context")
        .and_then(Value::as_object)
        .map_or_else(BTreeMap::new, |obj| {
            obj.iter()
                .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_owned())))
                .collect()
        })
}

fn ok_response(id: Value, result: Value) -> RpcResponse {
    RpcResponse {
        jsonrpc: "2.0",
        id,
        result: Some(result),
        error: None,
    }
}

fn err_response(id: Value, code: i32, message: String) -> RpcResponse {
    RpcResponse {
        jsonrpc: "2.0",
        id,
        result: None,
        error: Some(RpcError { code, message }),
    }
}

fn tool_definitions() -> Value {
    json!([
        {
            "name": "list_tokens",
            "description": "List design tokens from the Kento token graph, optionally filtered by DTCG $type, path prefix, or resolver modifier context.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "type": { "type": "string", "description": "Optional DTCG $type filter (e.g. color, dimension, typography)" },
                    "prefix": { "type": "string", "description": "Optional dot-path prefix filter (e.g. color.button)" },
                    "context": { "type": "object", "additionalProperties": { "type": "string" }, "description": "Optional modifier context map (e.g. {\"theme\": \"dark\"})" }
                }
            }
        },
        {
            "name": "inspect_token",
            "description": "Inspect a single design token's resolved value, CSS variable name, alias chain, direct dependencies, and transitive dependents.",
            "inputSchema": {
                "type": "object",
                "required": ["path"],
                "properties": {
                    "path": { "type": "string", "description": "Dot-separated token path (e.g. color.button.primary.background)" },
                    "context": { "type": "object", "additionalProperties": { "type": "string" } }
                }
            }
        },
        {
            "name": "search_tokens",
            "description": "Search design tokens by path, description, or value to discover the right semantic token instead of hardcoding values.",
            "inputSchema": {
                "type": "object",
                "required": ["query"],
                "properties": {
                    "query": { "type": "string", "description": "Case-insensitive search substring" },
                    "type": { "type": "string", "description": "Optional DTCG $type filter" },
                    "context": { "type": "object", "additionalProperties": { "type": "string" } }
                }
            }
        },
        {
            "name": "resolve_context",
            "description": "Resolve the full design token graph for a given DTCG 2025.10 modifier context.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "context": { "type": "object", "additionalProperties": { "type": "string" } }
                }
            }
        },
        {
            "name": "check_contrast",
            "description": "Compute WCAG contrast ratio and AA/AAA compliance between two color tokens, alpha-compositing translucent foregrounds or a translucent background over an optional backdrop surface.",
            "inputSchema": {
                "type": "object",
                "required": ["foreground", "background"],
                "properties": {
                    "foreground": { "type": "string", "description": "Foreground color token path" },
                    "background": { "type": "string", "description": "Background color token path" },
                    "over": { "type": "string", "description": "Optional opaque backdrop surface token path beneath a translucent background" },
                    "context": { "type": "object", "additionalProperties": { "type": "string" } }
                }
            }
        }
    ])
}
