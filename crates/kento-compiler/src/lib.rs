//! End-to-end compilation pipeline, semantic diff, formatting, linting,
//! and built-in target generators.

pub mod android_xml;
pub mod css_in_js;
pub mod diff;
pub mod docs;
pub mod dtcg_bundle;
pub mod filter;
pub mod fix;
pub mod fluid;
pub mod flutter;
pub mod format;
pub mod import_css;
pub mod import_sd;
pub mod interop;
pub mod kotlin;
pub mod lint;
pub mod lit;
pub mod panda;
pub mod react_native;
pub mod report;
pub mod scss;
pub mod swift;
pub mod tailwind;
pub mod tailwind_v3;
pub mod test_runner;
pub mod typescript;
pub mod unocss;
pub mod watch;
pub mod xcassets;

pub use android_xml::{AndroidXmlGenerator, generate_multi_context_android_xml};
pub use css_in_js::{
    StylexGenerator, VanillaExtractGenerator, generate_multi_context_stylex,
    generate_multi_context_vanilla_extract,
};
pub use diff::{
    ChangeSeverity, DiffSummary, SemVerBump, SemanticDiff, TokenChange, TokenChangeKind,
    diff_snapshots,
};
pub use docs::{
    DocsGenerator, html_escape, render_html_catalog, render_multi_context_html_catalog,
};
pub use dtcg_bundle::{DtcgBundleGenerator, render_dtcg_bundle};
pub use filter::{
    filter_resolved, glob_match, matches_target_filters, split_by_top_level_group,
    split_output_path, transform_token_path_str,
};
pub use fix::{FixChange, FixDocumentResult, fix_dtcg_str};
pub use fluid::{FLUID_EXT_KEY, FORCED_COLORS_EXT_KEY, forced_color_for_token, format_fluid_clamp};
pub use flutter::{FlutterGenerator, render_multi_context_flutter};
pub use format::{canonicalize_json, format_dtcg_str};
pub use import_css::{CSS_SYSTEM_COLORS, canonical_system_color, import_css_variables};
pub use import_sd::import_style_dictionary;
pub use interop::{
    FigmaGenerator, ImportedProject, InteropError, TokensStudioGenerator, export_figma_variables,
    export_tokens_studio, import_figma_variables, import_tokens_studio, parse_legacy_hex_to_dtcg,
};
pub use kotlin::{KotlinGenerator, render_multi_context_kotlin};
pub use lint::{
    DeprecatedReferenceValidator, UnusedPrimitiveValidator, run_configured_lint_rules,
    run_default_lints, run_project_lints,
};
pub use lit::{LitGenerator, generate_multi_context_lit};
pub use panda::{PandaGenerator, generate_multi_context_panda};
pub use react_native::ReactNativeGenerator;
pub use report::{render_diff_markdown, render_lint_markdown, render_test_markdown};
pub use scss::{ScssGenerator, generate_multi_context_scss};
pub use swift::{SwiftGenerator, render_multi_context_swift};
pub use tailwind::TailwindGenerator;
pub use tailwind_v3::TailwindV3Generator;
pub use test_runner::{TestCaseResult, TestReport, evaluate_contrast_assertion, run_project_tests};
pub use typescript::TypeScriptGenerator;
pub use unocss::{UnoCssGenerator, render_unocss};
pub use watch::{WatchDiff, WatchEngine, collect_watch_paths, fnv1a_64, snapshot_files};
pub use xcassets::{XcassetsGenerator, generate_multi_context_xcassets};

use kento_core::{
    Config, Diagnostic, FontFamilyValue, Severity, StrokeStyleValue, TokenGraph, TokenPath,
    TokenValue, TypedValue,
};
use kento_parser::{merge_token_documents, parse_value_into};
use kento_plugin::{GenerateContext, GeneratedFile, Generator, PluginError};
use kento_resolver::{
    ResolutionResult, ResolvedToken, ResolverDocument, ResolverRunOutput, resolve_document_file,
    resolve_graph,
};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum CompileError {
    #[error("failed to read token source '{path}': {source}")]
    ReadSource {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("failed to load manifest '{0}'")]
    LoadManifest(String),
    #[error("project manifest must configure either 'project.resolver' or 'project.sources'")]
    NoSourcesConfigured,
    #[error("unknown target plugin '{0}'")]
    UnknownPlugin(String),
    #[error(transparent)]
    Plugin(#[from] PluginError),
    #[error("failed to write output '{path}': {source}")]
    WriteOutput {
        path: PathBuf,
        source: std::io::Error,
    },
}

/// Output of loading, parsing, resolving, and validating a Kento project.
pub struct CheckOutput {
    pub loaded_files: usize,
    pub active_contexts: BTreeMap<String, String>,
    pub graph: TokenGraph,
    pub resolved: BTreeMap<TokenPath, ResolvedToken>,
    pub diagnostics: Vec<Diagnostic>,
}

impl CheckOutput {
    #[must_use]
    pub fn error_count(&self) -> usize {
        self.diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .count()
    }

    #[must_use]
    pub fn warning_count(&self) -> usize {
        self.diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Warning)
            .count()
    }
}

/// Loads a token snapshot from a `kento.toml` manifest, a DTCG `.resolver.json` file,
/// or a standalone DTCG `.tokens.json` document.
pub fn load_snapshot(
    path: &Path,
    contexts: &BTreeMap<String, String>,
    strict: bool,
) -> Result<CheckOutput, CompileError> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");

    if path.is_dir() {
        let (config, base_dir) =
            Config::discover(path).map_err(|e| CompileError::LoadManifest(e.to_string()))?;
        return check_project(&config, &base_dir, contexts);
    }

    if ext == "toml" {
        let config = Config::load(path).map_err(|e| CompileError::LoadManifest(e.to_string()))?;
        let base_dir = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        return check_project(&config, base_dir, contexts);
    }

    if file_name.ends_with(".resolver.json") {
        let run = resolve_document_file(path, contexts, strict);
        return Ok(CheckOutput {
            loaded_files: run.loaded_files,
            active_contexts: run.active_contexts,
            graph: run.graph,
            resolved: run.resolution.tokens,
            diagnostics: run.diagnostics,
        });
    }

    let raw = std::fs::read_to_string(path).map_err(|source| CompileError::ReadSource {
        path: path.to_path_buf(),
        source,
    })?;
    let mut graph = TokenGraph::new();
    let mut diagnostics = Vec::new();
    match serde_json::from_str::<Value>(&raw) {
        Ok(mut val) => parse_value_into(&mut val, Some(path), &mut graph, &mut diagnostics),
        Err(err) => diagnostics.push(
            Diagnostic::error(
                kento_core::DiagnosticCode::InvalidJson,
                format!("invalid JSON document: {err}"),
            )
            .with_source(path),
        ),
    }

    if !strict {
        for diag in &mut diagnostics {
            if diag.code == kento_core::DiagnosticCode::UnknownType {
                diag.severity = Severity::Warning;
            }
        }
    }

    let ResolutionResult {
        tokens: resolved,
        diagnostics: resolve_diags,
    } = resolve_graph(&graph, strict);
    diagnostics.extend(resolve_diags);

    Ok(CheckOutput {
        loaded_files: 1,
        active_contexts: BTreeMap::new(),
        graph,
        resolved,
        diagnostics,
    })
}

