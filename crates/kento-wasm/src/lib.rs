//! Portable, zero-filesystem-I/O JSON API for Kento — builds cleanly for both native
//! targets and `wasm32-unknown-unknown` (browsers, Figma plugins, edge runtimes).

use kento_color::ColorValue;
use kento_compiler::{
    CssGenerator, ReactNativeGenerator, TypeScriptGenerator, diff_snapshots, format_dtcg_str,
};
use kento_core::{Diagnostic, Severity, TargetConfig, TokenPath};
use kento_parser::parse_str;
use kento_plugin::{GenerateContext, Generator};
use kento_resolver::{ResolvedToken, resolve_graph};
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Serialize)]
struct ResolveResponse {
    ok: bool,
    tokens: BTreeMap<TokenPath, ResolvedToken>,
    diagnostics: Vec<Diagnostic>,
}

#[derive(Serialize)]
struct FormatResponse {
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    formatted: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

#[derive(Serialize)]
struct CompileTextResponse {
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    output: Option<String>,
    diagnostics: Vec<Diagnostic>,
}

#[derive(Serialize)]
struct ContrastResponse {
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    ratio: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    aa_normal: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    aa_large: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    aaa_normal: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    aaa_large: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

/// Parses, resolves, and validates a DTCG 2025.10 JSON string, returning a JSON report.
#[must_use]
pub fn parse_and_resolve_json(tokens_json: &str, strict: bool) -> String {
    let parsed = parse_str(tokens_json, None);
    let resolved = resolve_graph(&parsed.graph, strict);
    let mut diagnostics = parsed.diagnostics;
    diagnostics.extend(resolved.diagnostics);

    let ok = !diagnostics.iter().any(|d| d.severity == Severity::Error);
    let resp = ResolveResponse {
        ok,
        tokens: resolved.tokens,
        diagnostics,
    };
    serde_json::to_string(&resp).unwrap_or_else(|_| "{\"ok\":false}".to_owned())
}

/// Computes a semantic diff + `SemVer` bump between two DTCG JSON strings.
#[must_use]
pub fn diff_documents_json(base_json: &str, head_json: &str) -> String {
    let base_parsed = parse_str(base_json, None);
    let head_parsed = parse_str(head_json, None);
    let base_res = resolve_graph(&base_parsed.graph, false);
    let head_res = resolve_graph(&head_parsed.graph, false);
    let diff = diff_snapshots(&base_parsed.graph, &base_res.tokens, &head_res.tokens);
    serde_json::to_string(&diff).unwrap_or_else(|_| "{}".to_owned())
}

/// Canonically formats a DTCG JSON string.
#[must_use]
pub fn format_document_json(tokens_json: &str) -> String {
    let resp = match format_dtcg_str(tokens_json) {
        Ok(formatted) => FormatResponse {
            ok: true,
            formatted: Some(formatted),
            error: None,
        },
        Err(err) => FormatResponse {
            ok: false,
            formatted: None,
            error: Some(err.to_string()),
        },
    };
    serde_json::to_string(&resp).unwrap_or_else(|_| "{\"ok\":false}".to_owned())
}

/// Compiles a DTCG JSON string directly to CSS custom properties.
#[must_use]
pub fn compile_css_json(tokens_json: &str, preserve_references: bool) -> String {
    let parsed = parse_str(tokens_json, None);
    let resolved = resolve_graph(&parsed.graph, false);
    let mut diagnostics = parsed.diagnostics;
    diagnostics.extend(resolved.diagnostics);

    let has_err = diagnostics.iter().any(|d| d.severity == Severity::Error);
    if has_err {
        return serde_json::to_string(&CompileTextResponse {
            ok: false,
            output: None,
            diagnostics,
        })
        .unwrap_or_else(|_| "{\"ok\":false}".to_owned());
    }

    let target = TargetConfig {
        plugin: "css".to_owned(),
        output: PathBuf::from("tokens.css"),
        preserve_references,
        contexts: false,
    };
    let ctx = GenerateContext {
        graph: &parsed.graph,
        resolved: &resolved.tokens,
        target: &target,
    };
    let output = CssGenerator
        .generate(&ctx)
        .ok()
        .and_then(|mut v| v.pop())
        .map(|f| f.contents);

    serde_json::to_string(&CompileTextResponse {
        ok: output.is_some(),
        output,
        diagnostics,
    })
    .unwrap_or_else(|_| "{\"ok\":false}".to_owned())
}

/// Compiles a DTCG JSON string directly to a typed TypeScript module.
#[must_use]
pub fn compile_typescript_json(tokens_json: &str) -> String {
    let parsed = parse_str(tokens_json, None);
    let resolved = resolve_graph(&parsed.graph, false);
    let mut diagnostics = parsed.diagnostics;
    diagnostics.extend(resolved.diagnostics);

    let has_err = diagnostics.iter().any(|d| d.severity == Severity::Error);
    if has_err {
        return serde_json::to_string(&CompileTextResponse {
            ok: false,
            output: None,
            diagnostics,
        })
        .unwrap_or_else(|_| "{\"ok\":false}".to_owned());
    }

    let target = TargetConfig {
        plugin: "typescript".to_owned(),
        output: PathBuf::from("tokens.ts"),
        preserve_references: false,
        contexts: false,
    };
    let ctx = GenerateContext {
        graph: &parsed.graph,
        resolved: &resolved.tokens,
        target: &target,
    };
    let output = TypeScriptGenerator
        .generate(&ctx)
        .ok()
        .and_then(|mut v| v.pop())
        .map(|f| f.contents);

    serde_json::to_string(&CompileTextResponse {
        ok: output.is_some(),
        output,
        diagnostics,
    })
    .unwrap_or_else(|_| "{\"ok\":false}".to_owned())
}

/// Compiles a DTCG JSON string directly to a React Native `StyleSheet` TypeScript module.
#[must_use]
pub fn compile_react_native_json(tokens_json: &str) -> String {
    let parsed = parse_str(tokens_json, None);
    let resolved = resolve_graph(&parsed.graph, false);
    let mut diagnostics = parsed.diagnostics;
    diagnostics.extend(resolved.diagnostics);

    let has_err = diagnostics.iter().any(|d| d.severity == Severity::Error);
    if has_err {
        return serde_json::to_string(&CompileTextResponse {
            ok: false,
            output: None,
            diagnostics,
        })
        .unwrap_or_else(|_| "{\"ok\":false}".to_owned());
    }

    let target = TargetConfig {
        plugin: "react-native".to_owned(),
        output: PathBuf::from("tokens.rn.ts"),
        preserve_references: false,
        contexts: false,
    };
    let ctx = GenerateContext {
        graph: &parsed.graph,
        resolved: &resolved.tokens,
        target: &target,
    };
    let output = ReactNativeGenerator
        .generate(&ctx)
        .ok()
        .and_then(|mut v| v.pop())
        .map(|f| f.contents);

    serde_json::to_string(&CompileTextResponse {
        ok: output.is_some(),
        output,
        diagnostics,
    })
    .unwrap_or_else(|_| "{\"ok\":false}".to_owned())
}

/// Evaluates WCAG 2.1 contrast ratio and AA/AAA compliance between two DTCG color objects.
#[must_use]
pub fn check_color_contrast_json(fg_color_json: &str, bg_color_json: &str) -> String {
    let fg: ColorValue = match serde_json::from_str(fg_color_json) {
        Ok(c) => c,
        Err(err) => {
            return serde_json::to_string(&ContrastResponse {
                ok: false,
                ratio: None,
                aa_normal: None,
                aa_large: None,
                aaa_normal: None,
                aaa_large: None,
                error: Some(format!("invalid foreground color: {err}")),
            })
            .unwrap_or_default();
        }
    };
    let bg: ColorValue = match serde_json::from_str(bg_color_json) {
        Ok(c) => c,
        Err(err) => {
            return serde_json::to_string(&ContrastResponse {
                ok: false,
                ratio: None,
                aa_normal: None,
                aa_large: None,
                aaa_normal: None,
                aaa_large: None,
                error: Some(format!("invalid background color: {err}")),
            })
            .unwrap_or_default();
        }
    };

    let resp = match fg.contrast_ratio(&bg) {
        Ok(ratio) => ContrastResponse {
            ok: true,
            ratio: Some(ratio),
            aa_normal: Some(ratio >= 4.5),
            aa_large: Some(ratio >= 3.0),
            aaa_normal: Some(ratio >= 7.0),
            aaa_large: Some(ratio >= 4.5),
            error: None,
        },
        Err(err) => ContrastResponse {
            ok: false,
            ratio: None,
            aa_normal: None,
            aa_large: None,
            aaa_normal: None,
            aaa_large: None,
            error: Some(err.to_string()),
        },
    };
    serde_json::to_string(&resp).unwrap_or_default()
}
