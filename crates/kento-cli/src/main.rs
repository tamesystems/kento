use clap::{Parser, Subcommand, ValueEnum};
use kento_compiler::{
    AuditBaseline, AuditOptions, CheckOutput, ContextFailure, ContextFailureReport, DriftStatus,
    FixChange, ImportOptions, RootKey, TokenChangeKind, TokensStudioOptions, WatchEngine,
    audit_sources, build_audit_manifest, build_targets, check_existing_outputs,
    check_outputs_on_disk, check_project, collect_watch_paths, diff_snapshots,
    discover_audit_sources, discover_project_json_files, export_figma_variables,
    export_tokens_studio_with, fix_dtcg_str, format_dtcg_str, import_css_variables_with,
    import_figma_variables_with, import_style_dictionary, import_tokens_studio_with, load_snapshot,
    render_audit_markdown, render_audit_sarif, render_audit_text, render_diff_markdown,
    render_html_catalog_from_ledger, render_lint_markdown,
    render_multi_context_html_catalog_from_ledger, render_test_markdown, run_project_lints,
    run_project_tests, snapshot_files, write_build,
};
use kento_core::{Config, Severity, TokenPath};
use kento_lsp::LspServer;
use kento_mcp::McpServer;
use kento_plugin_wasm::{WasmPlugin, sha256_hex, split_plugin_checksum};
use kento_resolver::ResolverDocument;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