/// Loads all configured token documents (via a DTCG 2025.10 `.resolver.json` or direct
/// `sources`), parses them into a graph, resolves aliases, and validates every token.
pub fn check_project(
    config: &Config,
    base_dir: &Path,
    contexts: &BTreeMap<String, String>,
) -> Result<CheckOutput, CompileError> {
    if let Some(resolver_rel) = &config.project.resolver {
        let resolver_path = base_dir.join(resolver_rel);
        let run = resolve_document_file(&resolver_path, contexts, config.validation.strict);
        return Ok(CheckOutput {
            loaded_files: run.loaded_files,
            active_contexts: run.active_contexts,
            graph: run.graph,
            resolved: run.resolution.tokens,
            diagnostics: run.diagnostics,
        });
    }

    if config.project.sources.is_empty() {
        return Err(CompileError::NoSourcesConfigured);
    }

    let mut graph = TokenGraph::new();
    let mut diagnostics = Vec::new();
    let mut merged = Value::Object(Map::new());
    let mut last_source = None;

    for rel_path in &config.project.sources {
        let full_path = base_dir.join(rel_path);
        let raw =
            std::fs::read_to_string(&full_path).map_err(|source| CompileError::ReadSource {
                path: full_path.clone(),
                source,
            })?;
        match serde_json::from_str::<Value>(&raw) {
            Ok(val) => merge_token_documents(&mut merged, &val),
            Err(err) => diagnostics.push(
                Diagnostic::error(
                    kento_core::DiagnosticCode::InvalidJson,
                    format!("invalid JSON document: {err}"),
                )
                .with_source(&full_path),
            ),
        }
        last_source = Some(full_path);
    }

    parse_value_into(
        &mut merged,
        last_source.as_deref(),
        &mut graph,
        &mut diagnostics,
    );

    if !config.validation.strict {
        for diag in &mut diagnostics {
            if diag.code == kento_core::DiagnosticCode::UnknownType {
                diag.severity = Severity::Warning;
            }
        }
    }

    let ResolutionResult {
        tokens: resolved,
        diagnostics: resolve_diags,
    } = resolve_graph(&graph, config.validation.strict);
    diagnostics.extend(resolve_diags);

    Ok(CheckOutput {
        loaded_files: config.project.sources.len(),
        active_contexts: BTreeMap::new(),
        graph,
        resolved,
        diagnostics,
    })
}

/// Discovers all JSON token/resolver files belonging to a project (used by `kento format`).
#[must_use]
pub fn discover_project_json_files(config: &Config, base_dir: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    if let Some(resolver_rel) = &config.project.resolver {
        let resolver_path = base_dir.join(resolver_rel);
        let resolver_base = resolver_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(base_dir);
        files.push(resolver_path.clone());
        if let Ok(doc) = ResolverDocument::load(&resolver_path) {
            files.extend(doc.referenced_files(resolver_base));
        }
    }
    for rel in &config.project.sources {
        let full = base_dir.join(rel);
        if !files.contains(&full) {
            files.push(full);
        }
    }
    files
}

/// Runs all configured target generators and returns the generated artifacts.
pub fn generate_targets(
    config: &Config,
    check: &CheckOutput,
    base_dir: &Path,
) -> Result<Vec<GeneratedFile>, CompileError> {
    let mut outputs = Vec::new();

    for target in config.targets.values() {
        let mut resolved_target = target.clone();
        resolved_target.output = base_dir.join(&target.output);

        let filtered = filter::filter_resolved(&check.resolved, &resolved_target);

        if resolved_target.split_by_group {
            let ext = fallback_ext_for_plugin(&resolved_target.plugin);
            for (group, group_tokens) in filter::split_by_top_level_group(&filtered) {
                let mut group_target = resolved_target.clone();
                group_target.output =
                    filter::split_output_path(&resolved_target.output, &group, ext);
                let ctx = GenerateContext {
                    graph: &check.graph,
                    resolved: &group_tokens,
                    target: &group_target,
                };
                outputs.extend(dispatch_target(config, check, base_dir, &ctx)?);
            }
        } else {
            let ctx = GenerateContext {
                graph: &check.graph,
                resolved: &filtered,
                target: &resolved_target,
            };
            outputs.extend(dispatch_target(config, check, base_dir, &ctx)?);
        }
    }

    Ok(outputs)
}

fn fallback_ext_for_plugin(plugin: &str) -> &'static str {
    match plugin {
        "css" | "tailwind" | "tailwindcss" => "css",
        "scss" | "sass" => "scss",
        "lit" | "css-sheet" | "constructable-css" => "js",
        "typescript"
        | "react-native"
        | "react-native-stylesheet"
        | "tailwind-v3"
        | "tailwindcss-v3"
        | "stylex"
        | "vanilla-extract"
        | "panda"
        | "pandacss"
        | "unocss"
        | "uno" => "ts",
        "flutter" | "dart" => "dart",
        "swift" | "swiftui" => "swift",
        "kotlin" | "compose" => "kt",
        "android-xml" | "xml" => "xml",
        "docs" | "documentation" | "html" => "html",
        _ => "json",
    }
}

