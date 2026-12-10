//! End-to-end compilation pipeline and built-in target generators.

use kento_core::{
    Config, Diagnostic, FontFamilyValue, Severity, StrokeStyleValue, TokenGraph, TokenPath,
    TokenValue, TypedValue,
};
use kento_parser::{merge_token_documents, parse_value_into};
use kento_plugin::{GenerateContext, GeneratedFile, Generator, PluginError};
use kento_resolver::{ResolutionResult, ResolvedToken, resolve_document_file, resolve_graph};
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
            "css" => CssGenerator.generate(&ctx)?,
            "json" => JsonGenerator.generate(&ctx)?,
            other => return Err(CompileError::UnknownPlugin(other.to_owned())),
        };
        outputs.extend(files);
    }

    Ok(outputs)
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
            let _ = writeln!(buf, "  {var_name}: {css_val};");
        }

        buf.push_str("}\n");

        Ok(vec![GeneratedFile {
            path: ctx.target.output.clone(),
            contents: buf,
        }])
    }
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

fn to_css_var(path: &TokenPath) -> String {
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

fn format_css_value(resolved: &ResolvedToken) -> String {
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
