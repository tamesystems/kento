//! In-memory multi-file project evaluation for WebAssembly, browsers, Figma plugins,
//! and the zero-Rust `@tamesystems/kento` Node CLI.

use kento_compiler::{
    CssGenerator, DocsGenerator, JsonGenerator, KotlinGenerator, ReactNativeGenerator,
    SwiftGenerator, TailwindGenerator, TypeScriptGenerator, diff_snapshots, react_native,
    run_default_lints,
};
use kento_core::{Config, Diagnostic, DiagnosticCode, Severity, TokenGraph, TokenPath, TokenValue};
use kento_parser::{merge_token_documents, parse_value_into};
use kento_plugin::{GenerateContext, GeneratedFile, Generator};
use kento_resolver::{
    ResolutionResult, ResolvedToken, ResolverDocument, resolve_document_in_memory, resolve_graph,
};
use serde::Serialize;
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::fmt::Write as _;

struct VirtualProjectOutput {
    config: Config,
    loaded_files: usize,
    active_contexts: BTreeMap<String, String>,
    graph: TokenGraph,
    resolved: BTreeMap<TokenPath, ResolvedToken>,
    diagnostics: Vec<Diagnostic>,
}

#[derive(Serialize)]
struct ProjectCheckResponse {
    ok: bool,
    loaded_files: usize,
    token_count: usize,
    resolved_count: usize,
    active_contexts: BTreeMap<String, String>,
    errors: usize,
    warnings: usize,
    diagnostics: Vec<Diagnostic>,
}

#[derive(Serialize)]
struct ProjectResolveResponse {
    ok: bool,
    spec: String,
    active_contexts: BTreeMap<String, String>,
    tokens: BTreeMap<TokenPath, ResolvedToken>,
    diagnostics: Vec<Diagnostic>,
}

#[derive(Serialize)]
struct ProjectBuildFile {
    path: String,
    contents: String,
}

#[derive(Serialize)]
struct ProjectBuildResponse {
    ok: bool,
    loaded_files: usize,
    token_count: usize,
    active_contexts: BTreeMap<String, String>,
    files: Vec<ProjectBuildFile>,
    diagnostics: Vec<Diagnostic>,
}

#[derive(Serialize)]
struct ProjectInspectResponse {
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    path: Option<TokenPath>,
    active_contexts: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    resolved: Option<ResolvedToken>,
    direct_dependencies: Vec<TokenPath>,
    transitive_dependents: Vec<TokenPath>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

#[derive(Serialize)]
struct ProjectLintResponse {
    ok: bool,
    errors: usize,
    warnings: usize,
    infos: usize,
    diagnostics: Vec<Diagnostic>,
}

#[derive(Serialize)]
struct ProjectDiffResponse {
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    diff: Option<kento_compiler::SemanticDiff>,
    diagnostics: Vec<Diagnostic>,
}

fn parse_string_map(raw: &str) -> Result<BTreeMap<String, String>, String> {
    if raw.trim().is_empty() {
        return Ok(BTreeMap::new());
    }
    serde_json::from_str(raw).map_err(|e| format!("invalid JSON string map: {e}"))
}

fn normalize_key(path: &str) -> String {
    path.trim_start_matches("./").replace('\\', "/")
}

fn lookup_vfs<'a>(vfs: &'a BTreeMap<String, String>, path: &str) -> Option<&'a String> {
    let norm = normalize_key(path);
    vfs.get(&norm).or_else(|| vfs.get(path))
}