#[allow(clippy::too_many_lines)]
fn dispatch_target(
    config: &Config,
    check: &CheckOutput,
    base_dir: &Path,
    ctx: &GenerateContext<'_>,
) -> Result<Vec<GeneratedFile>, CompileError> {
    let target = ctx.target;
    match target.plugin.as_str() {
        "css" | "tailwind" | "tailwindcss" => {
            if target.contexts
                && let Some((resolver_path, doc)) =
                    config.project.resolver.as_ref().and_then(|rel| {
                        let path = base_dir.join(rel);
                        ResolverDocument::load(&path).ok().map(|doc| (path, doc))
                    })
            {
                Ok(vec![generate_context_stylesheet(
                    ctx,
                    &doc,
                    &check.active_contexts,
                    |inputs| {
                        resolve_document_file(&resolver_path, inputs, config.validation.strict)
                    },
                )])
            } else if target.plugin == "css" {
                Ok(CssGenerator.generate(ctx)?)
            } else {
                Ok(TailwindGenerator.generate(ctx)?)
            }
        }
        "json" => Ok(JsonGenerator.generate(ctx)?),
        "typescript" => Ok(TypeScriptGenerator.generate(ctx)?),
        "tailwind-v3" | "tailwindcss-v3" => Ok(TailwindV3Generator.generate(ctx)?),
        "scss" | "sass" => {
            if target.contexts
                && let Some((resolver_path, doc)) = load_target_resolver(config, base_dir)
            {
                Ok(vec![generate_multi_context_scss(
                    ctx,
                    &doc,
                    &check.active_contexts,
                    |inputs| {
                        resolve_document_file(&resolver_path, inputs, config.validation.strict)
                    },
                )])
            } else {
                Ok(ScssGenerator.generate(ctx)?)
            }
        }
        "stylex" => {
            if target.contexts
                && let Some((resolver_path, doc)) = load_target_resolver(config, base_dir)
            {
                Ok(vec![generate_multi_context_stylex(
                    ctx,
                    &doc,
                    &check.active_contexts,
                    |inputs| {
                        resolve_document_file(&resolver_path, inputs, config.validation.strict)
                    },
                )?])
            } else {
                Ok(StylexGenerator.generate(ctx)?)
            }
        }
        "vanilla-extract" => {
            if target.contexts
                && let Some((resolver_path, doc)) = load_target_resolver(config, base_dir)
            {
                Ok(vec![generate_multi_context_vanilla_extract(
                    ctx,
                    &doc,
                    &check.active_contexts,
                    |inputs| {
                        resolve_document_file(&resolver_path, inputs, config.validation.strict)
                    },
                )?])
            } else {
                Ok(VanillaExtractGenerator.generate(ctx)?)
            }
        }
        "flutter" | "dart" => {
            if target.contexts
                && let Some(resolver_rel) = &config.project.resolver
            {
                let resolver_path = base_dir.join(resolver_rel);
                generate_multi_context_flutter_target(
                    ctx,
                    &resolver_path,
                    &check.active_contexts,
                    config.validation.strict,
                )
            } else {
                Ok(FlutterGenerator.generate(ctx)?)
            }
        }
        "android-xml" | "xml" => {
            if target.contexts
                && let Some((resolver_path, doc)) = load_target_resolver(config, base_dir)
            {
                Ok(generate_multi_context_android_xml(
                    ctx,
                    &doc,
                    &check.active_contexts,
                    |inputs| {
                        resolve_document_file(&resolver_path, inputs, config.validation.strict)
                    },
                ))
            } else {
                Ok(AndroidXmlGenerator.generate(ctx)?)
            }
        }
        "xcassets" | "ios-xcassets" => {
            if target.contexts
                && let Some((resolver_path, doc)) = load_target_resolver(config, base_dir)
            {
                Ok(generate_multi_context_xcassets(
                    ctx,
                    &doc,
                    &check.active_contexts,
                    |inputs| {
                        resolve_document_file(&resolver_path, inputs, config.validation.strict)
                    },
                ))
            } else {
                Ok(XcassetsGenerator.generate(ctx)?)
            }
        }
        "tokens-studio" => {
            if target.contexts
                && let Some(resolver_rel) = &config.project.resolver
            {
                let resolver_path = base_dir.join(resolver_rel);
                generate_multi_context_tokens_studio(
                    ctx,
                    &resolver_path,
                    &check.active_contexts,
                    config.validation.strict,
                )
            } else {
                Ok(TokensStudioGenerator.generate(ctx)?)
            }
        }
        "lit" | "css-sheet" | "constructable-css" => {
            if target.contexts
                && let Some((resolver_path, doc)) = load_target_resolver(config, base_dir)
            {
                Ok(vec![generate_multi_context_lit(
                    ctx,
                    &doc,
                    &check.active_contexts,
                    |inputs| {
                        resolve_document_file(&resolver_path, inputs, config.validation.strict)
                    },
                )])
            } else {
                Ok(LitGenerator.generate(ctx)?)
            }
        }
        "dtcg-bundle" | "dtcg" => Ok(DtcgBundleGenerator.generate(ctx)?),
        "panda" | "pandacss" => {
            if target.contexts
                && let Some((resolver_path, doc)) = load_target_resolver(config, base_dir)
            {
                Ok(vec![generate_multi_context_panda(
                    ctx,
                    &doc,
                    &check.active_contexts,
                    |inputs| {
                        resolve_document_file(&resolver_path, inputs, config.validation.strict)
                    },
                )])
            } else {
                Ok(PandaGenerator.generate(ctx)?)
            }
        }
        "unocss" | "uno" => Ok(UnoCssGenerator.generate(ctx)?),
        "swift" | "swiftui" => {
            if target.contexts
                && let Some(resolver_rel) = &config.project.resolver
            {
                let resolver_path = base_dir.join(resolver_rel);
                generate_multi_context_swift_target(
                    ctx,
                    &resolver_path,
                    &check.active_contexts,
                    config.validation.strict,
                )
            } else {
                Ok(SwiftGenerator.generate(ctx)?)
            }
        }
        "kotlin" | "compose" => {
            if target.contexts
                && let Some(resolver_rel) = &config.project.resolver
            {
                let resolver_path = base_dir.join(resolver_rel);
                generate_multi_context_kotlin_target(
                    ctx,
                    &resolver_path,
                    &check.active_contexts,
                    config.validation.strict,
                )
            } else {
                Ok(KotlinGenerator.generate(ctx)?)
            }
        }
        "docs" | "documentation" | "html" => {
            let project_name = if config.project.name.trim().is_empty() {
                "Design Tokens"
            } else {
                config.project.name.as_str()
            };
            if target.contexts
                && let Some(resolver_rel) = &config.project.resolver
            {
                let resolver_path = base_dir.join(resolver_rel);
                Ok(generate_multi_context_docs_target(
                    project_name,
                    ctx,
                    &resolver_path,
                    &check.active_contexts,
                    config.validation.strict,
                ))
            } else {
                let html = render_html_catalog(
                    project_name,
                    ctx.graph,
                    ctx.resolved,
                    &check.active_contexts,
                );
                let mut out_path = ctx.target.output.clone();
                if out_path.extension().is_none() {
                    out_path.push("index.html");
                }
                Ok(vec![GeneratedFile {
                    path: out_path,
                    contents: html,
                }])
            }
        }
        "figma" | "figma-variables" => {
            if target.contexts
                && let Some(resolver_rel) = &config.project.resolver
            {
                let resolver_path = base_dir.join(resolver_rel);
                generate_multi_context_figma(
                    ctx,
                    &resolver_path,
                    &check.active_contexts,
                    config.validation.strict,
                )
            } else {
                Ok(FigmaGenerator.generate(ctx)?)
            }
        }
        "react-native" | "react-native-stylesheet" => {
            if target.contexts
                && let Some(resolver_rel) = &config.project.resolver
            {
                let resolver_path = base_dir.join(resolver_rel);
                generate_multi_context_rn(
                    ctx,
                    &resolver_path,
                    &check.active_contexts,
                    config.validation.strict,
                )
            } else {
                Ok(ReactNativeGenerator.generate(ctx)?)
            }
        }
        other => generate_external_or_err(other, base_dir, ctx),
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn generate_external_or_err(
    plugin_spec: &str,
    base_dir: &Path,
    ctx: &GenerateContext<'_>,
) -> Result<Vec<GeneratedFile>, CompileError> {
    let (raw_path_spec, inline_sha256) = kento_plugin_wasm::split_plugin_checksum(plugin_spec);
    let wasm_rel = raw_path_spec.strip_prefix("wasm:").or_else(|| {
        if Path::new(raw_path_spec)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("wasm"))
        {
            Some(raw_path_spec)
        } else {
            None
        }
    });

    let Some(rel_path) = wasm_rel else {
        return Err(CompileError::UnknownPlugin(plugin_spec.to_owned()));
    };

    let full_path = if Path::new(rel_path).is_absolute() {
        PathBuf::from(rel_path)
    } else {
        base_dir.join(rel_path)
    };
    let expected_sha256 = ctx.target.sha256.as_deref().or(inline_sha256);
    let plugin = kento_plugin_wasm::WasmPlugin::from_file_verified(&full_path, expected_sha256)?;
    Ok(plugin.generate(ctx)?)
}

#[cfg(target_arch = "wasm32")]
fn generate_external_or_err(
    plugin_spec: &str,
    _base_dir: &Path,
    _ctx: &GenerateContext<'_>,
) -> Result<Vec<GeneratedFile>, CompileError> {
    Err(CompileError::UnknownPlugin(plugin_spec.to_owned()))
}

/// Generates CSS or Tailwind for a resolver project, including modifier overrides.
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn generate_context_stylesheet(
    base_ctx: &GenerateContext<'_>,
    doc: &ResolverDocument,
    base_contexts: &BTreeMap<String, String>,
    resolve: impl Fn(&BTreeMap<String, String>) -> ResolverRunOutput,
) -> GeneratedFile {
    if base_ctx.target.uniwind && base_ctx.target.plugin != "css" {
        return stylesheet_file(
            base_ctx,
            generate_uniwind_stylesheet(base_ctx, doc, base_contexts, resolve),
        );
    }

    if base_ctx.target.light_dark
        && base_ctx.target.plugin == "css"
        && let Some(ld_css) =
            try_generate_light_dark_stylesheet(base_ctx, doc, base_contexts, &resolve)
    {
        return stylesheet_file(base_ctx, ld_css);
    }

    let (mut contents, entries) = if base_ctx.target.plugin == "css" {
        (
            render_css(base_ctx),
            render_css_entries as fn(&GenerateContext<'_>) -> BTreeMap<String, String>,
        )
    } else {
        (
            tailwind::render_tailwind(base_ctx),
            tailwind::render_tailwind_entries
                as fn(&GenerateContext<'_>) -> BTreeMap<String, String>,
        )
    };
    let base_entries = entries(base_ctx);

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
            let run = resolve(&override_inputs);
            if run
                .diagnostics
                .iter()
                .any(|d| d.severity == Severity::Error)
            {
                continue;
            }

            let filtered_override =
                filter::filter_resolved(&run.resolution.tokens, base_ctx.target);
            let override_ctx = GenerateContext {
                graph: &run.graph,
                resolved: &filtered_override,
                target: base_ctx.target,
            };
            let override_entries = entries(&override_ctx);

            let diffs: Vec<(&String, &String)> = override_entries
                .iter()
                .filter(|(k, v)| base_entries.get(*k) != Some(*v))
                .collect();

            if !diffs.is_empty() {
                let selector = resolve_mode_selector(base_ctx.target, &mod_name, ctx_name);
                write_selector_block(&mut contents, &selector, &diffs);

                if base_ctx.target.gamut_fallbacks {
                    let wide_entries = collect_wide_gamut_entries(&override_ctx);
                    let wide_diffs: Vec<(String, String)> = wide_entries
                        .into_iter()
                        .filter(|(k, _)| diffs.iter().any(|(dk, _)| *dk == k))
                        .collect();
                    if !wide_diffs.is_empty() {
                        write_supports_wide_gamut_block(&mut contents, &selector, &wide_diffs);
                    }
                }
            }
        }
    }

    stylesheet_file(base_ctx, contents)
}

fn load_target_resolver(config: &Config, base_dir: &Path) -> Option<(PathBuf, ResolverDocument)> {
    config.project.resolver.as_ref().and_then(|rel| {
        let path = base_dir.join(rel);
        ResolverDocument::load(&path).ok().map(|doc| (path, doc))
    })
}

fn generate_multi_context_flutter_target(
    base_ctx: &GenerateContext<'_>,
    resolver_path: &Path,
    base_contexts: &BTreeMap<String, String>,
    strict: bool,
) -> Result<Vec<GeneratedFile>, CompileError> {
    let Ok(doc) = ResolverDocument::load(resolver_path) else {
        return Ok(FlutterGenerator.generate(base_ctx)?);
    };
    let modifiers = doc.modifiers_in_order();
    let Some((primary_mod_name, primary_mod)) = modifiers.first() else {
        return Ok(FlutterGenerator.generate(base_ctx)?);
    };

    let mut themes = BTreeMap::new();
    for ctx_name in primary_mod.contexts.keys() {
        let mut inputs = base_contexts.clone();
        inputs.insert(primary_mod_name.clone(), ctx_name.clone());
        let run = resolve_document_file(resolver_path, &inputs, strict);
        if !run
            .diagnostics
            .iter()
            .any(|d| d.severity == Severity::Error)
        {
            let filtered = filter::filter_resolved(&run.resolution.tokens, base_ctx.target);
            themes.insert(ctx_name.clone(), filtered);
        }
    }
    if themes.is_empty() {
        return Ok(FlutterGenerator.generate(base_ctx)?);
    }
    let contents =
        render_multi_context_flutter(base_ctx.resolved, &themes, base_ctx.target.rem_base);
    Ok(vec![GeneratedFile {
        path: base_ctx.target.output.clone(),
        contents,
    }])
}

fn generate_multi_context_swift_target(
    base_ctx: &GenerateContext<'_>,
    resolver_path: &Path,
    base_contexts: &BTreeMap<String, String>,
    strict: bool,
) -> Result<Vec<GeneratedFile>, CompileError> {
    let Ok(doc) = ResolverDocument::load(resolver_path) else {
        return Ok(SwiftGenerator.generate(base_ctx)?);
    };
    let modifiers = doc.modifiers_in_order();
    let Some((primary_mod_name, primary_mod)) = modifiers.first() else {
        return Ok(SwiftGenerator.generate(base_ctx)?);
    };

    let mut themes = BTreeMap::new();
    for ctx_name in primary_mod.contexts.keys() {
        let mut inputs = base_contexts.clone();
        inputs.insert(primary_mod_name.clone(), ctx_name.clone());
        let run = resolve_document_file(resolver_path, &inputs, strict);
        if !run
            .diagnostics
            .iter()
            .any(|d| d.severity == Severity::Error)
        {
            let filtered = filter::filter_resolved(&run.resolution.tokens, base_ctx.target);
            themes.insert(ctx_name.clone(), filtered);
        }
    }
    if themes.is_empty() {
        return Ok(SwiftGenerator.generate(base_ctx)?);
    }
    let contents = render_multi_context_swift(base_ctx.resolved, &themes, base_ctx.target.rem_base);
    Ok(vec![GeneratedFile {
        path: base_ctx.target.output.clone(),
        contents,
    }])
}

fn generate_multi_context_kotlin_target(
    base_ctx: &GenerateContext<'_>,
    resolver_path: &Path,
    base_contexts: &BTreeMap<String, String>,
    strict: bool,
) -> Result<Vec<GeneratedFile>, CompileError> {
    let Ok(doc) = ResolverDocument::load(resolver_path) else {
        return Ok(KotlinGenerator.generate(base_ctx)?);
    };
    let modifiers = doc.modifiers_in_order();
    let Some((primary_mod_name, primary_mod)) = modifiers.first() else {
        return Ok(KotlinGenerator.generate(base_ctx)?);
    };
    let default_name = base_contexts
        .get(primary_mod_name)
        .or(primary_mod.default.as_ref())
        .or_else(|| primary_mod.contexts.keys().next())
        .cloned()
        .unwrap_or_else(|| "light".to_owned());

    let mut themes = BTreeMap::new();
    for ctx_name in primary_mod.contexts.keys() {
        let mut inputs = base_contexts.clone();
        inputs.insert(primary_mod_name.clone(), ctx_name.clone());
        let run = resolve_document_file(resolver_path, &inputs, strict);
        if !run
            .diagnostics
            .iter()
            .any(|d| d.severity == Severity::Error)
        {
            let filtered = filter::filter_resolved(&run.resolution.tokens, base_ctx.target);
            themes.insert(ctx_name.clone(), filtered);
        }
    }
    if themes.is_empty() {
        return Ok(KotlinGenerator.generate(base_ctx)?);
    }
    let contents = render_multi_context_kotlin(
        &default_name,
        base_ctx.resolved,
        &themes,
        base_ctx.target.rem_base,
    );
    Ok(vec![GeneratedFile {
        path: base_ctx.target.output.clone(),
        contents,
    }])
}

fn generate_multi_context_docs_target(
    project_name: &str,
    base_ctx: &GenerateContext<'_>,
    resolver_path: &Path,
    base_contexts: &BTreeMap<String, String>,
    strict: bool,
) -> Vec<GeneratedFile> {
    let mut out_path = base_ctx.target.output.clone();
    if out_path.extension().is_none() {
        out_path.push("index.html");
    }

    let Ok(doc) = ResolverDocument::load(resolver_path) else {
        let html = render_html_catalog(
            project_name,
            base_ctx.graph,
            base_ctx.resolved,
            base_contexts,
        );
        return vec![GeneratedFile {
            path: out_path,
            contents: html,
        }];
    };
    let modifiers = doc.modifiers_in_order();
    let Some((primary_mod_name, primary_mod)) = modifiers.first() else {
        let html = render_html_catalog(
            project_name,
            base_ctx.graph,
            base_ctx.resolved,
            base_contexts,
        );
        return vec![GeneratedFile {
            path: out_path,
            contents: html,
        }];
    };
    if primary_mod.contexts.len() <= 1 {
        let html = render_html_catalog(
            project_name,
            base_ctx.graph,
            base_ctx.resolved,
            base_contexts,
        );
        return vec![GeneratedFile {
            path: out_path,
            contents: html,
        }];
    }
    let default_name = base_contexts
        .get(primary_mod_name)
        .or(primary_mod.default.as_ref())
        .or_else(|| primary_mod.contexts.keys().next())
        .cloned()
        .unwrap_or_else(|| "default".to_owned());

    let mut snapshots = BTreeMap::new();
    for ctx_name in primary_mod.contexts.keys() {
        let mut inputs = base_contexts.clone();
        inputs.insert(primary_mod_name.clone(), ctx_name.clone());
        let run = resolve_document_file(resolver_path, &inputs, strict);
        if !run
            .diagnostics
            .iter()
            .any(|d| d.severity == Severity::Error)
        {
            let filtered = filter::filter_resolved(&run.resolution.tokens, base_ctx.target);
            snapshots.insert(ctx_name.clone(), (run.graph, filtered));
        }
    }
    let html = if snapshots.len() > 1 {
        render_multi_context_html_catalog(project_name, &default_name, &snapshots)
    } else {
        render_html_catalog(
            project_name,
            base_ctx.graph,
            base_ctx.resolved,
            base_contexts,
        )
    };
    vec![GeneratedFile {
        path: out_path,
        contents: html,
    }]
}

#[allow(clippy::too_many_lines)]
fn try_generate_light_dark_stylesheet(
    base_ctx: &GenerateContext<'_>,
    doc: &ResolverDocument,
    base_contexts: &BTreeMap<String, String>,
    resolve: &impl Fn(&BTreeMap<String, String>) -> ResolverRunOutput,
) -> Option<String> {
    // Find a modifier with both `light` and `dark` contexts.
    let (theme_mod_name, theme_mod) = doc
        .modifiers_in_order()
        .into_iter()
        .find(|(_, m)| m.contexts.contains_key("light") && m.contexts.contains_key("dark"))?;

    let mut light_in = base_contexts.clone();
    light_in.insert(theme_mod_name.clone(), "light".to_owned());
    let light_run = resolve(&light_in);
    if light_run
        .diagnostics
        .iter()
        .any(|d| d.severity == Severity::Error)
    {
        return None;
    }

    let mut dark_in = base_contexts.clone();
    dark_in.insert(theme_mod_name.clone(), "dark".to_owned());
    let dark_run = resolve(&dark_in);
    if dark_run
        .diagnostics
        .iter()
        .any(|d| d.severity == Severity::Error)
    {
        return None;
    }

    let light_filtered = filter::filter_resolved(&light_run.resolution.tokens, base_ctx.target);
    let dark_filtered = filter::filter_resolved(&dark_run.resolution.tokens, base_ctx.target);
    let light_ctx = GenerateContext {
        graph: &light_run.graph,
        resolved: &light_filtered,
        target: base_ctx.target,
    };
    let dark_ctx = GenerateContext {
        graph: &dark_run.graph,
        resolved: &dark_filtered,
        target: base_ctx.target,
    };

    let light_entries = render_css_entries(&light_ctx);
    let dark_entries = render_css_entries(&dark_ctx);

    // Track which CSS vars are color tokens so we only wrap colors in `light-dark(...)`.
    let color_vars: BTreeSet<String> = light_filtered
        .iter()
        .filter(|(_, t)| matches!(t.typed, Some(TypedValue::Color(_))))
        .map(|(p, _)| to_css_var_for_target(p, base_ctx.target))
        .collect();

    let selector = base_ctx.target.base_selector.as_deref().unwrap_or(":root");
    let mut buf = String::from("/* Generated by Kento — do not edit manually */\n");
    if base_ctx.target.register_properties {
        write_css_property_registrations(&mut buf, &light_ctx);
    }
    let _ = writeln!(buf, "{selector} {{");
    buf.push_str("  color-scheme: light dark;\n");

    let mut paired_in_light_dark: BTreeSet<String> = BTreeSet::new();
    for (var_name, light_val) in &light_entries {
        if color_vars.contains(var_name)
            && let Some(dark_val) = dark_entries.get(var_name)
            && dark_val != light_val
        {
            let _ = writeln!(buf, "  {var_name}: light-dark({light_val}, {dark_val});");
            paired_in_light_dark.insert(var_name.clone());
        } else {
            let _ = writeln!(buf, "  {var_name}: {light_val};");
        }
    }
    buf.push_str("}\n");

    // Emit any non-color dark overrides (e.g. shadows) under the dark selector.
    let remaining_dark_diffs: Vec<(&String, &String)> = dark_entries
        .iter()
        .filter(|(k, v)| !paired_in_light_dark.contains(*k) && light_entries.get(*k) != Some(*v))
        .collect();
    if !remaining_dark_diffs.is_empty() {
        let dark_sel = resolve_mode_selector(base_ctx.target, &theme_mod_name, "dark");
        write_selector_block(&mut buf, &dark_sel, &remaining_dark_diffs);
    }

    // Emit any additional non-light/non-dark contexts (e.g. high-contrast, hybrid) as selector blocks.
    for (mod_name, modifier) in doc.modifiers_in_order() {
        let active_default = base_contexts
            .get(&mod_name)
            .or(modifier.default.as_ref())
            .cloned();
        for ctx_name in modifier.contexts.keys() {
            if mod_name == theme_mod_name && (ctx_name == "light" || ctx_name == "dark") {
                continue;
            }
            if active_default.as_deref() == Some(ctx_name.as_str()) {
                continue;
            }
            let mut override_inputs = base_contexts.clone();
            override_inputs.insert(mod_name.clone(), ctx_name.clone());
            let run = resolve(&override_inputs);
            if run
                .diagnostics
                .iter()
                .any(|d| d.severity == Severity::Error)
            {
                continue;
            }
            let filtered = filter::filter_resolved(&run.resolution.tokens, base_ctx.target);
            let ctx = GenerateContext {
                graph: &run.graph,
                resolved: &filtered,
                target: base_ctx.target,
            };
            let override_entries = render_css_entries(&ctx);
            let diffs: Vec<(&String, &String)> = override_entries
                .iter()
                .filter(|(k, v)| light_entries.get(*k) != Some(*v))
                .collect();
            if !diffs.is_empty() {
                let sel = resolve_mode_selector(base_ctx.target, &mod_name, ctx_name);
                write_selector_block(&mut buf, &sel, &diffs);
            }
        }
    }
    let _ = theme_mod;

    if base_ctx.target.forced_colors {
        write_forced_colors_block(&mut buf, &light_ctx, selector);
    }

    Some(buf)
}

fn generate_multi_context_tokens_studio(
    base_ctx: &GenerateContext<'_>,
    resolver_path: &Path,
    base_contexts: &BTreeMap<String, String>,
    strict: bool,
) -> Result<Vec<GeneratedFile>, CompileError> {
    let Ok(doc) = ResolverDocument::load(resolver_path) else {
        return Ok(TokensStudioGenerator.generate(base_ctx)?);
    };
    let modifiers = doc.modifiers_in_order();
    let Some((primary_mod_name, primary_mod)) = modifiers.first() else {
        return Ok(TokensStudioGenerator.generate(base_ctx)?);
    };

    let default_name = base_contexts
        .get(primary_mod_name)
        .or(primary_mod.default.as_ref())
        .or_else(|| primary_mod.contexts.keys().next())
        .cloned()
        .unwrap_or_else(|| "global".to_owned());

    let mut sets = BTreeMap::new();
    for ctx_name in primary_mod.contexts.keys() {
        let mut inputs = base_contexts.clone();
        inputs.insert(primary_mod_name.clone(), ctx_name.clone());
        let run = resolve_document_file(resolver_path, &inputs, strict);
        if !run
            .diagnostics
            .iter()
            .any(|d| d.severity == Severity::Error)
        {
            let filtered = filter::filter_resolved(&run.resolution.tokens, base_ctx.target);
            sets.insert(ctx_name.clone(), filtered);
        }
    }
    if sets.is_empty() {
        return Ok(TokensStudioGenerator.generate(base_ctx)?);
    }
    let payload = export_tokens_studio(
        base_ctx.graph,
        &default_name,
        &sets,
        base_ctx.target.preserve_references,
    );
    let contents =
        serde_json::to_string_pretty(&payload).map_err(|err| PluginError::Generation {
            plugin: "tokens-studio".to_owned(),
            message: err.to_string(),
        })?;
    Ok(vec![GeneratedFile {
        path: base_ctx.target.output.clone(),
        contents: format!("{contents}\n"),
    }])
}

struct UniwindVariant {
    name: String,
    entries: BTreeMap<String, String>,
    wide: Vec<(String, String)>,
}

fn generate_uniwind_stylesheet(
    base_ctx: &GenerateContext<'_>,
    doc: &ResolverDocument,
    base_contexts: &BTreeMap<String, String>,
    resolve: impl Fn(&BTreeMap<String, String>) -> ResolverRunOutput,
) -> String {
    let base_entries = tailwind::render_tailwind_entries(base_ctx);
    let mut variant_blocks: Vec<UniwindVariant> = Vec::new();

    for (mod_name, modifier) in doc.modifiers_in_order() {
        for ctx_name in modifier.contexts.keys() {
            let mut inputs = base_contexts.clone();
            inputs.insert(mod_name.clone(), ctx_name.clone());
            let run = resolve(&inputs);
            if run
                .diagnostics
                .iter()
                .any(|d| d.severity == Severity::Error)
            {
                continue;
            }

            let filtered = filter::filter_resolved(&run.resolution.tokens, base_ctx.target);
            let ctx = GenerateContext {
                graph: &run.graph,
                resolved: &filtered,
                target: base_ctx.target,
            };
            let entries = tailwind::render_tailwind_entries(&ctx);
            let wide = if base_ctx.target.gamut_fallbacks {
                collect_wide_gamut_entries(&ctx)
            } else {
                Vec::new()
            };
            let name = resolve_uniwind_variant_name(base_ctx.target, &mod_name, ctx_name);
            variant_blocks.push(UniwindVariant {
                name,
                entries,
                wide,
            });
        }
    }

    if variant_blocks.is_empty() {
        return tailwind::render_tailwind(base_ctx);
    }

    let varying_keys = collect_varying_keys(&base_entries, &variant_blocks);
    let mut buf = String::from(
        "/* Generated by Kento (Tailwind CSS v4 + Uniwind) — do not edit manually */\n@theme {\n",
    );
    for (var_name, val) in &base_entries {
        if !varying_keys.contains(var_name) {
            let _ = writeln!(buf, "  {var_name}: {val};");
        }
    }
    buf.push_str("}\n");

    if base_ctx.target.gamut_fallbacks {
        let static_wide: Vec<(String, String)> = collect_wide_gamut_entries(base_ctx)
            .into_iter()
            .filter(|(k, _)| !varying_keys.contains(k))
            .collect();
        if !static_wide.is_empty() {
            write_supports_wide_gamut_block(&mut buf, ":root", &static_wide);
        }
    }

    if !varying_keys.is_empty() {
        write_uniwind_variants(
            &mut buf,
            &variant_blocks,
            &varying_keys,
            base_ctx.target.gamut_fallbacks,
        );
    }

    buf
}

fn collect_varying_keys(
    base_entries: &BTreeMap<String, String>,
    variants: &[UniwindVariant],
) -> BTreeSet<String> {
    let all_keys: BTreeSet<&String> = base_entries
        .keys()
        .chain(variants.iter().flat_map(|v| v.entries.keys()))
        .collect();

    all_keys
        .into_iter()
        .filter(|key| {
            let first = base_entries.get(*key);
            variants.iter().any(|v| v.entries.get(*key) != first)
        })
        .cloned()
        .collect()
}

fn write_uniwind_variants(
    buf: &mut String,
    variants: &[UniwindVariant],
    varying_keys: &BTreeSet<String>,
    gamut_fallbacks: bool,
) {
    buf.push_str("\n@layer theme {\n  :root {\n");
    let mut emitted_any = false;
    for variant in variants {
        let vars: Vec<(&String, &String)> = variant
            .entries
            .iter()
            .filter(|(k, _)| varying_keys.contains(*k))
            .collect();
        if vars.is_empty() {
            continue;
        }
        if emitted_any {
            buf.push('\n');
        }
        emitted_any = true;
        let _ = writeln!(buf, "    @variant {} {{", variant.name);
        for (var_name, val) in vars {
            let _ = writeln!(buf, "      {var_name}: {val};");
        }
        buf.push_str("    }\n");
    }
    buf.push_str("  }\n}\n");

    if !gamut_fallbacks {
        return;
    }

    let wide_variants: Vec<(&str, Vec<(String, String)>)> = variants
        .iter()
        .filter_map(|variant| {
            let filtered: Vec<(String, String)> = variant
                .wide
                .iter()
                .filter(|(k, _)| varying_keys.contains(k))
                .cloned()
                .collect();
            if filtered.is_empty() {
                None
            } else {
                Some((variant.name.as_str(), filtered))
            }
        })
        .collect();
    if !wide_variants.is_empty() {
        buf.push_str("\n@supports (color: oklch(0 0 0)) {\n  @layer theme {\n    :root {\n");
        for (idx, (variant_name, wide)) in wide_variants.iter().enumerate() {
            if idx > 0 {
                buf.push('\n');
            }
            let _ = writeln!(buf, "      @variant {variant_name} {{");
            for (var_name, css_val) in wide {
                let _ = writeln!(buf, "        {var_name}: {css_val};");
            }
            buf.push_str("      }\n");
        }
        buf.push_str("    }\n  }\n}\n");
    }
}

fn resolve_uniwind_variant_name(
    target: &kento_core::TargetConfig,
    mod_name: &str,
    ctx_name: &str,
) -> String {
    let full_key = format!("{mod_name}={ctx_name}");
    if let Some(custom) = target
        .mode_selectors
        .get(&full_key)
        .or_else(|| target.mode_selectors.get(ctx_name))
    {
        let trimmed = custom.trim();
        trimmed
            .strip_prefix("@variant")
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(trimmed)
            .to_owned()
    } else {
        ctx_name.to_owned()
    }
}

fn generate_multi_context_rn(
    base_ctx: &GenerateContext<'_>,
    resolver_path: &Path,
    base_contexts: &BTreeMap<String, String>,
    strict: bool,
) -> Result<Vec<GeneratedFile>, CompileError> {
    let Ok(doc) = ResolverDocument::load(resolver_path) else {
        return Ok(ReactNativeGenerator.generate(base_ctx)?);
    };

    let modifiers = doc.modifiers_in_order();
    let Some((primary_mod_name, primary_mod)) = modifiers.first() else {
        return Ok(ReactNativeGenerator.generate(base_ctx)?);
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
        let run = resolve_document_file(resolver_path, &inputs, strict);
        if !run
            .diagnostics
            .iter()
            .any(|d| d.severity == Severity::Error)
        {
            themes.insert(ctx_name.clone(), run.resolution.tokens);
        }
    }

    if themes.is_empty() {
        return Ok(ReactNativeGenerator.generate(base_ctx)?);
    }

    let contents = react_native::render_multi_context_with_base(
        &default_name,
        base_ctx.resolved,
        &themes,
        base_ctx.target.rem_base,
    );
    Ok(vec![GeneratedFile {
        path: base_ctx.target.output.clone(),
        contents,
    }])
}

fn generate_multi_context_figma(
    base_ctx: &GenerateContext<'_>,
    resolver_path: &Path,
    base_contexts: &BTreeMap<String, String>,
    strict: bool,
) -> Result<Vec<GeneratedFile>, CompileError> {
    let Ok(doc) = ResolverDocument::load(resolver_path) else {
        return Ok(FigmaGenerator.generate(base_ctx)?);
    };

    let modifiers = doc.modifiers_in_order();
    let Some((primary_mod_name, primary_mod)) = modifiers.first() else {
        return Ok(FigmaGenerator.generate(base_ctx)?);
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
        let run = resolve_document_file(resolver_path, &inputs, strict);
        if !run
            .diagnostics
            .iter()
            .any(|d| d.severity == Severity::Error)
        {
            modes.insert(ctx_name.clone(), run.resolution.tokens);
        }
    }

    if modes.is_empty() {
        return Ok(FigmaGenerator.generate(base_ctx)?);
    }

    let payload = interop::export_figma_variables_with_base(
        base_ctx.graph,
        &default_name,
        &modes,
        base_ctx.target.preserve_references,
        base_ctx.target.rem_base,
    );
    let contents =
        serde_json::to_string_pretty(&payload).map_err(|err| PluginError::Generation {
            plugin: "figma".to_owned(),
            message: err.to_string(),
        })?;
    Ok(vec![GeneratedFile {
        path: base_ctx.target.output.clone(),
        contents: format!("{contents}\n"),
    }])
}

/// Writes generated artifacts to disk, creating parent directories as needed.
pub fn write_outputs(files: &[GeneratedFile]) -> Result<(), CompileError> {
    for file in files {
        if let Some(parent) = file.path.parent() {
            std::fs::create_dir_all(parent).map_err(|source| CompileError::WriteOutput {
                path: file.path.clone(),
                source,
            })?;
        }
        std::fs::write(&file.path, &file.contents).map_err(|source| CompileError::WriteOutput {
            path: file.path.clone(),
            source,
        })?;
    }
    Ok(())
}

/// Built-in CSS custom properties generator (`plugin = "css"`).
pub struct CssGenerator;

impl Generator for CssGenerator {
    fn name(&self) -> &'static str {
        "css"
    }

    fn generate(&self, ctx: &GenerateContext<'_>) -> Result<Vec<GeneratedFile>, PluginError> {
        Ok(vec![stylesheet_file(ctx, render_css(ctx))])
    }
}

