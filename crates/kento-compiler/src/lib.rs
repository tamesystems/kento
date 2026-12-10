//! End-to-end compilation pipeline, semantic diff, formatting, linting,
//! and built-in target generators.

pub mod diff;
pub mod docs;
pub mod format;
pub mod interop;
pub mod kotlin;
pub mod lint;
pub mod react_native;
pub mod report;
pub mod swift;
pub mod tailwind;
pub mod test_runner;
pub mod typescript;
pub mod watch;

pub use diff::{
    ChangeSeverity, DiffSummary, SemVerBump, SemanticDiff, TokenChange, TokenChangeKind,
    diff_snapshots,
};
pub use docs::{
    DocsGenerator, html_escape, render_html_catalog, render_multi_context_html_catalog,
};
pub use format::{canonicalize_json, format_dtcg_str};
pub use interop::{
    FigmaGenerator, ImportedProject, InteropError, export_figma_variables, import_figma_variables,
    import_tokens_studio, parse_legacy_hex_to_dtcg,
};
pub use kotlin::KotlinGenerator;
pub use lint::{
    DeprecatedReferenceValidator, UnusedPrimitiveValidator, run_default_lints, run_project_lints,
};
pub use react_native::ReactNativeGenerator;
pub use report::{render_diff_markdown, render_lint_markdown, render_test_markdown};
pub use swift::SwiftGenerator;
pub use tailwind::TailwindGenerator;
pub use test_runner::{TestCaseResult, TestReport, run_project_tests};
pub use typescript::TypeScriptGenerator;
pub use watch::{WatchDiff, WatchEngine, collect_watch_paths, fnv1a_64, snapshot_files};

use kento_core::{
    Config, Diagnostic, FontFamilyValue, Severity, StrokeStyleValue, TokenGraph, TokenPath,
    TokenValue, TypedValue,
};
use kento_parser::{merge_token_documents, parse_value_into};
use kento_plugin::{GenerateContext, GeneratedFile, Generator, PluginError};
use kento_resolver::{
    ResolutionResult, ResolvedToken, ResolverDocument, resolve_document_file, resolve_graph,
};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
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

        let ctx = GenerateContext {
            graph: &check.graph,
            resolved: &check.resolved,
            target: &resolved_target,
        };

        let files = match target.plugin.as_str() {
            "css" => {
                if target.contexts
                    && let Some(resolver_rel) = &config.project.resolver
                {
                    let resolver_path = base_dir.join(resolver_rel);
                    generate_multi_context_css(
                        &ctx,
                        &resolver_path,
                        &check.active_contexts,
                        config.validation.strict,
                    )?
                } else {
                    CssGenerator.generate(&ctx)?
                }
            }
            "json" => JsonGenerator.generate(&ctx)?,
            "typescript" => TypeScriptGenerator.generate(&ctx)?,
            "tailwind" | "tailwindcss" => {
                if target.contexts
                    && let Some(resolver_rel) = &config.project.resolver
                {
                    let resolver_path = base_dir.join(resolver_rel);
                    generate_multi_context_tailwind(
                        &ctx,
                        &resolver_path,
                        &check.active_contexts,
                        config.validation.strict,
                    )?
                } else {
                    TailwindGenerator.generate(&ctx)?
                }
            }
            "swift" | "swiftui" => SwiftGenerator.generate(&ctx)?,
            "kotlin" | "compose" => KotlinGenerator.generate(&ctx)?,
            "docs" | "documentation" | "html" => DocsGenerator.generate(&ctx)?,
            "figma" | "figma-variables" => {
                if target.contexts
                    && let Some(resolver_rel) = &config.project.resolver
                {
                    let resolver_path = base_dir.join(resolver_rel);
                    generate_multi_context_figma(
                        &ctx,
                        &resolver_path,
                        &check.active_contexts,
                        config.validation.strict,
                    )?
                } else {
                    FigmaGenerator.generate(&ctx)?
                }
            }
            "react-native" | "react-native-stylesheet" => {
                if target.contexts
                    && let Some(resolver_rel) = &config.project.resolver
                {
                    let resolver_path = base_dir.join(resolver_rel);
                    generate_multi_context_rn(
                        &ctx,
                        &resolver_path,
                        &check.active_contexts,
                        config.validation.strict,
                    )?
                } else {
                    ReactNativeGenerator.generate(&ctx)?
                }
            }
            other => generate_external_or_err(other, base_dir, &ctx)?,
        };
        outputs.extend(files);
    }

    Ok(outputs)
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

fn generate_multi_context_css(
    base_ctx: &GenerateContext<'_>,
    resolver_path: &Path,
    base_contexts: &BTreeMap<String, String>,
    strict: bool,
) -> Result<Vec<GeneratedFile>, CompileError> {
    let mut base_files = CssGenerator.generate(base_ctx)?;
    let Ok(doc) = ResolverDocument::load(resolver_path) else {
        return Ok(base_files);
    };

    let Some(file) = base_files.first_mut() else {
        return Ok(base_files);
    };

    let base_entries = render_css_entries(base_ctx);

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
            let run = resolve_document_file(resolver_path, &override_inputs, strict);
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
            let override_entries = render_css_entries(&override_ctx);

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

    Ok(base_files)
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

    let contents = react_native::render_multi_context(&default_name, base_ctx.resolved, &themes);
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

    let payload = interop::export_figma_variables(
        base_ctx.graph,
        &default_name,
        &modes,
        base_ctx.target.preserve_references,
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

fn generate_multi_context_tailwind(
    base_ctx: &GenerateContext<'_>,
    resolver_path: &Path,
    base_contexts: &BTreeMap<String, String>,
    strict: bool,
) -> Result<Vec<GeneratedFile>, CompileError> {
    let mut base_files = TailwindGenerator.generate(base_ctx)?;
    let Ok(doc) = ResolverDocument::load(resolver_path) else {
        return Ok(base_files);
    };
    let Some(file) = base_files.first_mut() else {
        return Ok(base_files);
    };

    let base_entries = tailwind::render_tailwind_entries(base_ctx);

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
            let run = resolve_document_file(resolver_path, &override_inputs, strict);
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
            let override_entries = tailwind::render_tailwind_entries(&override_ctx);
            let diffs: Vec<(&String, &String)> = override_entries
                .iter()
                .filter(|(k, v)| base_entries.get(*k) != Some(*v))
                .collect();

            if !diffs.is_empty() {
                let _ = writeln!(file.contents, "\n[data-{mod_name}=\"{ctx_name}\"] {{");
                for (var_name, val) in diffs {
                    let _ = writeln!(file.contents, "  {var_name}: {val};");
                }
                file.contents.push_str("}\n");
            }
        }
    }

    Ok(base_files)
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
        let mut buf = String::from("/* Generated by Kento — do not edit manually */\n:root {\n");

        for (var_name, css_val) in render_css_entries(ctx) {
            let _ = writeln!(buf, "  {var_name}: {css_val};");
        }

        buf.push_str("}\n");

        Ok(vec![GeneratedFile {
            path: ctx.target.output.clone(),
            contents: buf,
        }])
    }
}

fn render_css_entries(ctx: &GenerateContext<'_>) -> BTreeMap<String, String> {
    let mut entries = BTreeMap::new();
    for (path, resolved) in ctx.resolved {
        let var_name = to_css_var(path);
        let css_val = if ctx.target.preserve_references
            && let Some(node) = ctx.graph.get(path)
            && let TokenValue::Alias(alias_target) = &node.value
        {
            format!("var({})", to_css_var(alias_target))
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
        return match &resolved.value {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        };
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