fn evaluate_virtual_project(
    manifest_toml: &str,
    files_json: &str,
    contexts_json: &str,
) -> Result<VirtualProjectOutput, String> {
    let config: Config =
        toml::from_str(manifest_toml).map_err(|e| format!("failed to parse kento.toml: {e}"))?;
    let vfs = parse_string_map(files_json)?;
    let contexts = parse_string_map(contexts_json)?;

    if let Some(resolver_rel) = &config.project.resolver {
        let resolver_key = normalize_key(&resolver_rel.to_string_lossy());
        let Some(resolver_str) = lookup_vfs(&vfs, &resolver_key) else {
            return Err(format!(
                "resolver file '{resolver_key}' not found in virtual files"
            ));
        };
        let run =
            resolve_document_in_memory(resolver_str, &vfs, &contexts, config.validation.strict);
        return Ok(VirtualProjectOutput {
            config,
            loaded_files: run.loaded_files,
            active_contexts: run.active_contexts,
            graph: run.graph,
            resolved: run.resolution.tokens,
            diagnostics: run.diagnostics,
        });
    }

    if config.project.sources.is_empty() {
        return Err(
            "project manifest must configure either 'project.resolver' or 'project.sources'"
                .to_owned(),
        );
    }

    let mut graph = TokenGraph::new();
    let mut diagnostics = Vec::new();
    let mut merged = Value::Object(Map::new());

    for rel in &config.project.sources {
        let key = normalize_key(&rel.to_string_lossy());
        let Some(raw) = lookup_vfs(&vfs, &key) else {
            diagnostics.push(Diagnostic::error(
                DiagnosticCode::UnresolvedRef,
                format!("source file '{key}' not found in virtual files"),
            ));
            continue;
        };
        match serde_json::from_str::<Value>(raw) {
            Ok(val) => merge_token_documents(&mut merged, &val),
            Err(err) => diagnostics.push(Diagnostic::error(
                DiagnosticCode::InvalidJson,
                format!("invalid JSON in '{key}': {err}"),
            )),
        }
    }

    parse_value_into(&mut merged, None, &mut graph, &mut diagnostics);
    let ResolutionResult {
        tokens: resolved,
        diagnostics: res_diags,
    } = resolve_graph(&graph, config.validation.strict);
    diagnostics.extend(res_diags);

    Ok(VirtualProjectOutput {
        loaded_files: config.project.sources.len(),
        config,
        active_contexts: BTreeMap::new(),
        graph,
        resolved,
        diagnostics,
    })
}

/// Validates and resolves an entire Kento project (`kento.toml` + virtual files map).
#[must_use]
pub fn check_project_json(manifest_toml: &str, files_json: &str, contexts_json: &str) -> String {
    let out = match evaluate_virtual_project(manifest_toml, files_json, contexts_json) {
        Ok(o) => o,
        Err(msg) => {
            return serde_json::to_string(&ProjectCheckResponse {
                ok: false,
                loaded_files: 0,
                token_count: 0,
                resolved_count: 0,
                active_contexts: BTreeMap::new(),
                errors: 1,
                warnings: 0,
                diagnostics: vec![Diagnostic::error(DiagnosticCode::InvalidResolver, msg)],
            })
            .unwrap_or_default();
        }
    };

    let errors = out
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .count();
    let warnings = out
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Warning)
        .count();

    serde_json::to_string(&ProjectCheckResponse {
        ok: errors == 0,
        loaded_files: out.loaded_files,
        token_count: out.graph.len(),
        resolved_count: out.resolved.len(),
        active_contexts: out.active_contexts,
        errors,
        warnings,
        diagnostics: out.diagnostics,
    })
    .unwrap_or_default()
}

/// Resolves an entire Kento project for a context map and returns all resolved tokens as JSON.
#[must_use]
pub fn resolve_project_json(manifest_toml: &str, files_json: &str, contexts_json: &str) -> String {
    let out = match evaluate_virtual_project(manifest_toml, files_json, contexts_json) {
        Ok(o) => o,
        Err(msg) => {
            return serde_json::to_string(&ProjectResolveResponse {
                ok: false,
                spec: "2025.10".to_owned(),
                active_contexts: BTreeMap::new(),
                tokens: BTreeMap::new(),
                diagnostics: vec![Diagnostic::error(DiagnosticCode::InvalidResolver, msg)],
            })
            .unwrap_or_default();
        }
    };

    let ok = !out
        .diagnostics
        .iter()
        .any(|d| d.severity == Severity::Error);
    serde_json::to_string(&ProjectResolveResponse {
        ok,
        spec: out.config.project.spec,
        active_contexts: out.active_contexts,
        tokens: out.resolved,
        diagnostics: out.diagnostics,
    })
    .unwrap_or_default()
}