fn render_css(ctx: &GenerateContext<'_>) -> String {
    let selector = ctx.target.base_selector.as_deref().unwrap_or(":root");
    render_css_with_selector(ctx, selector)
}

/// Renders single-context CSS scoped to an explicit `base_selector` (e.g. `":root"` or `":host, :root"`),
/// including optional `@property` registrations, wide-gamut `@supports`, and `@media (forced-colors: active)`.
#[must_use]
pub fn render_css_with_selector(ctx: &GenerateContext<'_>, base_selector: &str) -> String {
    let mut buf = String::from("/* Generated by Kento — do not edit manually */\n");

    if ctx.target.register_properties {
        write_css_property_registrations(&mut buf, ctx);
    }

    let _ = writeln!(buf, "{base_selector} {{");
    for (var_name, css_val) in render_css_entries(ctx) {
        let _ = writeln!(buf, "  {var_name}: {css_val};");
    }
    buf.push_str("}\n");

    if ctx.target.gamut_fallbacks {
        let wide = collect_wide_gamut_entries(ctx);
        if !wide.is_empty() {
            write_supports_wide_gamut_block(&mut buf, base_selector, &wide);
        }
    }

    if ctx.target.forced_colors {
        write_forced_colors_block(&mut buf, ctx, base_selector);
    }

    buf
}

