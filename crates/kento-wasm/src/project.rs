//! In-memory multi-file project evaluation for WebAssembly, browsers, Figma plugins,
//! and the zero-Rust `@tamesystems/kento` Node CLI.

use kento_compiler::{
    CssGenerator, DeprecatedReferenceValidator, DocsGenerator, FigmaGenerator, JsonGenerator,
    KotlinGenerator, ReactNativeGenerator, SwiftGenerator, TailwindGenerator, TestCaseResult,
    TestReport, TypeScriptGenerator, diff_snapshots, export_figma_variables, react_native,
    run_default_lints,
};
use kento_core::{
    Config, Diagnostic, DiagnosticCode, Severity, TokenDeprecation, TokenGraph, TokenPath,
    TokenValue, TypedValue,
};
use kento_parser::{merge_token_documents, parse_value_into};
use kento_plugin::{GenerateContext, GeneratedFile, Generator, Validator};
use kento_resolver::{
    ResolutionResult, ResolvedToken, ResolverDocument, resolve_document_in_memory, resolve_graph,
};
use serde::Serialize;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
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
        "figma" | "figma-variables" => {
            if ctx.target.contexts
                && let Some(resolver_rel) = &config.project.resolver
                && let Some(resolver_str) = lookup_vfs(vfs, &resolver_rel.to_string_lossy())
            {
                Ok(build_multi_context_figma_vfs(
                    ctx,
                    resolver_str,
                    vfs,
                    active_contexts,
                    config.validation.strict,
                ))
            } else {
                FigmaGenerator.generate(ctx)
            }
        }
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