/// Compiles all targets configured in `kento.toml` (CSS, multi-context CSS, TypeScript,
/// React Native `StyleSheet`, multi-theme React Native, JSON) entirely in memory.
#[must_use]
pub fn build_project_json(manifest_toml: &str, files_json: &str, contexts_json: &str) -> String {
    let out = match evaluate_virtual_project(manifest_toml, files_json, contexts_json) {
        Ok(o) => o,
        Err(msg) => {
            return serde_json::to_string(&ProjectBuildResponse {
                ok: false,
                loaded_files: 0,
                token_count: 0,
                active_contexts: BTreeMap::new(),
                files: Vec::new(),
                diagnostics: vec![Diagnostic::error(DiagnosticCode::InvalidResolver, msg)],
            })
            .unwrap_or_default();
        }
    };

    let has_errors = out
        .diagnostics
        .iter()
        .any(|d| d.severity == Severity::Error);
    if has_errors {
        return serde_json::to_string(&ProjectBuildResponse {
            ok: false,
            loaded_files: out.loaded_files,
            token_count: out.graph.len(),
            active_contexts: out.active_contexts,
            files: Vec::new(),
            diagnostics: out.diagnostics,
        })
        .unwrap_or_default();
    }

    let vfs = parse_string_map(files_json).unwrap_or_default();
    let mut generated = Vec::new();
    let mut diagnostics = out.diagnostics;

    for target in out.config.targets.values() {
        let ctx = GenerateContext {
            graph: &out.graph,
            resolved: &out.resolved,
            target,
        };
        generate_virtual_target(
            &ctx,
            &out.config,
            &vfs,
            &out.active_contexts,
            &mut generated,
            &mut diagnostics,
        );
    }

    let ok = !diagnostics.iter().any(|d| d.severity == Severity::Error);
    serde_json::to_string(&ProjectBuildResponse {
        ok,
        loaded_files: out.loaded_files,
        token_count: out.graph.len(),
        active_contexts: out.active_contexts,
        files: generated,
        diagnostics,
    })
    .unwrap_or_default()
}

fn generate_virtual_target(
    ctx: &GenerateContext<'_>,
    config: &Config,
    vfs: &BTreeMap<String, String>,
    active_contexts: &BTreeMap<String, String>,
    generated: &mut Vec<ProjectBuildFile>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let files_res = match ctx.target.plugin.as_str() {
        "css" => {
            if ctx.target.contexts
                && let Some(resolver_rel) = &config.project.resolver
                && let Some(resolver_str) = lookup_vfs(vfs, &resolver_rel.to_string_lossy())
            {
                Ok(build_multi_context_css_vfs(
                    ctx,
                    resolver_str,
                    vfs,
                    active_contexts,
                    config.validation.strict,
                ))
            } else {
                CssGenerator.generate(ctx)
            }
        }
        "json" => JsonGenerator.generate(ctx),
        "typescript" => TypeScriptGenerator.generate(ctx),
        "tailwind" | "tailwindcss" => TailwindGenerator.generate(ctx),
        "swift" | "swiftui" => SwiftGenerator.generate(ctx),
        "kotlin" | "compose" => KotlinGenerator.generate(ctx),
        "docs" | "documentation" | "html" => DocsGenerator.generate(ctx),
        "react-native" | "react-native-stylesheet" => {
            if ctx.target.contexts
                && let Some(resolver_rel) = &config.project.resolver
                && let Some(resolver_str) = lookup_vfs(vfs, &resolver_rel.to_string_lossy())
            {
                Ok(build_multi_context_rn_vfs(
                    ctx,
                    resolver_str,
                    vfs,
                    active_contexts,
                    config.validation.strict,
                ))
            } else {
                ReactNativeGenerator.generate(ctx)
            }
        }
        other => {
            diagnostics.push(Diagnostic::error(
                DiagnosticCode::InvalidResolver,
                format!("unknown target plugin '{other}'"),
            ));
            return;
        }
    };

    match files_res {
        Ok(files) => {
            for f in files {
                generated.push(ProjectBuildFile {
                    path: f.path.to_string_lossy().into_owned(),
                    contents: f.contents,
                });
            }
        }
        Err(err) => diagnostics.push(Diagnostic::error(
            DiagnosticCode::InvalidResolver,
            err.to_string(),
        )),
    }
}

