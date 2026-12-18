//! In-memory multi-file project evaluation for WebAssembly, browsers, Figma plugins,
//! and the zero-Rust `@tamesystems/kento` Node CLI.
//!
//! All multi-axis target compilation, declarative tests, CI drift checks, and codebase
//! auditing delegate directly to `kento-compiler` so native CLI and WASM share 100% of
//! the exact same semantics.

use kento_compiler::{
    AuditBaseline, AuditManifest, AuditOptions, AuditReport, BuildCheckReport, CheckOutput,
    CompileError, TestReport, audit_sources, build_audit_manifest_with_resolver,
    check_outputs_in_memory, diff_snapshots, generate_targets_with_resolver,
    run_configured_lint_rules, run_default_lints, run_project_tests_with_resolver,
};
use kento_core::{Config, Diagnostic, DiagnosticCode, Severity, TokenGraph, TokenPath, TokenValue};
use kento_parser::{merge_token_documents, parse_value_into};
use kento_resolver::{
    ResolutionResult, ResolvedToken, ResolverDocument, ResolverRunOutput,
    resolve_document_in_memory, resolve_graph,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

struct VirtualProjectOutput {
    config: Config,
    check: CheckOutput,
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
struct ProjectCheckBuildResponse {
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    report: Option<BuildCheckReport>,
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

#[derive(Serialize)]
struct ProjectTestResponse {
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    report: Option<TestReport>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

#[derive(Serialize)]
struct ProjectAuditManifestResponse {
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    manifest: Option<AuditManifest>,
    diagnostics: Vec<Diagnostic>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

#[derive(Deserialize, Default)]
struct AuditRequestOptions {
    #[serde(default)]
    contexts: BTreeMap<String, String>,
    #[serde(default)]
    report_unused: bool,
    #[serde(default)]
    baseline: Option<AuditBaseline>,
}

#[derive(Serialize)]
struct ProjectAuditResponse {
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    report: Option<AuditReport>,
    #[serde(skip_serializing_if = "Option::is_none")]
    manifest: Option<AuditManifest>,
    diagnostics: Vec<Diagnostic>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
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

fn load_vfs_resolver<'a>(
    config: &Config,
    vfs: &'a BTreeMap<String, String>,
) -> Option<(&'a str, ResolverDocument)> {
    let rel = config.project.resolver.as_ref()?;
    let raw = lookup_vfs(vfs, &rel.to_string_lossy())?;
    let doc = ResolverDocument::parse_str(raw).ok()?;
    Some((raw, doc))
}

fn evaluate_virtual_project_with_config(
    config: &Config,
    vfs: &BTreeMap<String, String>,
    contexts: &BTreeMap<String, String>,
) -> Result<CheckOutput, String> {
    if let Some(resolver_rel) = &config.project.resolver {
        let resolver_key = normalize_key(&resolver_rel.to_string_lossy());
        let Some(resolver_str) = lookup_vfs(vfs, &resolver_key) else {
            return Err(format!(
                "resolver file '{resolver_key}' not found in virtual files"
            ));
        };
        let run = resolve_document_in_memory(resolver_str, vfs, contexts, config.validation.strict);
        return Ok(CheckOutput {
            loaded_files: run.loaded_files,
            active_contexts: run.active_contexts,
            graph: run.graph,
            resolved: run.resolution.tokens,
            diagnostics: run.diagnostics,
            context_origins: run.context_origins,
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
        let Some(raw) = lookup_vfs(vfs, &key) else {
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
    if !config.validation.strict {
        for diag in &mut diagnostics {
            if diag.code == DiagnosticCode::UnknownType {
                diag.severity = Severity::Warning;
            }
        }
    }
    let ResolutionResult {
        tokens: resolved,
        diagnostics: res_diags,
    } = resolve_graph(&graph, config.validation.strict);
    diagnostics.extend(res_diags);

    Ok(CheckOutput {
        loaded_files: config.project.sources.len(),
        active_contexts: BTreeMap::new(),
        graph,
        resolved,
        diagnostics,
        context_origins: BTreeMap::new(),
    })
}

fn evaluate_virtual_project(
    manifest_toml: &str,
    files_json: &str,
    contexts_json: &str,
) -> Result<(VirtualProjectOutput, BTreeMap<String, String>), String> {
    let config: Config =
        toml::from_str(manifest_toml).map_err(|e| format!("failed to parse kento.toml: {e}"))?;
    let vfs = parse_string_map(files_json)?;
    let contexts = parse_string_map(contexts_json)?;
    let check = evaluate_virtual_project_with_config(&config, &vfs, &contexts)?;
    Ok((VirtualProjectOutput { config, check }, vfs))
}

/// Validates and resolves an entire Kento project (`kento.toml` + virtual files map).
#[must_use]
pub fn check_project_json(manifest_toml: &str, files_json: &str, contexts_json: &str) -> String {
    let (out, _) = match evaluate_virtual_project(manifest_toml, files_json, contexts_json) {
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

    let errors = out.check.error_count();
    let warnings = out.check.warning_count();

    serde_json::to_string(&ProjectCheckResponse {
        ok: errors == 0,
        loaded_files: out.check.loaded_files,
        token_count: out.check.graph.len(),
        resolved_count: out.check.resolved.len(),
        active_contexts: out.check.active_contexts,
        errors,
        warnings,
        diagnostics: out.check.diagnostics,
    })
    .unwrap_or_default()
}

/// Resolves an entire Kento project for a context map and returns all resolved tokens as JSON.
#[must_use]
pub fn resolve_project_json(manifest_toml: &str, files_json: &str, contexts_json: &str) -> String {
    let (out, _) = match evaluate_virtual_project(manifest_toml, files_json, contexts_json) {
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

    let ok = out.check.error_count() == 0;
    serde_json::to_string(&ProjectResolveResponse {
        ok,
        spec: out.config.project.spec,
        active_contexts: out.check.active_contexts,
        tokens: out.check.resolved,
        diagnostics: out.check.diagnostics,
    })
    .unwrap_or_default()
}

/// Compiles all targets configured in `kento.toml` entirely in memory via the unified
/// [`generate_targets_with_resolver`] pipeline.
#[must_use]
pub fn build_project_json(manifest_toml: &str, files_json: &str, contexts_json: &str) -> String {
    build_project_with(manifest_toml, files_json, contexts_json, None)
}

/// The name of the target an export runs as; the one file it writes is `<name>.json`.
pub const EXPORT_TARGET: &str = "__kento_export";

/// Builds one interop document (`figma` or `tokens-studio`) for the project, as a target of
/// its own: the project's configured `[targets.*]` are replaced, not filtered out of the
/// manifest text, so none of them can run, fail, or be mistaken for the export. The document
/// is the response's only file and is checked like a build output: an export that would lose
/// tokens fails with the diagnostics.
#[must_use]
pub fn export_project_json(
    manifest_toml: &str,
    files_json: &str,
    contexts_json: &str,
    format: &str,
    root_key: Option<&str>,
) -> String {
    let refused = if format != "figma" && format != "tokens-studio" {
        Some(format!(
            "unsupported export format '{format}' (expected 'figma' or 'tokens-studio')"
        ))
    } else if root_key.is_some() && format != "tokens-studio" {
        Some("a root key applies to `tokens-studio` only".to_owned())
    } else {
        // Checked here so that a bad key is one clear error, before anything is built.
        root_key
            .map(kento_compiler::RootKey::new)
            .and_then(Result::err)
            .map(|err| err.to_string())
    };
    if let Some(message) = refused {
        return serde_json::to_string(&ProjectBuildResponse {
            ok: false,
            loaded_files: 0,
            token_count: 0,
            active_contexts: BTreeMap::new(),
            files: Vec::new(),
            diagnostics: vec![Diagnostic::error(DiagnosticCode::InvalidResolver, message)],
        })
        .unwrap_or_default();
    }
    build_project_with(
        manifest_toml,
        files_json,
        contexts_json,
        Some((format, root_key)),
    )
}

fn build_project_with(
    manifest_toml: &str,
    files_json: &str,
    contexts_json: &str,
    export: Option<(&str, Option<&str>)>,
) -> String {
    let evaluated =
        evaluate_virtual_project(manifest_toml, files_json, contexts_json).map(|(mut out, vfs)| {
            if let Some((format, root_key)) = export {
                out.config.targets = BTreeMap::from([(
                    EXPORT_TARGET.to_owned(),
                    kento_core::TargetConfig {
                        plugin: format.to_owned(),
                        output: std::path::PathBuf::from(format!("{EXPORT_TARGET}.json")),
                        contexts: true,
                        preserve_references: true,
                        root_key: root_key.map(ToOwned::to_owned),
                        ..kento_core::TargetConfig::default()
                    },
                )]);
            }
            (out, vfs)
        });
    let (out, vfs) = match evaluated {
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

    if out.check.error_count() > 0 {
        return serde_json::to_string(&ProjectBuildResponse {
            ok: false,
            loaded_files: out.check.loaded_files,
            token_count: out.check.graph.len(),
            active_contexts: out.check.active_contexts,
            files: Vec::new(),
            diagnostics: out.check.diagnostics,
        })
        .unwrap_or_default();
    }

    let resolver_pair = load_vfs_resolver(&out.config, &vfs);
    let resolver_doc = resolver_pair.as_ref().map(|(_, doc)| doc);
    let mut diagnostics = out.check.diagnostics.clone();

    let generated = match generate_targets_with_resolver(
        &out.config,
        &out.check,
        None,
        resolver_doc,
        |inputs| match &resolver_pair {
            Some((raw, _)) => {
                resolve_document_in_memory(raw, &vfs, inputs, out.config.validation.strict)
            }
            None => ResolverRunOutput::default(),
        },
    ) {
        Ok(files) => files
            .into_iter()
            .map(|f| ProjectBuildFile {
                path: f.path.to_string_lossy().into_owned(),
                contents: f.contents,
            })
            .collect(),
        Err(err) => {
            // An export has no `[targets.*]` table for a message to point at.
            let err = match err {
                CompileError::Collisions(report) if export.is_some() => {
                    CompileError::Collisions(report.for_standalone_export())
                }
                other => other,
            };
            diagnostics.push(Diagnostic::error(
                DiagnosticCode::InvalidResolver,
                err.to_string(),
            ));
            Vec::new()
        }
    };

    let ok = !diagnostics.iter().any(|d| d.severity == Severity::Error);
    serde_json::to_string(&ProjectBuildResponse {
        ok,
        loaded_files: out.check.loaded_files,
        token_count: out.check.graph.len(),
        active_contexts: out.check.active_contexts,
        files: generated,
        diagnostics,
    })
    .unwrap_or_default()
}

/// Compiles all targets in memory and compares against an existing output file map
/// (`path -> contents`) without mutating anything (`kento build --check` / `checkBuild`).
#[must_use]
pub fn check_build_project_json(
    manifest_toml: &str,
    files_json: &str,
    existing_outputs_json: &str,
    contexts_json: &str,
) -> String {
    let existing = match parse_string_map(existing_outputs_json) {
        Ok(m) => m,
        Err(msg) => {
            return serde_json::to_string(&ProjectCheckBuildResponse {
                ok: false,
                report: None,
                diagnostics: vec![Diagnostic::error(DiagnosticCode::InvalidResolver, msg)],
            })
            .unwrap_or_default();
        }
    };
    let (out, vfs) = match evaluate_virtual_project(manifest_toml, files_json, contexts_json) {
        Ok(o) => o,
        Err(msg) => {
            return serde_json::to_string(&ProjectCheckBuildResponse {
                ok: false,
                report: None,
                diagnostics: vec![Diagnostic::error(DiagnosticCode::InvalidResolver, msg)],
            })
            .unwrap_or_default();
        }
    };

    if out.check.error_count() > 0 {
        return serde_json::to_string(&ProjectCheckBuildResponse {
            ok: false,
            report: None,
            diagnostics: out.check.diagnostics,
        })
        .unwrap_or_default();
    }

    let resolver_pair = load_vfs_resolver(&out.config, &vfs);
    let resolver_doc = resolver_pair.as_ref().map(|(_, doc)| doc);
    let mut diagnostics = out.check.diagnostics.clone();

    match generate_targets_with_resolver(&out.config, &out.check, None, resolver_doc, |inputs| {
        match &resolver_pair {
            Some((raw, _)) => {
                resolve_document_in_memory(raw, &vfs, inputs, out.config.validation.strict)
            }
            None => ResolverRunOutput::default(),
        }
    }) {
        Ok(generated) => {
            let report = check_outputs_in_memory(&generated, &existing);
            let ok = report.ok;
            serde_json::to_string(&ProjectCheckBuildResponse {
                ok,
                report: Some(report),
                diagnostics,
            })
            .unwrap_or_default()
        }
        Err(err) => {
            diagnostics.push(Diagnostic::error(
                DiagnosticCode::InvalidResolver,
                err.to_string(),
            ));
            serde_json::to_string(&ProjectCheckBuildResponse {
                ok: false,
                report: None,
                diagnostics,
            })
            .unwrap_or_default()
        }
    }
}

/// Inspects a single token's resolved value, alias chain, and dependency impact in a virtual project.
#[must_use]
pub fn inspect_project_token_json(
    manifest_toml: &str,
    files_json: &str,
    token_path: &str,
    contexts_json: &str,
) -> String {
    let (out, _) = match evaluate_virtual_project(manifest_toml, files_json, contexts_json) {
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
                active_contexts: out.check.active_contexts,
                resolved: None,
                direct_dependencies: Vec::new(),
                transitive_dependents: Vec::new(),
                error: Some(err.to_string()),
            })
            .unwrap_or_default();
        }
    };

    if out.check.graph.get(&path).is_none() {
        return serde_json::to_string(&ProjectInspectResponse {
            ok: false,
            path: Some(path.clone()),
            active_contexts: out.check.active_contexts,
            resolved: None,
            direct_dependencies: Vec::new(),
            transitive_dependents: Vec::new(),
            error: Some(format!("token '{path}' not found")),
        })
        .unwrap_or_default();
    }

    let direct_dependencies: Vec<TokenPath> = out
        .check
        .graph
        .dependencies_of(&path)
        .map_or_default(|s| s.iter().cloned().collect());
    let transitive_dependents: Vec<TokenPath> = out
        .check
        .graph
        .transitive_dependents(&path)
        .into_iter()
        .collect();

    serde_json::to_string(&ProjectInspectResponse {
        ok: true,
        resolved: out.check.resolved.get(&path).cloned(),
        path: Some(path),
        active_contexts: out.check.active_contexts,
        direct_dependencies,
        transitive_dependents,
        error: None,
    })
    .unwrap_or_default()
}

/// Runs DTCG validation plus built-in Kento policy lints against a virtual project.
#[must_use]
pub fn lint_project_json(manifest_toml: &str, files_json: &str, contexts_json: &str) -> String {
    let (out, _) = match evaluate_virtual_project(manifest_toml, files_json, contexts_json) {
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

    let mut all = out.check.diagnostics;
    all.extend(run_default_lints(&out.check.graph, &out.check.resolved));
    all.extend(run_configured_lint_rules(
        &out.config.validation.rules,
        &out.check.graph,
        &out.check.resolved,
    ));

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
    let (base, _) =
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
    let (head, _) =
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

    let mut diagnostics = base.check.diagnostics;
    diagnostics.extend(head.check.diagnostics);
    if diagnostics.iter().any(|d| d.severity == Severity::Error) {
        return serde_json::to_string(&ProjectDiffResponse {
            ok: false,
            diff: None,
            diagnostics,
        })
        .unwrap_or_default();
    }

    let diff = diff_snapshots(
        &base.check.graph,
        &base.check.resolved,
        &head.check.resolved,
    );
    let _ = TokenValue::Raw(Value::Null);
    serde_json::to_string(&ProjectDiffResponse {
        ok: true,
        diff: Some(diff),
        diagnostics,
    })
    .unwrap_or_default()
}

/// Runs declarative `[tests]` assertions against an in-memory multi-file Kento project.
#[must_use]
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

    let resolver_pair = load_vfs_resolver(&config, &vfs);
    let resolver_doc = resolver_pair.as_ref().map(|(_, doc)| doc);

    match run_project_tests_with_resolver(&config, resolver_doc, &explicit_contexts, |ctx| {
        evaluate_virtual_project_with_config(&config, &vfs, ctx).map_err(CompileError::LoadManifest)
    }) {
        Ok(report) => serde_json::to_string(&ProjectTestResponse {
            ok: report.all_passed(),
            report: Some(report),
            error: None,
        })
        .unwrap_or_default(),
        Err(err) => serde_json::to_string(&ProjectTestResponse {
            ok: false,
            report: None,
            error: Some(err.to_string()),
        })
        .unwrap_or_default(),
    }
}

/// Builds and exports the resolved [`AuditManifest`] for a virtual Kento project (used by
/// `kento audit` and `@tamesystems/kento/lint`).
#[must_use]
pub fn export_audit_manifest_json(
    manifest_toml: &str,
    files_json: &str,
    contexts_json: &str,
) -> String {
    let (out, vfs) = match evaluate_virtual_project(manifest_toml, files_json, contexts_json) {
        Ok(o) => o,
        Err(msg) => {
            return serde_json::to_string(&ProjectAuditManifestResponse {
                ok: false,
                manifest: None,
                diagnostics: Vec::new(),
                error: Some(msg),
            })
            .unwrap_or_default();
        }
    };

    if out.check.error_count() > 0 {
        return serde_json::to_string(&ProjectAuditManifestResponse {
            ok: false,
            manifest: None,
            diagnostics: out.check.diagnostics,
            error: Some("project has token validation errors".to_owned()),
        })
        .unwrap_or_default();
    }

    let resolver_pair = load_vfs_resolver(&out.config, &vfs);
    let resolver_doc = resolver_pair.as_ref().map(|(_, doc)| doc);
    let manifest =
        match build_audit_manifest_with_resolver(&out.config, &out.check, resolver_doc, |inputs| {
            match &resolver_pair {
                Some((raw, _)) => {
                    resolve_document_in_memory(raw, &vfs, inputs, out.config.validation.strict)
                }
                None => ResolverRunOutput::default(),
            }
        }) {
            Ok(manifest) => manifest,
            Err(err) => {
                return serde_json::to_string(&ProjectAuditManifestResponse {
                    ok: false,
                    manifest: None,
                    diagnostics: out.check.diagnostics,
                    error: Some(err.to_string()),
                })
                .unwrap_or_default();
            }
        };

    serde_json::to_string(&ProjectAuditManifestResponse {
        ok: true,
        manifest: Some(manifest),
        diagnostics: out.check.diagnostics,
        error: None,
    })
    .unwrap_or_default()
}

/// Audits a virtual map of application source files (`relative_path -> contents`) against a
/// virtual Kento project (`kento.toml` + token JSON files).
#[must_use]
pub fn audit_project_json(
    manifest_toml: &str,
    files_json: &str,
    source_files_json: &str,
    options_json: &str,
) -> String {
    let opts: AuditRequestOptions = if options_json.trim().is_empty() {
        AuditRequestOptions::default()
    } else {
        match serde_json::from_str(options_json) {
            Ok(o) => o,
            Err(err) => {
                return serde_json::to_string(&ProjectAuditResponse {
                    ok: false,
                    report: None,
                    manifest: None,
                    diagnostics: Vec::new(),
                    error: Some(format!("invalid audit options JSON: {err}")),
                })
                .unwrap_or_default();
            }
        }
    };

    let sources = match parse_string_map(source_files_json) {
        Ok(s) => s,
        Err(err) => {
            return serde_json::to_string(&ProjectAuditResponse {
                ok: false,
                report: None,
                manifest: None,
                diagnostics: Vec::new(),
                error: Some(err),
            })
            .unwrap_or_default();
        }
    };

    let contexts_str = serde_json::to_string(&opts.contexts).unwrap_or_else(|_| "{}".to_owned());
    let (out, vfs) = match evaluate_virtual_project(manifest_toml, files_json, &contexts_str) {
        Ok(o) => o,
        Err(msg) => {
            return serde_json::to_string(&ProjectAuditResponse {
                ok: false,
                report: None,
                manifest: None,
                diagnostics: Vec::new(),
                error: Some(msg),
            })
            .unwrap_or_default();
        }
    };

    if out.check.error_count() > 0 {
        return serde_json::to_string(&ProjectAuditResponse {
            ok: false,
            report: None,
            manifest: None,
            diagnostics: out.check.diagnostics,
            error: Some("project has token validation errors".to_owned()),
        })
        .unwrap_or_default();
    }

    let resolver_pair = load_vfs_resolver(&out.config, &vfs);
    let resolver_doc = resolver_pair.as_ref().map(|(_, doc)| doc);
    let manifest =
        match build_audit_manifest_with_resolver(&out.config, &out.check, resolver_doc, |inputs| {
            match &resolver_pair {
                Some((raw, _)) => {
                    resolve_document_in_memory(raw, &vfs, inputs, out.config.validation.strict)
                }
                None => ResolverRunOutput::default(),
            }
        }) {
            Ok(manifest) => manifest,
            Err(err) => {
                return serde_json::to_string(&ProjectAuditResponse {
                    ok: false,
                    report: None,
                    manifest: None,
                    diagnostics: out.check.diagnostics,
                    error: Some(err.to_string()),
                })
                .unwrap_or_default();
            }
        };

    let report = audit_sources(
        &manifest,
        &sources,
        &AuditOptions {
            report_unused: opts.report_unused,
            baseline: opts.baseline,
        },
    );
    let ok = report.ok;

    serde_json::to_string(&ProjectAuditResponse {
        ok,
        report: Some(report),
        manifest: Some(manifest),
        diagnostics: out.check.diagnostics,
        error: None,
    })
    .unwrap_or_default()
}