fn build_multi_context_figma_vfs(
    base_ctx: &GenerateContext<'_>,
    resolver_str: &str,
    vfs: &BTreeMap<String, String>,
    base_contexts: &BTreeMap<String, String>,
    strict: bool,
) -> Vec<GeneratedFile> {
    let Ok(doc) = ResolverDocument::parse_str(resolver_str) else {
        return FigmaGenerator.generate(base_ctx).unwrap_or_default();
    };
    let modifiers = doc.modifiers_in_order();
    let Some((primary_mod_name, primary_mod)) = modifiers.first() else {
        return FigmaGenerator.generate(base_ctx).unwrap_or_default();
    };
    let default_name = base_contexts
        .get(primary_mod_name)
        .or(primary_mod.default.as_ref())
        .or_else(|| primary_mod.contexts.keys().next())
        .cloned()
        .unwrap_or_else(|| "default".to_owned());

    let mut modes = BTreeMap::new();
    for ctx_name in primary_mod.contexts.keys() {
        let mut inputs = base_contexts.clone();
        inputs.insert(primary_mod_name.clone(), ctx_name.clone());
        let run = resolve_document_in_memory(resolver_str, vfs, &inputs, strict);
        if !run
            .diagnostics
            .iter()
            .any(|d| d.severity == Severity::Error)
        {
            modes.insert(ctx_name.clone(), run.resolution.tokens);
        }
    }
    if modes.is_empty() {
        return FigmaGenerator.generate(base_ctx).unwrap_or_default();
    }
    let payload = export_figma_variables(
        base_ctx.graph,
        &default_name,
        &modes,
        base_ctx.target.preserve_references,
    );
    let contents = serde_json::to_string_pretty(&payload).unwrap_or_else(|_| "{}".to_owned());
    vec![GeneratedFile {
        path: base_ctx.target.output.clone(),
        contents: format!("{contents}\n"),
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

#[derive(Serialize)]
struct ProjectTestResponse {
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    report: Option<TestReport>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

/// Runs declarative `[tests]` assertions against an in-memory multi-file Kento project.
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn test_project_json(manifest_toml: &str, files_json: &str, contexts_json: &str) -> String {
    let config: Config = match toml::from_str(manifest_toml) {
        Ok(c) => c,
        Err(err) => {
            return serde_json::to_string(&ProjectTestResponse {
                ok: false,
                report: None,
                error: Some(format!("failed to parse kento.toml: {err}")),
            })
            .unwrap_or_default();
        }
    };
    let vfs = match parse_string_map(files_json) {
        Ok(v) => v,
        Err(err) => {
            return serde_json::to_string(&ProjectTestResponse {
                ok: false,
                report: None,
                error: Some(err),
            })
            .unwrap_or_default();
        }
    };
    let explicit_contexts = match parse_string_map(contexts_json) {
        Ok(c) => c,
        Err(err) => {
            return serde_json::to_string(&ProjectTestResponse {
                ok: false,
                report: None,
                error: Some(err),
            })
            .unwrap_or_default();
        }
    };

    let context_matrix = discover_vfs_test_contexts(&config, &vfs, &explicit_contexts);
    let mut snapshots = Vec::new();
    let mut cases = Vec::new();
    let mut passed = 0usize;
    let mut failed = 0usize;

    let mut push_case = |case: TestCaseResult| {
        if case.passed {
            passed += 1;
        } else {
            failed += 1;
        }
        cases.push(case);
    };

    for ctx_map in context_matrix {
        let label = format_ctx_label(&ctx_map);
        let ctx_str = serde_json::to_string(&ctx_map).unwrap_or_else(|_| "{}".to_owned());
        let out = match evaluate_virtual_project(manifest_toml, files_json, &ctx_str) {
            Ok(o) => o,
            Err(err) => {
                return serde_json::to_string(&ProjectTestResponse {
                    ok: false,
                    report: None,
                    error: Some(err),
                })
                .unwrap_or_default();
            }
        };
        let err_count = out
            .diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .count();
        push_case(TestCaseResult {
            name: format!("resolve ({label})"),
            kind: "resolution".to_owned(),
            context: label.clone(),
            passed: err_count == 0,
            message: if err_count == 0 {
                format!("resolved {} token(s) with 0 errors", out.resolved.len())
            } else {
                format!("{err_count} error(s)")
            },
        });
        snapshots.push((label, ctx_map, out));
    }

    if config.tests.all_contexts && snapshots.len() > 1 {
        let base_label = snapshots[0].0.clone();
        let base_keys: BTreeSet<&TokenPath> = snapshots[0].2.resolved.keys().collect();
        for (label, _, snap) in &snapshots[1..] {
            let cur_keys: BTreeSet<&TokenPath> = snap.resolved.keys().collect();
            let missing: Vec<String> = base_keys
                .difference(&cur_keys)
                .map(ToString::to_string)
                .collect();
            let ok = missing.is_empty();
            push_case(TestCaseResult {
                name: format!("context parity ({label} vs {base_label})"),
                kind: "context_parity".to_owned(),
                context: label.clone(),
                passed: ok,
                message: if ok {
                    format!(
                        "all {} baseline token(s) present in {label}",
                        base_keys.len()
                    )
                } else {
                    format!("missing {} token(s): {}", missing.len(), missing.join(", "))
                },
            });
        }
    }

    for (label, ctx_map, snap) in &snapshots {
        for contrast in &config.tests.contrast {
            if !contrast.contexts.is_empty()
                && !contrast.contexts.iter().any(|entry| {
                    entry
                        .split_once('=')
                        .is_some_and(|(k, v)| ctx_map.get(k.trim()).is_some_and(|x| x == v.trim()))
                })
            {
                continue;
            }
            push_case(eval_vfs_contrast(contrast, label, snap));
        }

        for req in &config.tests.require {
            push_case(eval_vfs_required(req, label, snap));
        }

        if config.tests.no_deprecated_refs {
            let diags = DeprecatedReferenceValidator.validate(&snap.graph, &snap.resolved);
            let ok = diags.is_empty();
            push_case(TestCaseResult {
                name: format!("no deprecated references ({label})"),
                kind: "no_deprecated_refs".to_owned(),
                context: label.clone(),
                passed: ok,
                message: if ok {
                    "no active token references a deprecated token".to_owned()
                } else {
                    format!("{} deprecated reference(s)", diags.len())
                },
            });
        }
    }

    let report = TestReport {
        passed,
        failed,
        cases,
    };
    serde_json::to_string(&ProjectTestResponse {
        ok: report.all_passed(),
        report: Some(report),
        error: None,
    })
    .unwrap_or_default()
}

fn discover_vfs_test_contexts(
    config: &Config,
    vfs: &BTreeMap<String, String>,
    explicit: &BTreeMap<String, String>,
) -> Vec<BTreeMap<String, String>> {
    if !explicit.is_empty() || !config.tests.all_contexts {
        return vec![explicit.clone()];
    }
    let Some(resolver_rel) = &config.project.resolver else {
        return vec![BTreeMap::new()];
    };
    let Some(resolver_str) = lookup_vfs(vfs, &resolver_rel.to_string_lossy()) else {
        return vec![BTreeMap::new()];
    };
    let Ok(doc) = ResolverDocument::parse_str(resolver_str) else {
        return vec![BTreeMap::new()];
    };
    let modifiers = doc.modifiers_in_order();
    if modifiers.is_empty() {
        return vec![BTreeMap::new()];
    }
    let mut combos = vec![BTreeMap::new()];
    for (mod_name, modifier) in modifiers {
        let mut ordered = Vec::new();
        if let Some(def) = &modifier.default
            && modifier.contexts.contains_key(def)
        {
            ordered.push(def.clone());
        }
        for key in modifier.contexts.keys() {
            if !ordered.contains(key) {
                ordered.push(key.clone());
            }
        }
        let mut next = Vec::with_capacity(combos.len() * ordered.len().max(1));
        for existing in &combos {
            for val in &ordered {
                let mut cloned = existing.clone();
                cloned.insert(mod_name.clone(), val.clone());
                next.push(cloned);
            }
        }
        combos = next;
    }
    combos
}

fn format_ctx_label(ctx: &BTreeMap<String, String>) -> String {
    if ctx.is_empty() {
        "default".to_owned()
    } else {
        ctx.iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join(",")
    }
}

fn eval_vfs_contrast(
    assertion: &kento_core::ContrastAssertion,
    label: &str,
    snap: &VirtualProjectOutput,
) -> TestCaseResult {
    let base = assertion
        .name
        .clone()
        .unwrap_or_else(|| format!("{} on {}", assertion.foreground, assertion.background));
    let name = format!("{base} ({label})");
    let (Ok(fg_p), Ok(bg_p)) = (
        TokenPath::parse(&assertion.foreground),
        TokenPath::parse(&assertion.background),
    ) else {
        return TestCaseResult {
            name,
            kind: "contrast".to_owned(),
            context: label.to_owned(),
            passed: false,
            message: "invalid token path".to_owned(),
        };
    };
    let (Some(fg), Some(bg)) = (snap.resolved.get(&fg_p), snap.resolved.get(&bg_p)) else {
        return TestCaseResult {
            name,
            kind: "contrast".to_owned(),
            context: label.to_owned(),
            passed: false,
            message: "foreground or background token not found".to_owned(),
        };
    };
    let (Some(TypedValue::Color(fc)), Some(TypedValue::Color(bc))) = (&fg.typed, &bg.typed) else {
        return TestCaseResult {
            name,
            kind: "contrast".to_owned(),
            context: label.to_owned(),
            passed: false,
            message: "tokens must resolve to colors".to_owned(),
        };
    };
    match fc.contrast_ratio(bc) {
        Ok(ratio) => TestCaseResult {
            name,
            kind: "contrast".to_owned(),
            context: label.to_owned(),
            passed: ratio >= assertion.min_ratio,
            message: format!(
                "{ratio:.2}:1 {} {:.2}:1 ({} vs {})",
                if ratio >= assertion.min_ratio {
                    ">="
                } else {
                    "< required"
                },
                assertion.min_ratio,
                fc.to_css(),
                bc.to_css()
            ),
        },
        Err(err) => TestCaseResult {
            name,
            kind: "contrast".to_owned(),
            context: label.to_owned(),
            passed: false,
            message: err.to_string(),
        },
    }
}

fn eval_vfs_required(
    assertion: &kento_core::TokenAssertion,
    label: &str,
    snap: &VirtualProjectOutput,
) -> TestCaseResult {
    let base = assertion
        .name
        .clone()
        .unwrap_or_else(|| format!("require {}", assertion.path));
    let name = format!("{base} ({label})");
    let Ok(path) = TokenPath::parse(&assertion.path) else {
        return TestCaseResult {
            name,
            kind: "require".to_owned(),
            context: label.to_owned(),
            passed: false,
            message: format!("invalid token path '{}'", assertion.path),
        };
    };
    let Some(tok) = snap.resolved.get(&path) else {
        return TestCaseResult {
            name,
            kind: "require".to_owned(),
            context: label.to_owned(),
            passed: false,
            message: format!("required token '{}' is missing", assertion.path),
        };
    };
    if let Some(expected) = &assertion.token_type {
        let actual = tok
            .token_type
            .as_ref()
            .map_or("untyped", kento_core::TokenType::as_dtcg_str);
        if actual != expected {
            return TestCaseResult {
                name,
                kind: "require".to_owned(),
                context: label.to_owned(),
                passed: false,
                message: format!("expected type '{expected}', found '{actual}'"),
            };
        }
    }
    if assertion.not_deprecated
        && matches!(
            tok.deprecated,
            Some(TokenDeprecation::Flag(true) | TokenDeprecation::Reason(_))
        )
    {
        return TestCaseResult {
            name,
            kind: "require".to_owned(),
            context: label.to_owned(),
            passed: false,
            message: format!("token '{}' is deprecated", assertion.path),
        };
    }
    TestCaseResult {
        name,
        kind: "require".to_owned(),
        context: label.to_owned(),
        passed: true,
        message: format!(
            "present (type: {})",
            tok.token_type
                .as_ref()
                .map_or("untyped", kento_core::TokenType::as_dtcg_str)
        ),
    }
}