fn build_multi_context_css_vfs(
    base_ctx: &GenerateContext<'_>,
    resolver_str: &str,
    vfs: &BTreeMap<String, String>,
    base_contexts: &BTreeMap<String, String>,
    strict: bool,
) -> Vec<GeneratedFile> {
    let Ok(mut base_files) = CssGenerator.generate(base_ctx) else {
        return Vec::new();
    };
    let Ok(doc) = ResolverDocument::parse_str(resolver_str) else {
        return base_files;
    };
    let Some(file) = base_files.first_mut() else {
        return base_files;
    };

    let base_entries = render_css_map(base_ctx);
    for (mod_name, modifier) in doc.modifiers_in_order() {
        let active_default = base_contexts
            .get(&mod_name)
            .or(modifier.default.as_ref())
            .cloned();

        for ctx_name in modifier.contexts.keys() {
            if active_default.as_deref() == Some(ctx_name.as_str()) {
                continue;
            }
            let mut override_inputs = base_contexts.clone();
            override_inputs.insert(mod_name.clone(), ctx_name.clone());
            let run = resolve_document_in_memory(resolver_str, vfs, &override_inputs, strict);
            if run
                .diagnostics
                .iter()
                .any(|d| d.severity == Severity::Error)
            {
                continue;
            }

            let override_ctx = GenerateContext {
                graph: &run.graph,
                resolved: &run.resolution.tokens,
                target: base_ctx.target,
            };
            let override_entries = render_css_map(&override_ctx);
            let diffs: Vec<(&String, &String)> = override_entries
                .iter()
                .filter(|(k, v)| base_entries.get(*k) != Some(*v))
                .collect();

            if !diffs.is_empty() {
                let _ = writeln!(file.contents, "\n[data-{mod_name}=\"{ctx_name}\"] {{");
                for (var_name, css_val) in diffs {
                    let _ = writeln!(file.contents, "  {var_name}: {css_val};");
                }
                file.contents.push_str("}\n");
            }
        }
    }

    base_files
}

fn render_css_map(ctx: &GenerateContext<'_>) -> BTreeMap<String, String> {
    // Parse generated `:root` block entries directly from CssGenerator for exact parity.
    let mut map = BTreeMap::new();
    if let Ok(files) = CssGenerator.generate(ctx)
        && let Some(first) = files.first()
    {
        for line in first.contents.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with("--")
                && let Some((k, rest)) = trimmed.split_once(':')
            {
                let val = rest.trim().trim_end_matches(';').to_owned();
                map.insert(k.trim().to_owned(), val);
            }
        }
    }
    map
}

fn build_multi_context_rn_vfs(
    base_ctx: &GenerateContext<'_>,
    resolver_str: &str,
    vfs: &BTreeMap<String, String>,
    base_contexts: &BTreeMap<String, String>,
    strict: bool,
) -> Vec<GeneratedFile> {
    let Ok(doc) = ResolverDocument::parse_str(resolver_str) else {
        return ReactNativeGenerator.generate(base_ctx).unwrap_or_default();
    };
    let modifiers = doc.modifiers_in_order();
    let Some((primary_mod_name, primary_mod)) = modifiers.first() else {
        return ReactNativeGenerator.generate(base_ctx).unwrap_or_default();
    };

    let default_name = base_contexts
        .get(primary_mod_name)
        .or(primary_mod.default.as_ref())
        .or_else(|| primary_mod.contexts.keys().next())
        .cloned()
        .unwrap_or_else(|| "default".to_owned());

    let mut themes = BTreeMap::new();
    for ctx_name in primary_mod.contexts.keys() {
        let mut inputs = base_contexts.clone();
        inputs.insert(primary_mod_name.clone(), ctx_name.clone());
        let run = resolve_document_in_memory(resolver_str, vfs, &inputs, strict);
        if !run
            .diagnostics
            .iter()
            .any(|d| d.severity == Severity::Error)
        {
            themes.insert(ctx_name.clone(), run.resolution.tokens);
        }
    }

    if themes.is_empty() {
        return ReactNativeGenerator.generate(base_ctx).unwrap_or_default();
    }

    let contents = react_native::render_multi_context(&default_name, base_ctx.resolved, &themes);
    vec![GeneratedFile {
        path: base_ctx.target.output.clone(),
        contents,
    }]
}