fn write_css_property_registrations(buf: &mut String, ctx: &GenerateContext<'_>) {
    let mut emitted = false;
    for (path, resolved) in ctx.resolved {
        let Some(typed) = &resolved.typed else {
            continue;
        };
        let (syntax, initial) = match typed {
            TypedValue::Color(c) => (
                "<color>",
                if ctx.target.gamut_fallbacks && is_wide_gamut_color(c) {
                    format_srgb_fallback(c)
                } else {
                    c.to_css()
                },
            ),
            TypedValue::Dimension(d) => ("<length>", d.to_string()),
            TypedValue::Duration(d) => ("<time>", d.to_string()),
            TypedValue::Number(n) => ("<number>", n.to_string()),
            _ => continue,
        };
        let var_name = to_css_var_for_target(path, ctx.target);
        let _ = writeln!(
            buf,
            "@property {var_name} {{\n  syntax: \"{syntax}\";\n  inherits: true;\n  initial-value: {initial};\n}}"
        );
        emitted = true;
    }
    if emitted {
        buf.push('\n');
    }
}

fn write_forced_colors_block(buf: &mut String, ctx: &GenerateContext<'_>, base_selector: &str) {
    let entries: Vec<(String, &'static str)> = ctx
        .resolved
        .iter()
        .filter_map(|(path, resolved)| {
            let sys = fluid::forced_color_for_token(resolved)?;
            let var_name = to_css_var_for_target(path, ctx.target);
            Some((var_name, sys))
        })
        .collect();
    if entries.is_empty() {
        return;
    }
    let _ = writeln!(
        buf,
        "\n@media (forced-colors: active) {{\n  {base_selector} {{"
    );
    for (var_name, sys) in entries {
        let _ = writeln!(buf, "    {var_name}: {sys};");
    }
    buf.push_str("  }\n}\n");
}

fn resolve_mode_selector(
    target: &kento_core::TargetConfig,
    mod_name: &str,
    ctx_name: &str,
) -> String {
    let full_key = format!("{mod_name}={ctx_name}");
    target
        .mode_selectors
        .get(&full_key)
        .or_else(|| target.mode_selectors.get(ctx_name))
        .cloned()
        .unwrap_or_else(|| format!("[data-{mod_name}=\"{ctx_name}\"]"))
}

fn write_selector_block(buf: &mut String, selector: &str, entries: &[(&String, &String)]) {
    let trimmed = selector.trim();
    if trimmed.starts_with("@variant") {
        buf.push_str("\n@layer theme {\n  :root {\n");
        let _ = writeln!(buf, "    {trimmed} {{");
        for (var_name, css_val) in entries {
            let _ = writeln!(buf, "      {var_name}: {css_val};");
        }
        buf.push_str("    }\n  }\n}\n");
    } else if trimmed.starts_with("@media")
        || trimmed.starts_with("@container")
        || trimmed.starts_with("@supports")
    {
        let _ = writeln!(buf, "\n{trimmed} {{");
        buf.push_str("  :root {\n");
        for (var_name, css_val) in entries {
            let _ = writeln!(buf, "    {var_name}: {css_val};");
        }
        buf.push_str("  }\n}\n");
    } else {
        let _ = writeln!(buf, "\n{trimmed} {{");
        for (var_name, css_val) in entries {
            let _ = writeln!(buf, "  {var_name}: {css_val};");
        }
        buf.push_str("}\n");
    }
}

pub(crate) fn is_wide_gamut_color(color: &kento_color::ColorValue) -> bool {
    !matches!(
        color.color_space,
        kento_color::ColorSpace::Srgb | kento_color::ColorSpace::Hsl | kento_color::ColorSpace::Hwb
    )
}

pub(crate) fn format_srgb_fallback(color: &kento_color::ColorValue) -> String {
    if (color.alpha - 1.0).abs() < f64::EPSILON
        && let Ok(hex) = color.to_hex()
    {
        return hex;
    }
    if let Ok([r, g, b]) = color.to_srgb_gamut_mapped() {
        let r8 = (r * 255.0).round();
        let g8 = (g * 255.0).round();
        let b8 = (b * 255.0).round();
        return format!("rgb({r8:.0} {g8:.0} {b8:.0} / {})", color.alpha);
    }
    color.to_css()
}

pub(crate) fn collect_wide_gamut_entries(ctx: &GenerateContext<'_>) -> Vec<(String, String)> {
    let is_tailwind = ctx.target.plugin == "tailwind" || ctx.target.plugin == "tailwindcss";
    let mut out = Vec::new();
    for (path, resolved) in ctx.resolved {
        // Skip alias references that are preserved as `var(...)` in the same emitted set.
        if ctx.target.preserve_references
            && let Some(node) = ctx.graph.get(path)
            && let TokenValue::Alias(alias_target) = &node.value
            && ctx.resolved.contains_key(alias_target)
        {
            continue;
        }
        if let Some(TypedValue::Color(c)) = &resolved.typed
            && is_wide_gamut_color(c)
        {
            let var_name = if is_tailwind {
                tailwind::to_tailwind_var_for_target(path, resolved.token_type, ctx.target)
            } else {
                to_css_var_for_target(path, ctx.target)
            };
            out.push((var_name, c.to_css()));
        }
    }
    out
}

pub(crate) fn write_supports_wide_gamut_block(
    buf: &mut String,
    selector: &str,
    entries: &[(String, String)],
) {
    let trimmed = selector.trim();
    buf.push_str("\n@supports (color: oklch(0 0 0)) {\n");
    if trimmed.starts_with("@media") || trimmed.starts_with("@container") {
        let _ = writeln!(buf, "  {trimmed} {{");
        buf.push_str("    :root {\n");
        for (var_name, css_val) in entries {
            let _ = writeln!(buf, "      {var_name}: {css_val};");
        }
        buf.push_str("    }\n  }\n");
    } else {
        let _ = writeln!(buf, "  {trimmed} {{");
        for (var_name, css_val) in entries {
            let _ = writeln!(buf, "    {var_name}: {css_val};");
        }
        buf.push_str("  }\n");
    }
    buf.push_str("}\n");
}

fn stylesheet_file(ctx: &GenerateContext<'_>, contents: String) -> GeneratedFile {
    let contents = if let Some(layer) = &ctx.target.layer {
        let mut wrapped = format!("@layer {layer} {{\n");
        for line in contents.lines() {
            if !line.is_empty() {
                wrapped.push_str("  ");
            }
            wrapped.push_str(line);
            wrapped.push('\n');
        }
        wrapped.push_str("}\n");
        wrapped
    } else {
        contents
    };

    GeneratedFile {
        path: ctx.target.output.clone(),
        contents,
    }
}

fn render_css_entries(ctx: &GenerateContext<'_>) -> BTreeMap<String, String> {
    let mut entries = BTreeMap::new();
    for (path, resolved) in ctx.resolved {
        let var_name = to_css_var_for_target(path, ctx.target);
        let css_val = if ctx.target.preserve_references
            && let Some(node) = ctx.graph.get(path)
            && let TokenValue::Alias(alias_target) = &node.value
            && ctx.resolved.contains_key(alias_target)
        {
            format!("var({})", to_css_var_for_target(alias_target, ctx.target))
        } else if ctx.target.gamut_fallbacks
            && let Some(TypedValue::Color(c)) = &resolved.typed
            && is_wide_gamut_color(c)
        {
            format_srgb_fallback(c)
        } else if let Some(clamp) = fluid::format_fluid_clamp(resolved, ctx.target.rem_base) {
            clamp
        } else {
            format_css_value(resolved)
        };
        entries.insert(var_name, css_val);
    }
    entries
}

/// Built-in resolved JSON generator (`plugin = "json"`).
pub struct JsonGenerator;

impl Generator for JsonGenerator {
    fn name(&self) -> &'static str {
        "json"
    }

    fn generate(&self, ctx: &GenerateContext<'_>) -> Result<Vec<GeneratedFile>, PluginError> {
        let contents =
            serde_json::to_string_pretty(ctx.resolved).map_err(|err| PluginError::Generation {
                plugin: self.name().to_owned(),
                message: err.to_string(),
            })?;

        Ok(vec![GeneratedFile {
            path: ctx.target.output.clone(),
            contents,
        }])
    }
}