#[derive(Debug, Parser)]
#[command(
    name = "kento",
    version,
    about = "The specification-first design token toolchain (DTCG 2025.10)"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum OutputFormat {
    Text,
    Json,
    Markdown,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum AuditFormat {
    Text,
    Json,
    Sarif,
    Markdown,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum ImportSource {
    Figma,
    TokensStudio,
    Css,
    StyleDictionary,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum ExportTarget {
    Figma,
    TokensStudio,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum PluginKind {
    Generator,
    Validator,
}

#[derive(Debug, Subcommand)]
enum PluginCommand {
    /// Scaffold a zero-`unsafe` Rust WASM plugin using `kento-plugin-sdk`.
    New {
        /// Destination directory for the new plugin crate.
        dir: PathBuf,
        /// Plugin type (`generator` or `validator`).
        #[arg(short, long, value_enum, default_value = "generator")]
        kind: PluginKind,
        /// Optional path to a local `kento-plugin-sdk` crate (defaults to crates.io version).
        #[arg(long)]
        sdk_path: Option<PathBuf>,
    },
    /// Compute the SHA-256 checksum of a compiled `.wasm` plugin for pinning in `kento.toml`.
    Hash {
        /// Path to a `.wasm` plugin file.
        file: PathBuf,
    },
    /// Verify all external `.wasm` plugins referenced by `kento.toml` (ABI exports + SHA-256).
    Verify {
        /// Optional path to `kento.toml`, directory, `.resolver.json`, or `.tokens.json`.
        #[arg(short, long)]
        manifest: Option<PathBuf>,
    },
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Initialize a new Kento design token project in the current directory.
    Init {
        /// Project name written to kento.toml.
        #[arg(long, default_value = "design-system")]
        name: String,
    },
    /// Parse, validate, and resolve design tokens against DTCG 2025.10.
    Check {
        /// Optional path to `kento.toml`, directory, `.resolver.json`, or `.tokens.json` (auto-discovers if omitted).
        #[arg(short, long)]
        manifest: Option<PathBuf>,
        /// Modifier context override in `key=value` format (repeatable, e.g. `-c theme=dark`).
        #[arg(short = 'c', long = "context")]
        contexts: Vec<String>,
        /// Downgrade non-structural DTCG strictness violations (custom `$type`, shorthand `#rgb` hex, non-`px`/`rem` units) to warnings.
        #[arg(long)]
        lenient: bool,
        /// Output format (`text`, `json`, or `markdown`).
        #[arg(short, long, value_enum, default_value = "text")]
        format: OutputFormat,
    },
    /// Resolve design tokens for a given modifier context and emit canonical JSON.
    Resolve {
        /// Optional path to `kento.toml`, directory, `.resolver.json`, or `.tokens.json` (auto-discovers if omitted).
        #[arg(short, long)]
        manifest: Option<PathBuf>,
        /// Modifier context override in `key=value` format (repeatable, e.g. `-c theme=dark`).
        #[arg(short = 'c', long = "context")]
        contexts: Vec<String>,
        /// Downgrade non-structural DTCG strictness violations to warnings.
        #[arg(long)]
        lenient: bool,
        /// Optional file path to write resolved JSON instead of stdout.
        #[arg(short, long)]
        output: Option<PathBuf>,
    },
    /// Compile design tokens into all configured target outputs.
    Build {
        /// Optional path to `kento.toml`, directory, `.resolver.json`, or `.tokens.json` (auto-discovers if omitted).
        #[arg(short, long)]
        manifest: Option<PathBuf>,
        /// Modifier context override in `key=value` format (repeatable, e.g. `-c theme=dark`).
        #[arg(short = 'c', long = "context")]
        contexts: Vec<String>,
        /// Downgrade non-structural DTCG strictness violations to warnings.
        #[arg(long)]
        lenient: bool,
        /// Verify generated outputs match files on disk without writing (exits non-zero on drift).
        #[arg(long)]
        check: bool,
        /// Output format for `--check` (`text` or `json`).
        #[arg(short, long, value_enum, default_value = "text")]
        format: OutputFormat,
    },
    /// Inspect a token's resolved value, alias chain, provenance, and dependents.
    Inspect {
        /// Dot-separated token path (e.g. color.button.primary.background).
        token: String,
        /// Optional path to `kento.toml`, directory, `.resolver.json`, or `.tokens.json` (auto-discovers if omitted).
        #[arg(short, long)]
        manifest: Option<PathBuf>,
        /// Modifier context override in `key=value` format (repeatable, e.g. `-c theme=dark`).
        #[arg(short = 'c', long = "context")]
        contexts: Vec<String>,
        /// Output format (`text` or `json`).
        #[arg(short, long, value_enum, default_value = "text")]
        format: OutputFormat,
    },
    /// Compute semantic diffs, blast radius, and suggested `SemVer` bump between two token sources.
    Diff {
        /// Base (older) kento.toml, directory, .resolver.json, or .tokens.json.
        base: PathBuf,
        /// Head (newer) kento.toml, directory, .resolver.json, or .tokens.json.
        head: PathBuf,
        /// Shared modifier context override applied to both base and head (`key=value`).
        #[arg(short = 'c', long = "context")]
        contexts: Vec<String>,
        /// Modifier context override applied only to base (`key=value`).
        #[arg(long = "base-context")]
        base_contexts: Vec<String>,
        /// Modifier context override applied only to head (`key=value`).
        #[arg(long = "head-context")]
        head_contexts: Vec<String>,
        /// Exit with status code 1 if any breaking change is detected (for CI gates).
        #[arg(long)]
        fail_on_breaking: bool,
        /// Output format (`text`, `json`, or `markdown`).
        #[arg(short, long, value_enum, default_value = "text")]
        format: OutputFormat,
    },
    /// Run built-in design system policy lints (deprecated references, unused primitives).
    Lint {
        /// Optional path to `kento.toml`, directory, `.resolver.json`, or `.tokens.json` (auto-discovers if omitted).
        #[arg(short, long)]
        manifest: Option<PathBuf>,
        /// Modifier context override in `key=value` format (repeatable).
        #[arg(short = 'c', long = "context")]
        contexts: Vec<String>,
        /// Treat warnings as errors (exit non-zero).
        #[arg(long)]
        deny_warnings: bool,
        /// Output format (`text`, `json`, or `markdown`).
        #[arg(short, long, value_enum, default_value = "text")]
        format: OutputFormat,
    },
    /// Canonically format DTCG 2025.10 JSON documents in the project.
    Format {
        /// Optional path to `kento.toml`, directory, `.resolver.json`, or `.tokens.json` (auto-discovers if omitted).
        #[arg(short, long)]
        manifest: Option<PathBuf>,
        /// Check whether files are formatted without writing changes (exits 1 if unformatted).
        #[arg(long)]
        check: bool,
    },
    /// Mechanically autofix real-world DTCG spec deviations (short hex, legacy hex, typography quirks, missing $type).
    Fix {
        /// Optional path to `kento.toml`, directory, `.resolver.json`, or `.tokens.json` (auto-discovers if omitted).
        #[arg(short, long)]
        manifest: Option<PathBuf>,
        /// Report proposed fixes without modifying files (exits 1 if any file needs fixing).
        #[arg(long)]
        check: bool,
        /// Preview proposed fixes without writing files (exits 0).
        #[arg(long)]
        dry_run: bool,
        /// Output format (`text` or `json`).
        #[arg(short, long, value_enum, default_value = "text")]
        format: OutputFormat,
    },
    /// Watch token and resolver files and rebuild automatically on content change.
    Watch {
        /// Optional path to `kento.toml`, directory, `.resolver.json`, or `.tokens.json` (auto-discovers if omitted).
        #[arg(short, long)]
        manifest: Option<PathBuf>,
        /// Modifier context override in `key=value` format (repeatable).
        #[arg(short = 'c', long = "context")]
        contexts: Vec<String>,
        /// Polling interval in milliseconds.
        #[arg(long, default_value_t = 250)]
        interval_ms: u64,
    },
    /// Start an MCP (Model Context Protocol) JSON-RPC 2.0 server over stdio for AI agents.
    Mcp {
        /// Optional path to `kento.toml`, directory, `.resolver.json`, or `.tokens.json` (auto-discovers if omitted).
        #[arg(short, long)]
        manifest: Option<PathBuf>,
    },
    /// Start the Kento Language Server (LSP) over stdio for VS Code, Cursor, Zed, and Neovim.
    Lsp {
        /// Optional path to kento.toml manifest for workspace cross-file resolution.
        #[arg(short, long)]
        manifest: Option<PathBuf>,
    },
    /// Generate a self-contained static HTML design token catalog.
    Docs {
        /// Optional path to `kento.toml`, directory, `.resolver.json`, or `.tokens.json` (auto-discovers if omitted).
        #[arg(short, long)]
        manifest: Option<PathBuf>,
        /// Modifier context override in `key=value` format (repeatable).
        #[arg(short = 'c', long = "context")]
        contexts: Vec<String>,
        /// Output HTML file path.
        #[arg(short, long, default_value = "dist/docs/index.html")]
        output: PathBuf,
    },
    /// Run declarative token assertions (context parity, WCAG contrast, required contracts).
    Test {
        /// Optional path to `kento.toml`, directory, `.resolver.json`, or `.tokens.json` (auto-discovers if omitted).
        #[arg(short, long)]
        manifest: Option<PathBuf>,
        /// Restrict tests to a specific modifier context (`key=value`, repeatable).
        #[arg(short = 'c', long = "context")]
        contexts: Vec<String>,
        /// Output format (`text`, `json`, or `markdown`).
        #[arg(short, long, value_enum, default_value = "text")]
        format: OutputFormat,
    },
    /// Import Figma Variables, Tokens Studio, CSS custom properties, or Style Dictionary into DTCG 2025.10 files.
    Import {
        /// Source format (`figma`, `tokens-studio`, `css`, or `style-dictionary`).
        #[arg(value_enum)]
        source: ImportSource,
        /// Path to the input JSON/CSS file (or `-` for stdin).
        input: PathBuf,
        /// Destination directory where `kento.toml`, `system.resolver.json`, and `tokens/` will be written.
        #[arg(short, long, default_value = ".")]
        out: PathBuf,
        /// Classify by words and Figma scopes (`css` and `figma` only). Names are read as
        /// whole words, so `lightweight`, `bandwidth` or `resize/handle` are not a font
        /// weight or a length, while `zIndex` and `fontFamily` are read like `z-index` and
        /// `font-family`. A Figma variable's scopes decide before its name, effect and
        /// paragraph-indent scopes are lengths, and variables linked by aliases get one
        /// type. Off by default: without it an import types every token as it always has.
        #[arg(long)]
        roles: bool,
        /// `tokens-studio` only: the child key that stands for a group's `$root` token in
        /// the document, as written by `kento export tokens-studio --root-key <NAME>`. A
        /// token at that key becomes `$root` again, and references to it follow.
        #[arg(long, value_name = "NAME")]
        root_key: Option<String>,
    },
    /// Export resolved Kento tokens to an external design tool format (`figma` or `tokens-studio`).
    Export {
        /// Target format (`figma` or `tokens-studio`).
        #[arg(value_enum)]
        target: ExportTarget,
        /// Optional path to `kento.toml`, directory, `.resolver.json`, or `.tokens.json` (auto-discovers if omitted).
        #[arg(short, long)]
        manifest: Option<PathBuf>,
        /// Modifier context override (`key=value`, repeatable).
        #[arg(short = 'c', long = "context")]
        contexts: Vec<String>,
        /// Include all modes from the primary resolver modifier.
        #[arg(long)]
        all_contexts: bool,
        /// Preserve direct token aliases as Figma `VARIABLE_ALIAS` entries.
        #[arg(long)]
        preserve_references: bool,
        /// Optional output file path (writes to stdout if omitted).
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// `tokens-studio` only: write every `$root` token as this child key of its group
        /// (`color.blue.$root` as `color.blue.DEFAULT` for `--root-key DEFAULT`), with
        /// references to match. Tokens Studio has no token that is also a group, so without
        /// it a `$root` beside child tokens fails the export. Import the document with the
        /// same `--root-key` to get `$root` back.
        #[arg(long, value_name = "NAME")]
        root_key: Option<String>,
    },
    /// Audit application source code against the resolved Kento token graph.
    Audit {
        /// Optional path to `kento.toml`, directory, `.resolver.json`, or `.tokens.json` (auto-discovers if omitted).
        #[arg(short, long)]
        manifest: Option<PathBuf>,
        /// Modifier context override in `key=value` format (repeatable).
        #[arg(short = 'c', long = "context")]
        contexts: Vec<String>,
        /// Override source file globs to scan (repeatable, e.g. `--include "src/**/*.tsx"`).
        #[arg(long)]
        include: Vec<String>,
        /// Report resolved tokens not referenced anywhere in the scanned source files.
        #[arg(long)]
        unused: bool,
        /// Path to a baseline JSON file to suppress existing findings (ratchet mode).
        #[arg(long)]
        baseline: Option<PathBuf>,
        /// Write all current findings into a baseline JSON file and exit 0.
        #[arg(long)]
        write_baseline: Option<PathBuf>,
        /// Output format (`text`, `json`, `sarif`, or `markdown`).
        #[arg(short, long, value_enum, default_value = "text")]
        format: AuditFormat,
    },
    /// Scaffold, hash, and verify portable external `.wasm` plugins.
    Plugin {
        #[command(subcommand)]
        action: PluginCommand,
    },
}

#[allow(clippy::too_many_lines)]
fn main() -> ExitCode {
    let cli = Cli::parse();

    match cli.command {
        Command::Init { name } => run_init(&name),
        Command::Check {
            manifest,
            contexts,
            lenient,
            format,
        } => run_check(manifest.as_deref(), &contexts, lenient, format),
        Command::Resolve {
            manifest,
            contexts,
            lenient,
            output,
        } => run_resolve(manifest.as_deref(), &contexts, lenient, output.as_deref()),
        Command::Build {
            manifest,
            contexts,
            lenient,
            check,
            format,
        } => run_build(manifest.as_deref(), &contexts, lenient, check, format),
        Command::Inspect {
            token,
            manifest,
            contexts,
            format,
        } => run_inspect(&token, manifest.as_deref(), &contexts, format),
        Command::Diff {
            base,
            head,
            contexts,
            base_contexts,
            head_contexts,
            fail_on_breaking,
            format,
        } => run_diff(
            &base,
            &head,
            &contexts,
            &base_contexts,
            &head_contexts,
            fail_on_breaking,
            format,
        ),
        Command::Lint {
            manifest,
            contexts,
            deny_warnings,
            format,
        } => run_lint(manifest.as_deref(), &contexts, deny_warnings, format),
        Command::Format { manifest, check } => run_format(manifest.as_deref(), check),
        Command::Fix {
            manifest,
            check,
            dry_run,
            format,
        } => run_fix(manifest.as_deref(), check, dry_run, format),
        Command::Watch {
            manifest,
            contexts,
            interval_ms,
        } => run_watch(manifest.as_deref(), &contexts, interval_ms),
        Command::Mcp { manifest } => run_mcp(manifest.as_deref()),
        Command::Lsp { manifest } => run_lsp(manifest),
        Command::Docs {
            manifest,
            contexts,
            output,
        } => run_docs(manifest.as_deref(), &contexts, &output),
        Command::Test {
            manifest,
            contexts,
            format,
        } => run_test(manifest.as_deref(), &contexts, format),
        Command::Import {
            source,
            input,
            out,
            roles,
            root_key,
        } => run_import(
            source,
            &input,
            &out,
            ImportOptions::with_roles(roles),
            root_key.as_deref(),
        ),
        Command::Export {
            target,
            manifest,
            contexts,
            all_contexts,
            preserve_references,
            output,
            root_key,
        } => run_export(
            target,
            manifest.as_deref(),
            &contexts,
            all_contexts,
            preserve_references,
            output.as_deref(),
            root_key.as_deref(),
        ),
        Command::Audit {
            manifest,
            contexts,
            include,
            unused,
            baseline,
            write_baseline,
            format,
        } => run_audit(
            manifest.as_deref(),
            &contexts,
            &include,
            unused,
            baseline.as_deref(),
            write_baseline.as_deref(),
            format,
        ),
        Command::Plugin { action } => run_plugin(action),
    }
}

fn parse_contexts(raw: &[String]) -> Result<BTreeMap<String, String>, ExitCode> {
    let mut map = BTreeMap::new();
    for entry in raw {
        let Some((k, v)) = entry.split_once('=') else {
            eprintln!("error: invalid --context '{entry}'; expected 'key=value'");
            return Err(ExitCode::FAILURE);
        };
        if k.trim().is_empty() || v.trim().is_empty() {
            eprintln!("error: invalid --context '{entry}'; key and value cannot be empty");
            return Err(ExitCode::FAILURE);
        }
        map.insert(k.trim().to_owned(), v.trim().to_owned());
    }
    Ok(map)
}

fn run_init(name: &str) -> ExitCode {
    let manifest_path = Path::new("kento.toml");
    if manifest_path.exists() {
        eprintln!("error: kento.toml already exists in this directory");
        return ExitCode::FAILURE;
    }

    let manifest = format!(
        r#"[project]
name = "{name}"
spec = "2025.10"
resolver = "system.resolver.json"

[targets.css]
plugin = "css"
output = "dist/css/tokens.css"
preserve_references = true
contexts = true

[targets.typescript]
plugin = "typescript"
output = "dist/typescript/tokens.ts"

[targets.json]
plugin = "json"
output = "dist/json/tokens.resolved.json"

[validation]
strict = true
"#
    );

    let resolver_doc = r##"{
  "version": "2025.10",
  "sets": {
    "primitives": {
      "sources": [
        { "$ref": "tokens/primitives.tokens.json" }
      ]
    }
  },
  "resolutionOrder": [
    { "$ref": "#/sets/primitives" }
  ]
}
"##;

    let starter_tokens = r##"{
  "color": {
    "$type": "color",
    "brand": {
      "primary": {
        "$description": "Primary brand accent color",
        "$value": {
          "colorSpace": "srgb",
          "components": [0.145, 0.388, 0.922],
          "hex": "#2563EB"
        }
      }
    }
  }
}
"##;

    if let Err(err) = std::fs::create_dir_all("tokens") {
        eprintln!("error: failed to create tokens directory: {err}");
        return ExitCode::FAILURE;
    }
    if let Err(err) = std::fs::write(manifest_path, manifest) {
        eprintln!("error: failed to write kento.toml: {err}");
        return ExitCode::FAILURE;
    }
    if let Err(err) = std::fs::write("system.resolver.json", resolver_doc) {
        eprintln!("error: failed to write system.resolver.json: {err}");
        return ExitCode::FAILURE;
    }
    if let Err(err) = std::fs::write("tokens/primitives.tokens.json", starter_tokens) {
        eprintln!("error: failed to write starter token file: {err}");
        return ExitCode::FAILURE;
    }

    println!("Initialized Kento project '{name}'.");
    println!("  Created kento.toml");
    println!("  Created system.resolver.json");
    println!("  Created tokens/primitives.tokens.json");
    ExitCode::SUCCESS
}

fn load_and_check(
    manifest: Option<&Path>,
    raw_contexts: &[String],
) -> Result<(Config, PathBuf, CheckOutput), ExitCode> {
    load_and_check_with_options(manifest, raw_contexts, false)
}

fn load_and_check_with_options(
    manifest: Option<&Path>,
    raw_contexts: &[String],
    lenient: bool,
) -> Result<(Config, PathBuf, CheckOutput), ExitCode> {
    load_prepared(manifest, raw_contexts, lenient)
        .map(|(config, dir, output, _)| (config, dir, output))
}

fn load_prepared(
    manifest: Option<&Path>,
    raw_contexts: &[String],
    lenient: bool,
) -> Result<
    (
        Config,
        PathBuf,
        CheckOutput,
        Option<kento_resolver::PreparedResolver<'static>>,
    ),
    ExitCode,
> {
    let contexts = parse_contexts(raw_contexts)?;
    let (mut config, base_dir) = match Config::load_or_discover(manifest) {
        Ok(pair) => pair,
        Err(err) => {
            eprintln!("error: {err}");
            return Err(ExitCode::FAILURE);
        }
    };
    if lenient {
        config.validation.strict = false;
    }

    let session = kento_compiler::load_target_resolver(&config, &base_dir);
    let output = if let Some(session) = &session {
        session.resolve(&contexts, config.validation.strict).into()
    } else {
        match check_project(&config, &base_dir, &contexts) {
            Ok(o) => o,
            Err(err) => {
                eprintln!("error: {err}");
                return Err(ExitCode::FAILURE);
            }
        }
    };
    Ok((config, base_dir, output, session))
}

#[derive(Serialize)]
struct CheckReport<'a> {
    ok: bool,
    loaded_files: usize,
    token_count: usize,
    resolved_count: usize,
    active_contexts: &'a BTreeMap<String, String>,
    errors: usize,
    warnings: usize,
    diagnostics: &'a [kento_core::Diagnostic],
}

fn run_check(
    manifest: Option<&Path>,
    contexts: &[String],
    lenient: bool,
    format: OutputFormat,
) -> ExitCode {
    let Ok((_config, _base_dir, output)) = load_and_check_with_options(manifest, contexts, lenient)
    else {
        return ExitCode::FAILURE;
    };

    let errors = output.error_count();
    let warnings = output.warning_count();

    match format {
        OutputFormat::Json => {
            let report = CheckReport {
                ok: errors == 0,
                loaded_files: output.loaded_files,
                token_count: output.graph.len(),
                resolved_count: output.resolved.len(),
                active_contexts: &output.active_contexts,
                errors,
                warnings,
                diagnostics: &output.diagnostics,
            };
            if let Ok(json) = serde_json::to_string_pretty(&report) {
                println!("{json}");
            }
        }
        OutputFormat::Markdown => {
            print!("{}", render_lint_markdown(&output.diagnostics));
        }
        OutputFormat::Text => {
            let in_gh = std::env::var("GITHUB_ACTIONS").is_ok_and(|v| v == "true");
            for diag in &output.diagnostics {
                eprintln!("{diag}");
                if in_gh && let Some(src) = &diag.source {
                    let level = match diag.severity {
                        Severity::Error => "error",
                        Severity::Warning => "warning",
                        Severity::Info => "notice",
                    };
                    if let Some(sp) = diag.span {
                        println!(
                            "::{level} file={},line={},col={}::[{}] {}",
                            src.display(),
                            sp.line,
                            sp.column,
                            diag.code,
                            diag.message
                        );
                    } else {
                        println!(
                            "::{level} file={}::[{}] {}",
                            src.display(),
                            diag.code,
                            diag.message
                        );
                    }
                }
            }
            println!("Loaded {} token document(s)", output.loaded_files);
            if !output.active_contexts.is_empty() {
                let ctx_list: Vec<String> = output
                    .active_contexts
                    .iter()
                    .map(|(k, v)| format!("{k}={v}"))
                    .collect();
                println!("Contexts: {}", ctx_list.join(", "));
            }
            println!("Validated {} token(s)", output.graph.len());
            println!("Resolved {} token(s)", output.resolved.len());

            if errors > 0 {
                eprintln!("Check failed · {errors} error(s) · {warnings} warning(s)");
            } else {
                println!("Check passed · 0 errors · {warnings} warning(s)");
            }
        }
    }

    if errors > 0 {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

#[derive(Serialize)]
struct ResolvePayload<'a> {
    spec: &'a str,
    active_contexts: &'a BTreeMap<String, String>,
    tokens: &'a BTreeMap<TokenPath, kento_resolver::ResolvedToken>,
}

fn run_resolve(
    manifest: Option<&Path>,
    contexts: &[String],
    lenient: bool,
    output_path: Option<&Path>,
) -> ExitCode {
    let Ok((config, _base_dir, output)) = load_and_check_with_options(manifest, contexts, lenient)
    else {
        return ExitCode::FAILURE;
    };

    for diag in &output.diagnostics {
        eprintln!("{diag}");
    }

    if output.error_count() > 0 {
        eprintln!("Resolve aborted · {} error(s)", output.error_count());
        return ExitCode::FAILURE;
    }

    let payload = ResolvePayload {
        spec: &config.project.spec,
        active_contexts: &output.active_contexts,
        tokens: &output.resolved,
    };

    let Ok(json) = serde_json::to_string_pretty(&payload) else {
        eprintln!("error: failed to serialize resolved tokens");
        return ExitCode::FAILURE;
    };

    if let Some(dest) = output_path {
        if let Some(parent) = dest.parent()
            && !parent.as_os_str().is_empty()
            && let Err(err) = std::fs::create_dir_all(parent)
        {
            eprintln!("error: failed to create output directory: {err}");
            return ExitCode::FAILURE;
        }
        if let Err(err) = std::fs::write(dest, json) {
            eprintln!("error: failed to write '{}': {err}", dest.display());
            return ExitCode::FAILURE;
        }
        println!("Wrote resolved tokens to {}", dest.display());
    } else {
        println!("{json}");
    }

    ExitCode::SUCCESS
}

/// `true` when the selected input carries no `[targets]` of its own, so the build runs the
/// zero-config defaults. Mirrors `Config::load_or_discover`: an explicit token or resolver
/// file ignores a `kento.toml` that happens to sit next to it.
fn uses_default_targets(manifest: Option<&Path>) -> bool {
    match manifest {
        None => !Path::new("kento.toml").is_file(),
        Some(path) if path.is_dir() => !path.join("kento.toml").is_file(),
        Some(path) => !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("toml")),
    }
}

/// Prints a generation error. With default targets, collision messages explain that instead
/// of pointing at a `[targets.<id>]` table the user never wrote.
fn report_generate_error(err: kento_compiler::CompileError, manifest: Option<&Path>) {
    match err {
        kento_compiler::CompileError::Collisions(report) if uses_default_targets(manifest) => {
            eprintln!("error: {}", report.for_implicit_targets());
        }
        err => eprintln!("error: {err}"),
    }
}

fn selected_contexts(raw_contexts: &[String]) -> BTreeMap<String, String> {
    raw_contexts
        .iter()
        .filter_map(|raw| raw.split_once('='))
        .map(|(axis, context)| (axis.trim().to_owned(), context.trim().to_owned()))
        .collect()
}

/// Prints the check diagnostics. Errors of a snapshot selected with `--context` are left to
/// [`report_selected_context_failure`], which prints them once with their axis and context.
fn print_diagnostics(raw_contexts: &[String], output: &CheckOutput) {
    let via_report = !selected_contexts(raw_contexts).is_empty();
    for diag in &output.diagnostics {
        if !(via_report && diag.severity == Severity::Error) {
            eprintln!("{diag}");
        }
    }
}

/// When the snapshot selected with `--context` has errors, says which axis and context that
/// was (the resolver diagnostics alone do not name it).
fn report_selected_context_failure(raw_contexts: &[String], output: &CheckOutput) {
    let varied = selected_contexts(raw_contexts);
    if varied.is_empty() || output.error_count() == 0 {
        return;
    }
    let diagnostics = output
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .map(ToString::to_string)
        .collect();
    let failure = ContextFailure {
        varied,
        diagnostics,
        targets: BTreeSet::new(),
    };
    eprintln!("error: {}", ContextFailureReport(vec![failure]));
}

fn run_build(
    manifest: Option<&Path>,
    contexts: &[String],
    lenient: bool,
    check_mode: bool,
    format: OutputFormat,
) -> ExitCode {
    let Ok((config, base_dir, output, session)) = load_prepared(manifest, contexts, lenient) else {
        return ExitCode::FAILURE;
    };

    print_diagnostics(contexts, &output);

    let errors = output.error_count();
    let warnings = output.warning_count();
    if errors > 0 {
        report_selected_context_failure(contexts, &output);
        eprintln!("Build aborted · {errors} error(s) · {warnings} warning(s)");
        return ExitCode::FAILURE;
    }

    let build = match kento_compiler::build_prepared_targets(
        &config,
        &output,
        Some(&base_dir),
        session.as_ref(),
    ) {
        Ok(build) => build,
        Err(err) => {
            report_generate_error(err, manifest);
            return ExitCode::FAILURE;
        }
    };
    let generated = &build.files;

    if check_mode {
        if let Err(err) = check_existing_outputs(&build) {
            report_generate_error(err, manifest);
            return ExitCode::FAILURE;
        }
        let report = check_outputs_on_disk(generated);
        match format {
            OutputFormat::Json => {
                if let Ok(json) = serde_json::to_string_pretty(&report) {
                    println!("{json}");
                }
            }
            OutputFormat::Text | OutputFormat::Markdown => {
                for f in &report.files {
                    match f.status {
                        DriftStatus::UpToDate => println!("  [OK]      {}", f.path.display()),
                        DriftStatus::Stale => eprintln!("  [STALE]   {}", f.path.display()),
                        DriftStatus::Missing => eprintln!("  [MISSING] {}", f.path.display()),
                    }
                }
                if report.ok {
                    println!(
                        "Build check passed · {} file(s) up to date",
                        report.up_to_date
                    );
                } else {
                    eprintln!(
                        "Build check failed · {} stale · {} missing · run 'kento build' to regenerate",
                        report.stale, report.missing
                    );
                }
            }
        }
        return if report.ok {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }

    if let Err(err) = write_build(&build) {
        report_generate_error(err, manifest);
        return ExitCode::FAILURE;
    }

    println!("Loaded {} token document(s)", output.loaded_files);
    if !output.active_contexts.is_empty() {
        let ctx_list: Vec<String> = output
            .active_contexts
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect();
        println!("Contexts: {}", ctx_list.join(", "));
    }
    println!("Validated {} token(s)", output.graph.len());
    for file in generated {
        println!("Generated {}", file.path.display());
    }
    for note in &build.notes {
        println!("{note}");
    }
    println!("Build successful · 0 errors · {warnings} warning(s)");
    ExitCode::SUCCESS
}

#[allow(clippy::too_many_lines)]
fn run_audit(
    manifest_arg: Option<&Path>,
    contexts: &[String],
    include_globs: &[String],
    report_unused: bool,
    baseline_arg: Option<&Path>,
    write_baseline_arg: Option<&Path>,
    format: AuditFormat,
) -> ExitCode {
    let Ok((config, base_dir, check)) = load_and_check(manifest_arg, contexts) else {
        return ExitCode::FAILURE;
    };

    if check.error_count() > 0 {
        for diag in &check.diagnostics {
            eprintln!("{diag}");
        }
        eprintln!("Audit aborted · {} token error(s)", check.error_count());
        return ExitCode::FAILURE;
    }

    let Ok(audit_manifest) =
        build_audit_manifest(&config, &check, &base_dir).map_err(|err| eprintln!("error: {err}"))
    else {
        return ExitCode::FAILURE;
    };
    let sources = discover_audit_sources(&base_dir, &audit_manifest, include_globs);

    let baseline_path = baseline_arg
        .map(Path::to_path_buf)
        .or_else(|| config.audit.baseline.as_ref().map(|p| base_dir.join(p)));

    let baseline = if write_baseline_arg.is_some() {
        None
    } else if let Some(path) = &baseline_path {
        if path.exists() {
            if let Some(b) = std::fs::read_to_string(path)
                .ok()
                .and_then(|raw| serde_json::from_str::<AuditBaseline>(&raw).ok())
            {
                Some(b)
            } else {
                eprintln!("error: failed to load audit baseline '{}'", path.display());
                return ExitCode::FAILURE;
            }
        } else if baseline_arg.is_some() {
            eprintln!("error: audit baseline '{}' not found", path.display());
            return ExitCode::FAILURE;
        } else {
            None
        }
    } else {
        None
    };

    let report = audit_sources(
        &audit_manifest,
        &sources,
        &AuditOptions {
            report_unused,
            baseline,
        },
    );

    if let Some(dest) = write_baseline_arg {
        let baseline_doc = AuditBaseline::from_findings(&report.findings);
        if let Some(parent) = dest.parent()
            && !parent.as_os_str().is_empty()
            && let Err(err) = std::fs::create_dir_all(parent)
        {
            eprintln!("error: failed to create baseline directory: {err}");
            return ExitCode::FAILURE;
        }
        match serde_json::to_string_pretty(&baseline_doc) {
            Ok(json) => {
                if let Err(err) = std::fs::write(dest, format!("{json}\n")) {
                    eprintln!(
                        "error: failed to write baseline '{}': {err}",
                        dest.display()
                    );
                    return ExitCode::FAILURE;
                }
                println!(
                    "Wrote audit baseline ({} entries) to {}",
                    baseline_doc.entries.len(),
                    dest.display()
                );
                return ExitCode::SUCCESS;
            }
            Err(err) => {
                eprintln!("error: failed to serialize baseline: {err}");
                return ExitCode::FAILURE;
            }
        }
    }

    match format {
        AuditFormat::Json => {
            if let Ok(json) = serde_json::to_string_pretty(&report) {
                println!("{json}");
            }
        }
        AuditFormat::Sarif => {
            let sarif = render_audit_sarif(&report);
            if let Ok(json) = serde_json::to_string_pretty(&sarif) {
                println!("{json}");
            }
        }
        AuditFormat::Markdown => {
            print!("{}", render_audit_markdown(&report));
        }
        AuditFormat::Text => {
            print!("{}", render_audit_text(&report));
        }
    }

    if report.ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

#[derive(Serialize)]
struct InspectReport<'a> {
    path: &'a TokenPath,
    active_contexts: &'a BTreeMap<String, String>,
    resolved: Option<&'a kento_resolver::ResolvedToken>,
    direct_dependencies: Vec<&'a TokenPath>,
    transitive_dependents: Vec<TokenPath>,
}

fn run_inspect(
    token: &str,
    manifest: Option<&Path>,
    contexts: &[String],
    format: OutputFormat,
) -> ExitCode {
    let Ok((_config, _base_dir, output)) = load_and_check(manifest, contexts) else {
        return ExitCode::FAILURE;
    };

    let path = match TokenPath::parse(token) {
        Ok(p) => p,
        Err(err) => {
            eprintln!("error: invalid token path '{token}': {err}");
            return ExitCode::FAILURE;
        }
    };

    let Some(node) = output.graph.get(&path) else {
        eprintln!("error: token '{path}' not found");
        return ExitCode::FAILURE;
    };

    let dependents: Vec<TokenPath> = output
        .graph
        .transitive_dependents(&path)
        .into_iter()
        .collect();
    let dependencies: Vec<&TokenPath> = output
        .graph
        .dependencies_of(&path)
        .map_or_default(|s| s.iter().collect());

    match format {
        OutputFormat::Json => {
            let report = InspectReport {
                path: &path,
                active_contexts: &output.active_contexts,
                resolved: output.resolved.get(&path),
                direct_dependencies: dependencies,
                transitive_dependents: dependents,
            };
            if let Ok(json) = serde_json::to_string_pretty(&report) {
                println!("{json}");
            }
        }
        OutputFormat::Text | OutputFormat::Markdown => {
            println!("{path}");
            if !output.active_contexts.is_empty() {
                let ctx_list: Vec<String> = output
                    .active_contexts
                    .iter()
                    .map(|(k, v)| format!("{k}={v}"))
                    .collect();
                println!("  contexts:    {}", ctx_list.join(", "));
            }
            if let Some(resolved) = output.resolved.get(&path) {
                if let Some(t) = &resolved.token_type {
                    println!("  type:        {t}");
                }
                println!(
                    "  resolved:    {}",
                    serde_json::to_string(&resolved.value).unwrap_or_default()
                );
                if !resolved.alias_chain.is_empty() {
                    let chain: Vec<&str> =
                        resolved.alias_chain.iter().map(TokenPath::as_str).collect();
                    println!("  aliases:     {}", chain.join(" -> "));
                }
            }
            if let Some(desc) = &node.description {
                println!("  description: {desc}");
            }
            if let Some(src) = &node.source {
                println!("  source:      {}", src.display());
            }
            println!("  dependents:  {}", dependents.len());
            for dep in dependents {
                println!("    - {dep}");
            }
        }
    }

    ExitCode::SUCCESS
}

fn run_diff(
    base_path: &Path,
    head_path: &Path,
    shared_contexts: &[String],
    base_only: &[String],
    head_only: &[String],
    fail_on_breaking: bool,
    format: OutputFormat,
) -> ExitCode {
    let Ok(shared) = parse_contexts(shared_contexts) else {
        return ExitCode::FAILURE;
    };
    let Ok(base_extra) = parse_contexts(base_only) else {
        return ExitCode::FAILURE;
    };
    let Ok(head_extra) = parse_contexts(head_only) else {
        return ExitCode::FAILURE;
    };

    let mut base_ctx = shared.clone();
    base_ctx.extend(base_extra);
    let mut head_ctx = shared;
    head_ctx.extend(head_extra);

    let base = match load_snapshot(base_path, &base_ctx, false) {
        Ok(s) => s,
        Err(err) => {
            eprintln!("error loading base '{}': {err}", base_path.display());
            return ExitCode::FAILURE;
        }
    };
    let head = match load_snapshot(head_path, &head_ctx, false) {
        Ok(s) => s,
        Err(err) => {
            eprintln!("error loading head '{}': {err}", head_path.display());
            return ExitCode::FAILURE;
        }
    };

    if base.error_count() > 0 || head.error_count() > 0 {
        for diag in &base.diagnostics {
            eprintln!("base {diag}");
        }
        for diag in &head.diagnostics {
            eprintln!("head {diag}");
        }
        eprintln!(
            "Diff aborted · base has {} error(s), head has {} error(s)",
            base.error_count(),
            head.error_count()
        );
        return ExitCode::FAILURE;
    }

    let report = diff_snapshots(&base.graph, &base.resolved, &head.resolved);

    match format {
        OutputFormat::Json => {
            if let Ok(json) = serde_json::to_string_pretty(&report) {
                println!("{json}");
            }
        }
        OutputFormat::Markdown => {
            print!(
                "{}",
                render_diff_markdown(
                    &base_path.display().to_string(),
                    &head_path.display().to_string(),
                    &report
                )
            );
        }
        OutputFormat::Text => print_diff_text(base_path, head_path, &report),
    }

    if fail_on_breaking && report.has_breaking() {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

fn print_diff_text(base_path: &Path, head_path: &Path, report: &kento_compiler::SemanticDiff) {
    println!(
        "Design system diff: {} -> {}",
        base_path.display(),
        head_path.display()
    );
    println!(
        "  Breaking: {} · Added: {} · Modified: {} · Removed: {} · Deprecated: {}",
        report.summary.breaking,
        report.summary.added,
        report.summary.modified,
        report.summary.removed,
        report.summary.deprecated
    );
    for change in &report.changes {
        match &change.kind {
            TokenChangeKind::Removed {
                dependent_count, ..
            } => println!(
                "  [BREAKING] {} — removed ({dependent_count} dependent token(s))",
                change.path
            ),
            TokenChangeKind::TypeChanged {
                old_type,
                new_type,
                dependent_count,
                ..
            } => println!(
                "  [BREAKING] {} — type changed {:?} -> {:?} ({dependent_count} dependent token(s))",
                change.path, old_type, new_type
            ),
            TokenChangeKind::Added { token_type, .. } => {
                println!("  [ADDED]    {} ({:?})", change.path, token_type);
            }
            TokenChangeKind::ValueChanged {
                dependent_count, ..
            } => println!(
                "  [MODIFIED] {} — value changed ({dependent_count} dependent token(s))",
                change.path
            ),
            TokenChangeKind::Deprecated {
                reason,
                dependent_count,
            } => {
                let msg = reason.as_deref().unwrap_or("marked deprecated");
                println!(
                    "  [DEPREC.]  {} — {msg} ({dependent_count} dependent token(s))",
                    change.path
                );
            }
            TokenChangeKind::Undeprecated => {
                println!("  [RESTORED] {} — deprecation removed", change.path);
            }
        }
    }
    println!("Suggested release bump: {}", report.suggested_bump);
}

fn run_lint(
    manifest: Option<&Path>,
    contexts: &[String],
    deny_warnings: bool,
    format: OutputFormat,
) -> ExitCode {
    let Ok((config, base_dir, output)) = load_and_check(manifest, contexts) else {
        return ExitCode::FAILURE;
    };

    let lint_diags = run_project_lints(&config, &base_dir, &output.graph, &output.resolved);
    let mut all_diags = output.diagnostics;
    all_diags.extend(lint_diags);

    let errors = all_diags
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .count();
    let warnings = all_diags
        .iter()
        .filter(|d| d.severity == Severity::Warning)
        .count();
    let infos = all_diags
        .iter()
        .filter(|d| d.severity == Severity::Info)
        .count();

    match format {
        OutputFormat::Json => {
            if let Ok(json) = serde_json::to_string_pretty(&all_diags) {
                println!("{json}");
            }
        }
        OutputFormat::Markdown => {
            print!("{}", render_lint_markdown(&all_diags));
        }
        OutputFormat::Text => {
            for diag in &all_diags {
                println!("{diag}");
            }
            println!("Lint complete · {errors} error(s) · {warnings} warning(s) · {infos} info(s)");
        }
    }

    if errors > 0 || (deny_warnings && warnings > 0) {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

fn run_format(manifest: Option<&Path>, check_only: bool) -> ExitCode {
    let (config, base_dir) = match Config::load_or_discover(manifest) {
        Ok(pair) => pair,
        Err(err) => {
            eprintln!("error: {err}");
            return ExitCode::FAILURE;
        }
    };

    let files = discover_project_json_files(&config, &base_dir);
    let mut changed = 0usize;

    for file in &files {
        let raw = match std::fs::read_to_string(file) {
            Ok(s) => s,
            Err(err) => {
                eprintln!("error: failed to read '{}': {err}", file.display());
                return ExitCode::FAILURE;
            }
        };
        let formatted = match format_dtcg_str(&raw) {
            Ok(s) => s,
            Err(err) => {
                eprintln!("error: failed to format '{}': {err}", file.display());
                return ExitCode::FAILURE;
            }
        };

        if raw != formatted {
            changed += 1;
            if check_only {
                println!("Would format {}", file.display());
            } else if let Err(err) = std::fs::write(file, formatted) {
                eprintln!("error: failed to write '{}': {err}", file.display());
                return ExitCode::FAILURE;
            } else {
                println!("Formatted {}", file.display());
            }
        }
    }

    if check_only {
        if changed > 0 {
            eprintln!("{changed} file(s) need formatting");
            ExitCode::FAILURE
        } else {
            println!("All {} file(s) properly formatted", files.len());
            ExitCode::SUCCESS
        }
    } else {
        println!("Checked {} file(s) · {} formatted", files.len(), changed);
        ExitCode::SUCCESS
    }
}

#[derive(Serialize)]
struct FixFileReport {
    path: String,
    changed: bool,
    changes: Vec<FixChange>,
}

#[derive(Serialize)]
struct FixReportPayload {
    ok: bool,
    checked_files: usize,
    changed_files: usize,
    total_changes: usize,
    files: Vec<FixFileReport>,
}

fn run_fix(
    manifest: Option<&Path>,
    check_only: bool,
    dry_run: bool,
    format: OutputFormat,
) -> ExitCode {
    let (config, base_dir) = match Config::load_or_discover(manifest) {
        Ok(pair) => pair,
        Err(err) => {
            eprintln!("error: {err}");
            return ExitCode::FAILURE;
        }
    };

    let files = discover_project_json_files(&config, &base_dir);
    let mut reports = Vec::new();
    let mut changed_files = 0usize;
    let mut total_changes = 0usize;
    let write_changes = !check_only && !dry_run;

    for file in &files {
        let raw = match std::fs::read_to_string(file) {
            Ok(s) => s,
            Err(err) => {
                eprintln!("error: failed to read '{}': {err}", file.display());
                return ExitCode::FAILURE;
            }
        };
        let res = match fix_dtcg_str(&raw) {
            Ok(r) => r,
            Err(err) => {
                eprintln!("error: failed to parse '{}': {err}", file.display());
                return ExitCode::FAILURE;
            }
        };

        if res.changed {
            changed_files += 1;
            total_changes += res.changes.len();
            if write_changes && let Err(err) = std::fs::write(file, &res.formatted) {
                eprintln!("error: failed to write '{}': {err}", file.display());
                return ExitCode::FAILURE;
            }
        }

        if res.changed || matches!(format, OutputFormat::Json) {
            reports.push(FixFileReport {
                path: file.display().to_string(),
                changed: res.changed,
                changes: res.changes,
            });
        }
    }

    match format {
        OutputFormat::Json => {
            let payload = FixReportPayload {
                ok: !(check_only && changed_files > 0),
                checked_files: files.len(),
                changed_files,
                total_changes,
                files: reports,
            };
            if let Ok(json) = serde_json::to_string_pretty(&payload) {
                println!("{json}");
            }
        }
        OutputFormat::Text | OutputFormat::Markdown => {
            for file_rep in &reports {
                let verb = if write_changes { "Fixed" } else { "Would fix" };
                println!(
                    "{verb} {} ({} change(s))",
                    file_rep.path,
                    file_rep.changes.len()
                );
                for ch in &file_rep.changes {
                    println!("  [{}] {}: {}", ch.rule, ch.token_path, ch.description);
                }
            }
            if check_only && changed_files > 0 {
                eprintln!(
                    "{changed_files} file(s) need fixing ({total_changes} change(s)) — run `kento fix`"
                );
            } else if dry_run {
                println!(
                    "Dry run · {} file(s) checked · {} file(s) would change ({total_changes} fix(es))",
                    files.len(),
                    changed_files
                );
            } else {
                println!(
                    "Checked {} file(s) · {} fixed ({total_changes} change(s))",
                    files.len(),
                    changed_files
                );
            }
        }
    }

    if check_only && changed_files > 0 {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

fn run_watch(manifest: Option<&Path>, contexts: &[String], interval_ms: u64) -> ExitCode {
    let interval = Duration::from_millis(interval_ms.max(50));
    let mut engine = WatchEngine::new();
    let watch_target = manifest.unwrap_or_else(|| Path::new("."));

    println!(
        "Watching '{}' (poll interval: {}ms) — press Ctrl+C to stop",
        watch_target.display(),
        interval.as_millis()
    );

    loop {
        let watched = collect_watch_paths(watch_target);
        let snap = snapshot_files(&watched);
        let diff = engine.step(snap);

        if diff.has_changes() {
            if engine.rebuild_count() > 1 {
                println!(
                    "\nChange detected ({} file(s)) — rebuilding (#{})...",
                    diff.total_changes(),
                    engine.rebuild_count()
                );
            }
            let _ = run_build(manifest, contexts, false, false, OutputFormat::Text);
        }

        std::thread::sleep(interval);
    }
}

fn run_mcp(manifest: Option<&Path>) -> ExitCode {
    let target = manifest.unwrap_or_else(|| Path::new("."));
    let server = McpServer::new(target);
    if let Err(err) = server.serve_stdio() {
        eprintln!("error: MCP stdio loop failed: {err}");
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

fn run_lsp(manifest: Option<PathBuf>) -> ExitCode {
    let mut server = LspServer::new(manifest);
    if let Err(err) = server.serve_stdio() {
        eprintln!("error: LSP stdio loop failed: {err}");
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

fn run_docs(manifest: Option<&Path>, contexts: &[String], output_path: &Path) -> ExitCode {
    let Ok((config, base_dir, output)) = load_and_check(manifest, contexts) else {
        return ExitCode::FAILURE;
    };

    print_diagnostics(contexts, &output);
    if output.error_count() > 0 {
        report_selected_context_failure(contexts, &output);
        eprintln!("Docs aborted · {} error(s)", output.error_count());
        return ExitCode::FAILURE;
    }

    let mut multi_snapshots = BTreeMap::new();
    let mut default_ctx_name = String::new();
    let mut failed_contexts = Vec::new();
    let mut primary_axis = String::new();
    if contexts.is_empty()
        && let Some(resolver_rel) = &config.project.resolver
        && let Ok(doc) = ResolverDocument::load(&base_dir.join(resolver_rel))
        && let Some((mod_name, modifier)) = doc.modifiers_in_order().first()
        && modifier.contexts.len() > 1
    {
        primary_axis.clone_from(mod_name);
        default_ctx_name = modifier
            .default
            .clone()
            .or_else(|| modifier.contexts.keys().next().cloned())
            .unwrap_or_else(|| "default".to_owned());
        for ctx_name in modifier.contexts.keys() {
            let mut inputs = BTreeMap::new();
            inputs.insert(mod_name.clone(), ctx_name.clone());
            // A context that does not resolve would silently vanish from the catalog.
            let diagnostics: Vec<String> = match check_project(&config, &base_dir, &inputs) {
                Ok(snap) if snap.error_count() == 0 => {
                    multi_snapshots.insert(ctx_name.clone(), (snap.graph, snap.resolved));
                    continue;
                }
                Ok(snap) => snap
                    .diagnostics
                    .iter()
                    .filter(|d| d.severity == Severity::Error)
                    .map(ToString::to_string)
                    .collect(),
                Err(err) => vec![err.to_string()],
            };
            failed_contexts.push(ContextFailure {
                varied: inputs,
                diagnostics,
                targets: BTreeSet::new(),
            });
        }
        if !failed_contexts.is_empty() {
            eprintln!("error: {}", ContextFailureReport(failed_contexts));
            return ExitCode::FAILURE;
        }
    }

    // Snippets come from what the configured targets really emit, so generate them in memory.
    // Nothing but the catalog itself is written.
    let ledger = match build_targets(&config, &output, &base_dir) {
        Ok(built) => built.ledger,
        Err(err) => {
            report_generate_error(err, manifest);
            return ExitCode::FAILURE;
        }
    };

    // The catalog is the docs target's page, so it is drawn at that target's root font size.
    let rem_base = kento_compiler::docs_rem_base(&config);
    let html = if multi_snapshots.len() > 1 {
        render_multi_context_html_catalog_from_ledger(
            &config.project.name,
            &primary_axis,
            &default_ctx_name,
            &multi_snapshots,
            &ledger,
            rem_base,
        )
    } else {
        render_html_catalog_from_ledger(
            &config.project.name,
            &output.graph,
            &output.resolved,
            &output.active_contexts,
            &ledger,
            rem_base,
        )
    };

    let dest = if output_path.is_absolute() {
        output_path.to_path_buf()
    } else {
        base_dir.join(output_path)
    };
    if let Some(parent) = dest.parent()
        && let Err(err) = std::fs::create_dir_all(parent)
    {
        eprintln!("error: failed to create docs directory: {err}");
        return ExitCode::FAILURE;
    }
    if let Err(err) = std::fs::write(&dest, html) {
        eprintln!("error: failed to write '{}': {err}", dest.display());
        return ExitCode::FAILURE;
    }

    println!(
        "Generated token catalog ({} tokens) -> {}",
        output.resolved.len(),
        dest.display()
    );
    ExitCode::SUCCESS
}

fn run_test(manifest: Option<&Path>, contexts: &[String], format: OutputFormat) -> ExitCode {
    let Ok(ctx_map) = parse_contexts(contexts) else {
        return ExitCode::FAILURE;
    };
    let (config, base_dir) = match Config::load_or_discover(manifest) {
        Ok(pair) => pair,
        Err(err) => {
            eprintln!("error: {err}");
            return ExitCode::FAILURE;
        }
    };

    let report = match run_project_tests(&config, &base_dir, &ctx_map) {
        Ok(r) => r,
        Err(err) => {
            eprintln!("error: {err}");
            return ExitCode::FAILURE;
        }
    };

    match format {
        OutputFormat::Json => {
            if let Ok(json) = serde_json::to_string_pretty(&report) {
                println!("{json}");
            }
        }
        OutputFormat::Markdown => {
            print!("{}", render_test_markdown(&report));
        }
        OutputFormat::Text => {
            for case in &report.cases {
                let badge = if case.passed { "PASS" } else { "FAIL" };
                println!("  [{badge}] {} — {}", case.name, case.message);
            }
            println!(
                "Test summary · {} passed · {} failed",
                report.passed, report.failed
            );
        }
    }

    if report.all_passed() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// The `--root-key` of an export or import, or the exit code when it is refused, with the
/// reason printed. It only means something for Tokens Studio, so elsewhere it is not ignored.
fn parse_root_key(name: Option<&str>, tokens_studio: bool) -> Result<Option<RootKey>, ExitCode> {
    let Some(name) = name else {
        return Ok(None);
    };
    if !tokens_studio {
        eprintln!("error: --root-key applies to `tokens-studio` only");
        return Err(ExitCode::FAILURE);
    }
    RootKey::new(name).map(Some).map_err(|err| {
        eprintln!("error: {err}");
        ExitCode::FAILURE
    })
}

fn run_import(
    source: ImportSource,
    input: &Path,
    out_dir: &Path,
    options: ImportOptions,
    root_key: Option<&str>,
) -> ExitCode {
    let root_key = match parse_root_key(root_key, matches!(source, ImportSource::TokensStudio)) {
        Ok(root_key) => root_key,
        Err(code) => return code,
    };
    if options.roles
        && matches!(
            source,
            ImportSource::TokensStudio | ImportSource::StyleDictionary
        )
    {
        // Saying nothing would look as if the flag had been applied.
        let name = if matches!(source, ImportSource::TokensStudio) {
            "tokens-studio"
        } else {
            "style-dictionary"
        };
        eprintln!("error: --roles applies to `css` and `figma` imports only, not `{name}`");
        return ExitCode::FAILURE;
    }
    let raw = if input == Path::new("-") {
        use std::io::Read as _;
        let mut buf = String::new();
        match std::io::stdin().read_to_string(&mut buf) {
            Ok(_) => buf,
            Err(err) => {
                eprintln!("error: failed to read stdin: {err}");
                return ExitCode::FAILURE;
            }
        }
    } else {
        match std::fs::read_to_string(input) {
            Ok(s) => s,
            Err(err) => {
                eprintln!("error: failed to read '{}': {err}", input.display());
                return ExitCode::FAILURE;
            }
        }
    };

    let imported = match source {
        ImportSource::Figma => import_figma_variables_with(&raw, options),
        ImportSource::TokensStudio => import_tokens_studio_with(&raw, root_key.as_ref()),
        ImportSource::Css => import_css_variables_with(&raw, options),
        ImportSource::StyleDictionary => import_style_dictionary(&raw),
    };

    let imported = match imported {
        Ok(p) => p,
        Err(err) => {
            eprintln!("error: {err}");
            return ExitCode::FAILURE;
        }
    };

    for (rel_path, contents) in &imported.files {
        let dest = out_dir.join(rel_path);
        if let Some(parent) = dest.parent()
            && let Err(err) = std::fs::create_dir_all(parent)
        {
            eprintln!("error: failed to create '{}': {err}", parent.display());
            return ExitCode::FAILURE;
        }
        if let Err(err) = std::fs::write(&dest, contents) {
            eprintln!("error: failed to write '{}': {err}", dest.display());
            return ExitCode::FAILURE;
        }
    }

    for warning in &imported.warnings {
        eprintln!("warning: {warning}");
    }
    println!(
        "Imported {} token(s) across {} set(s) / {} mode(s) into {} ({} files written)",
        imported.token_count,
        imported.sets_imported,
        imported.modes_imported,
        out_dir.display(),
        imported.files.len()
    );
    ExitCode::SUCCESS
}

#[allow(clippy::too_many_lines)]
fn run_export(
    target: ExportTarget,
    manifest: Option<&Path>,
    contexts: &[String],
    all_contexts: bool,
    preserve_references: bool,
    output_path: Option<&Path>,
    root_key: Option<&str>,
) -> ExitCode {
    let root_key = match parse_root_key(root_key, matches!(target, ExportTarget::TokensStudio)) {
        Ok(root_key) => root_key,
        Err(code) => return code,
    };
    // A root key is there to bring a project back: its references are kept unless the
    // export is unkeyed, where they are kept only on request, as before.
    let preserve_references = preserve_references || root_key.is_some();
    let Ok((config, base_dir, output)) = load_and_check(manifest, contexts) else {
        return ExitCode::FAILURE;
    };

    for diag in &output.diagnostics {
        eprintln!("{diag}");
    }
    if output.error_count() > 0 {
        eprintln!("Export aborted · {} error(s)", output.error_count());
        return ExitCode::FAILURE;
    }

    let mut default_mode = match target {
        ExportTarget::Figma => "default".to_owned(),
        ExportTarget::TokensStudio => "global".to_owned(),
    };
    let mut modes = BTreeMap::new();
    let mut mode_graphs = BTreeMap::new();
    let mut mode_declared = BTreeMap::new();

    if all_contexts
        && let Some(resolver_rel) = &config.project.resolver
        && let Ok(doc) = ResolverDocument::load(&base_dir.join(resolver_rel))
        && let Some((mod_name, modifier)) = doc.modifiers_in_order().first()
    {
        if let Some(def) = output
            .active_contexts
            .get(mod_name)
            .or(modifier.default.as_ref())
            .or_else(|| modifier.contexts.keys().next())
        {
            default_mode.clone_from(def);
        }
        for ctx_name in modifier.contexts.keys() {
            let mut inputs = output.active_contexts.clone();
            inputs.insert(mod_name.clone(), ctx_name.clone());
            if let Ok(ctx_check) = check_project(&config, &base_dir, &inputs)
                && ctx_check.error_count() == 0
            {
                modes.insert(ctx_name.clone(), ctx_check.resolved);
                mode_graphs.insert(ctx_name.clone(), ctx_check.graph);
                if let Some(declared) = ctx_check.context_origins.get(mod_name) {
                    mode_declared.insert(ctx_name.clone(), declared.clone());
                }
            }
        }
    }

    if modes.is_empty() {
        modes.insert(default_mode.clone(), output.resolved.clone());
    }

    let studio_options = TokensStudioOptions {
        preserve_references,
        root_key,
        set_graphs: mode_graphs
            .iter()
            .map(|(mode, graph)| (mode.clone(), graph))
            .collect(),
        set_origins: mode_declared
            .iter()
            .map(|(mode, declared)| (mode.clone(), declared))
            .collect(),
    };
    let (label, plugin) = match target {
        ExportTarget::Figma => ("Figma Variables", "figma"),
        ExportTarget::TokensStudio => ("Tokens Studio", "tokens-studio"),
    };
    // The export runs under an emission ledger like a build target does, so two tokens that
    // would overwrite each other in the exported document fail here instead.
    let destination = output_path.unwrap_or_else(|| Path::new("<stdout>"));
    let exported =
        kento_compiler::ledger::checked_export("export", plugin, destination, || match target {
            ExportTarget::Figma => {
                export_figma_variables(&output.graph, &default_mode, &modes, preserve_references)
            }
            ExportTarget::TokensStudio => {
                export_tokens_studio_with(&output.graph, &default_mode, &modes, &studio_options)
            }
        });
    let payload = match exported {
        Ok(payload) => payload,
        Err(report) => {
            eprintln!("error: {report}");
            return ExitCode::FAILURE;
        }
    };
    let rendered = match serde_json::to_string_pretty(&payload) {
        Ok(s) => format!("{s}\n"),
        Err(err) => {
            eprintln!("error: failed to serialize {label} JSON: {err}");
            return ExitCode::FAILURE;
        }
    };

    if let Some(path) = output_path {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
            && let Err(err) = std::fs::create_dir_all(parent)
        {
            eprintln!("error: failed to create '{}': {err}", parent.display());
            return ExitCode::FAILURE;
        }
        if let Err(err) = std::fs::write(path, &rendered) {
            eprintln!("error: failed to write '{}': {err}", path.display());
            return ExitCode::FAILURE;
        }
        println!(
            "Exported {label} ({} mode(s)) -> {}",
            modes.len(),
            path.display()
        );
    } else {
        print!("{rendered}");
    }

    ExitCode::SUCCESS
}

fn run_plugin(action: PluginCommand) -> ExitCode {
    match action {
        PluginCommand::New {
            dir,
            kind,
            sdk_path,
        } => run_plugin_new(&dir, kind, sdk_path.as_deref()),
        PluginCommand::Hash { file } => run_plugin_hash(&file),
        PluginCommand::Verify { manifest } => run_plugin_verify(manifest.as_deref()),
    }
}

fn run_plugin_new(dir: &Path, kind: PluginKind, sdk_path: Option<&Path>) -> ExitCode {
    let crate_name = dir
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("kento-custom-plugin")
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect::<String>();

    let sdk_dep = sdk_path.map_or_else(
        || "kento-plugin-sdk = \"0.1\"".to_owned(),
        |p| format!("kento-plugin-sdk = {{ path = \"{}\" }}", p.display()),
    );

    let cargo_toml = format!(
        r#"[workspace]

[package]
name = "{crate_name}"
version = "0.1.0"
edition = "2024"

[lib]
crate-type = ["cdylib"]

[dependencies]
{sdk_dep}

[profile.release]
opt-level = "z"
lto = true
codegen-units = 1
panic = "abort"
"#
    );

    let lib_rs = match kind {
        PluginKind::Generator => {
            r#"use kento_plugin_sdk::{
    GenerateRequest, GenerateResponse, GeneratedFile, kento_generator,
};
use std::fmt::Write as _;

kento_generator!(generate);

fn generate(req: GenerateRequest) -> GenerateResponse {
    let mut out = String::from("// Generated by custom Kento WASM plugin\n");
    for (path, token) in &req.tokens {
        let _ = writeln!(out, "{path} = {}", token.value);
    }
    GenerateResponse::ok(vec![GeneratedFile {
        path: req.target.output,
        contents: out,
    }])
}
"#
        }
        PluginKind::Validator => {
            r#"use kento_plugin_sdk::{
    Diagnostic, ValidateRequest, ValidateResponse, kento_validator,
};

kento_validator!(validate);

fn validate(req: ValidateRequest) -> ValidateResponse {
    let mut diagnostics = Vec::new();
    for path in req.tokens.keys() {
        if path.chars().any(char::is_uppercase) {
            diagnostics.push(Diagnostic::warning(
                path.clone(),
                format!("token '{path}' must be lowercase"),
            ));
        }
    }
    ValidateResponse::ok(diagnostics)
}
"#
        }
    };

    let src_dir = dir.join("src");
    if let Err(err) = std::fs::create_dir_all(&src_dir) {
        eprintln!("error: failed to create '{}': {err}", src_dir.display());
        return ExitCode::FAILURE;
    }
    if let Err(err) = std::fs::write(dir.join("Cargo.toml"), cargo_toml) {
        eprintln!("error: failed to write Cargo.toml: {err}");
        return ExitCode::FAILURE;
    }
    if let Err(err) = std::fs::write(src_dir.join("lib.rs"), lib_rs) {
        eprintln!("error: failed to write src/lib.rs: {err}");
        return ExitCode::FAILURE;
    }

    println!("Scaffolded Kento WASM plugin in {}", dir.display());
    println!("Build with:");
    println!(
        "  cargo build --manifest-path {}/Cargo.toml --target wasm32-unknown-unknown --release",
        dir.display()
    );
    ExitCode::SUCCESS
}

fn run_plugin_hash(file: &Path) -> ExitCode {
    let bytes = match std::fs::read(file) {
        Ok(b) => b,
        Err(err) => {
            eprintln!("error: failed to read '{}': {err}", file.display());
            return ExitCode::FAILURE;
        }
    };
    let digest = sha256_hex(&bytes);
    println!("{digest}  {}", file.display());
    println!("sha256 = \"{digest}\"");
    ExitCode::SUCCESS
}

#[allow(clippy::too_many_lines)]
fn run_plugin_verify(manifest: Option<&Path>) -> ExitCode {
    let (config, base_dir) = match Config::load_or_discover(manifest) {
        Ok(pair) => pair,
        Err(err) => {
            eprintln!("error: {err}");
            return ExitCode::FAILURE;
        }
    };

    let mut checked = 0usize;
    let mut failed = 0usize;

    // 1. External WASM target generators
    for (target_name, target) in &config.targets {
        let (path_part, inline_sha) = split_plugin_checksum(&target.plugin);
        let wasm_rel = path_part.strip_prefix("wasm:").or_else(|| {
            if Path::new(path_part)
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("wasm"))
            {
                Some(path_part)
            } else {
                None
            }
        });
        let Some(rel) = wasm_rel else {
            continue;
        };
        checked += 1;
        let full_path = if Path::new(rel).is_absolute() {
            PathBuf::from(rel)
        } else {
            base_dir.join(rel)
        };
        let expected = target.sha256.as_deref().or(inline_sha);
        match WasmPlugin::from_file_verified(&full_path, expected).and_then(|p| p.verify_contract())
        {
            Ok(info) if info.has_generate => {
                println!(
                    "  [OK] target.{target_name} ({}) · sha256:{} · generator",
                    full_path.display(),
                    &info.sha256[..12]
                );
            }
            Ok(_) => {
                failed += 1;
                eprintln!(
                    "  [FAIL] target.{target_name} ({}) does not export 'kento_generate'",
                    full_path.display()
                );
            }
            Err(err) => {
                failed += 1;
                eprintln!("  [FAIL] target.{target_name}: {err}");
            }
        }
    }

    // 2. External WASM validators in [validation]
    for raw_path in &config.validation.plugins {
        checked += 1;
        let raw_str = raw_path.to_string_lossy();
        let (path_part, inline_sha) = split_plugin_checksum(&raw_str);
        let stripped = path_part.strip_prefix("wasm:").unwrap_or(path_part);
        let full_path = if Path::new(stripped).is_absolute() {
            PathBuf::from(stripped)
        } else {
            base_dir.join(stripped)
        };
        let expected = config
            .validation
            .checksums
            .get(raw_str.as_ref())
            .or_else(|| config.validation.checksums.get(path_part))
            .map(String::as_str)
            .or(inline_sha);

        match WasmPlugin::from_file_verified(&full_path, expected).and_then(|p| p.verify_contract())
        {
            Ok(info) if info.has_validate => {
                println!(
                    "  [OK] validation.plugin ({}) · sha256:{} · validator",
                    full_path.display(),
                    &info.sha256[..12]
                );
            }
            Ok(_) => {
                failed += 1;
                eprintln!(
                    "  [FAIL] validation.plugin ({}) does not export 'kento_validate'",
                    full_path.display()
                );
            }
            Err(err) => {
                failed += 1;
                eprintln!("  [FAIL] validation.plugin: {err}");
            }
        }
    }

    if checked == 0 {
        let label = manifest.map_or_else(
            || base_dir.display().to_string(),
            |p| p.display().to_string(),
        );
        println!("No external .wasm plugins configured in {label}");
        return ExitCode::SUCCESS;
    }

    println!(
        "Plugin verification · {} verified · {} failed",
        checked - failed,
        failed
    );
    if failed == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