/// Inspects a single token's resolved value, alias chain, and dependency impact in a virtual project.
#[must_use]
pub fn inspect_project_token_json(
    manifest_toml: &str,
    files_json: &str,
    token_path: &str,
    contexts_json: &str,
) -> String {
    let out = match evaluate_virtual_project(manifest_toml, files_json, contexts_json) {
        Ok(o) => o,
        Err(msg) => {
            return serde_json::to_string(&ProjectInspectResponse {
                ok: false,
                path: None,
                active_contexts: BTreeMap::new(),
                resolved: None,
                direct_dependencies: Vec::new(),
                transitive_dependents: Vec::new(),
                error: Some(msg),
            })
            .unwrap_or_default();
        }
    };

    let path = match TokenPath::parse(token_path) {
        Ok(p) => p,
        Err(err) => {
            return serde_json::to_string(&ProjectInspectResponse {
                ok: false,
                path: None,
                active_contexts: out.active_contexts,
                resolved: None,
                direct_dependencies: Vec::new(),
                transitive_dependents: Vec::new(),
                error: Some(err.to_string()),
            })
            .unwrap_or_default();
        }
    };

    if out.graph.get(&path).is_none() {
        return serde_json::to_string(&ProjectInspectResponse {
            ok: false,
            path: Some(path.clone()),
            active_contexts: out.active_contexts,
            resolved: None,
            direct_dependencies: Vec::new(),
            transitive_dependents: Vec::new(),
            error: Some(format!("token '{path}' not found")),
        })
        .unwrap_or_default();
    }

    let direct_dependencies: Vec<TokenPath> = out
        .graph
        .dependencies_of(&path)
        .map_or_default(|s| s.iter().cloned().collect());
    let transitive_dependents: Vec<TokenPath> =
        out.graph.transitive_dependents(&path).into_iter().collect();

    serde_json::to_string(&ProjectInspectResponse {
        ok: true,
        resolved: out.resolved.get(&path).cloned(),
        path: Some(path),
        active_contexts: out.active_contexts,
        direct_dependencies,
        transitive_dependents,
        error: None,
    })
    .unwrap_or_default()
}

/// Runs DTCG validation plus built-in Kento policy lints against a virtual project.
#[must_use]
pub fn lint_project_json(manifest_toml: &str, files_json: &str, contexts_json: &str) -> String {
    let out = match evaluate_virtual_project(manifest_toml, files_json, contexts_json) {
        Ok(o) => o,
        Err(msg) => {
            return serde_json::to_string(&ProjectLintResponse {
                ok: false,
                errors: 1,
                warnings: 0,
                infos: 0,
                diagnostics: vec![Diagnostic::error(DiagnosticCode::InvalidResolver, msg)],
            })
            .unwrap_or_default();
        }
    };

    let mut all = out.diagnostics;
    all.extend(run_default_lints(&out.graph, &out.resolved));

    let errors = all.iter().filter(|d| d.severity == Severity::Error).count();
    let warnings = all
        .iter()
        .filter(|d| d.severity == Severity::Warning)
        .count();
    let infos = all.iter().filter(|d| d.severity == Severity::Info).count();

    serde_json::to_string(&ProjectLintResponse {
        ok: errors == 0,
        errors,
        warnings,
        infos,
        diagnostics: all,
    })
    .unwrap_or_default()
}

/// Computes a semantic diff + `SemVer` bump between two virtual projects.
#[must_use]
pub fn diff_projects_json(
    base_manifest_toml: &str,
    base_files_json: &str,
    head_manifest_toml: &str,
    head_files_json: &str,
    base_contexts_json: &str,
    head_contexts_json: &str,
) -> String {
    let base =
        match evaluate_virtual_project(base_manifest_toml, base_files_json, base_contexts_json) {
            Ok(o) => o,
            Err(msg) => {
                return serde_json::to_string(&ProjectDiffResponse {
                    ok: false,
                    diff: None,
                    diagnostics: vec![Diagnostic::error(DiagnosticCode::InvalidResolver, msg)],
                })
                .unwrap_or_default();
            }
        };
    let head =
        match evaluate_virtual_project(head_manifest_toml, head_files_json, head_contexts_json) {
            Ok(o) => o,
            Err(msg) => {
                return serde_json::to_string(&ProjectDiffResponse {
                    ok: false,
                    diff: None,
                    diagnostics: vec![Diagnostic::error(DiagnosticCode::InvalidResolver, msg)],
                })
                .unwrap_or_default();
            }
        };

    let mut diagnostics = base.diagnostics;
    diagnostics.extend(head.diagnostics);
    if diagnostics.iter().any(|d| d.severity == Severity::Error) {
        return serde_json::to_string(&ProjectDiffResponse {
            ok: false,
            diff: None,
            diagnostics,
        })
        .unwrap_or_default();
    }

    let diff = diff_snapshots(&base.graph, &base.resolved, &head.resolved);
    // Keep unused import check happy when TokenValue is referenced below if needed.
    let _ = TokenValue::Raw(Value::Null);
    serde_json::to_string(&ProjectDiffResponse {
        ok: true,
        diff: Some(diff),
        diagnostics,
    })
    .unwrap_or_default()
}