pub(crate) fn to_css_var(path: &TokenPath) -> String {
    let raw = path.as_str();
    let trimmed = raw.strip_suffix(".$root").unwrap_or(raw);
    format!("--{}", trimmed.replace('.', "-"))
}

pub(crate) fn to_css_var_for_target(path: &TokenPath, target: &kento_core::TargetConfig) -> String {
    let transformed = filter::transform_token_path_str(path, target);
    format!("--{}", transformed.replace('.', "-"))
}

fn format_font_family(ff: &FontFamilyValue) -> String {
    match ff {
        FontFamilyValue::Single(s) => quote_font_name(s),
        FontFamilyValue::Stack(list) => list
            .iter()
            .map(|s| quote_font_name(s))
            .collect::<Vec<_>>()
            .join(", "),
    }
}

fn quote_font_name(name: &str) -> String {
    if name.contains(' ') && !name.starts_with('"') && !name.starts_with('\'') {
        format!("\"{name}\"")
    } else {
        name.to_owned()
    }
}

fn format_stroke_style(style: &StrokeStyleValue) -> String {
    match style {
        StrokeStyleValue::Keyword(k) => k.to_string(),
        StrokeStyleValue::Object { .. } => "dashed".to_owned(),
    }
}

pub(crate) fn format_css_value(resolved: &ResolvedToken) -> String {
    let Some(typed) = &resolved.typed else {
        return format_untyped_css_value(&resolved.value);
    };

    match typed {
        TypedValue::Color(c) => c.to_css(),
        TypedValue::Dimension(d) => d.to_string(),
        TypedValue::Duration(d) => d.to_string(),
        TypedValue::FontFamily(ff) => format_font_family(ff),
        TypedValue::FontWeight(fw) => fw.to_numeric().to_string(),
        TypedValue::CubicBezier([x1, y1, x2, y2]) => {
            format!("cubic-bezier({x1}, {y1}, {x2}, {y2})")
        }
        TypedValue::Number(n) => n.to_string(),
        TypedValue::StrokeStyle(s) => format_stroke_style(s),
        TypedValue::Border(b) => format!(
            "{} {} {}",
            b.width,
            format_stroke_style(&b.style),
            b.color.to_css()
        ),
        TypedValue::Transition(t) => format!(
            "{} cubic-bezier({}, {}, {}, {}) {}",
            t.duration,
            t.timing_function[0],
            t.timing_function[1],
            t.timing_function[2],
            t.timing_function[3],
            t.delay
        ),
        TypedValue::Shadow(layers) => layers
            .iter()
            .map(|l| {
                let inset = if l.inset { "inset " } else { "" };
                format!(
                    "{inset}{} {} {} {} {}",
                    l.offset_x,
                    l.offset_y,
                    l.blur,
                    l.spread,
                    l.color.to_css()
                )
            })
            .collect::<Vec<_>>()
            .join(", "),
        TypedValue::Gradient(stops) => {
            let parts: Vec<String> = stops
                .iter()
                .map(|s| format!("{} {}%", s.color.to_css(), s.position * 100.0))
                .collect();
            format!("linear-gradient({})", parts.join(", "))
        }
        TypedValue::Typography(t) => format!(
            "{} {}/{} {}",
            t.font_weight.to_numeric(),
            t.font_size,
            t.line_height,
            format_font_family(&t.font_family)
        ),
    }
}

fn format_untyped_css_value(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Object(obj) => {
            // Lenient dimension-like object `{ value, unit }` (e.g. `em`, `vw`, `dp`, or `""` for 0).
            if obj.len() == 2
                && let (Some(num), Some(unit)) = (
                    obj.get("value").and_then(Value::as_f64),
                    obj.get("unit").and_then(Value::as_str),
                )
            {
                if unit.is_empty() && num == 0.0 {
                    return "0".to_owned();
                }
                return format!("{num}{unit}");
            }
            // Untyped DTCG color object (e.g. lenient mode when `$type: "color"` was omitted).
            if obj.contains_key("colorSpace")
                && let Ok(color) = serde_json::from_value::<kento_color::ColorValue>(value.clone())
            {
                return color.to_css();
            }
            // Lenient typography object (e.g. `fontSize` in `em` or `lineHeight` as dimension).
            if let (Some(ff), Some(fs), Some(fw)) = (
                obj.get("fontFamily"),
                obj.get("fontSize"),
                obj.get("fontWeight"),
            ) {
                let family = serde_json::from_value::<FontFamilyValue>(ff.clone())
                    .map(|f| format_font_family(&f))
                    .ok();
                let weight = serde_json::from_value::<kento_core::FontWeightValue>(fw.clone())
                    .map(|w| w.to_numeric().to_string())
                    .ok();
                let size = format_untyped_css_value(fs);
                if let (Some(family), Some(weight)) = (family, weight) {
                    if let Some(lh) = obj.get("lineHeight") {
                        let line_height = format_untyped_css_value(lh);
                        return format!("{weight} {size}/{line_height} {family}");
                    }
                    return format!("{weight} {size} {family}");
                }
            }
            value.to_string()
        }
        other => other.to_string(),
    }
}
