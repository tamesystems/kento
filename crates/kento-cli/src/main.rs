use clap::{Parser, Subcommand, ValueEnum};
use kento_compiler::{CheckOutput, check_project, generate_targets, write_outputs};
use kento_core::{Config, TokenPath};
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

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
        /// Path to kento.toml manifest.
        #[arg(short, long, default_value = "kento.toml")]
        manifest: PathBuf,
        /// Modifier context override in `key=value` format (repeatable, e.g. `-c theme=dark`).
        #[arg(short = 'c', long = "context")]
        contexts: Vec<String>,
        /// Output format (`text` or `json`).
        #[arg(short, long, value_enum, default_value = "text")]
        format: OutputFormat,
    },
    /// Resolve design tokens for a given modifier context and emit canonical JSON.
    Resolve {
        /// Path to kento.toml manifest.
        #[arg(short, long, default_value = "kento.toml")]
        manifest: PathBuf,
        /// Modifier context override in `key=value` format (repeatable, e.g. `-c theme=dark`).
        #[arg(short = 'c', long = "context")]
        contexts: Vec<String>,
        /// Optional file path to write resolved JSON instead of stdout.
        #[arg(short, long)]
        output: Option<PathBuf>,
    },
    /// Compile design tokens into all configured target outputs.
    Build {
        /// Path to kento.toml manifest.
        #[arg(short, long, default_value = "kento.toml")]
        manifest: PathBuf,
        /// Modifier context override in `key=value` format (repeatable, e.g. `-c theme=dark`).
        #[arg(short = 'c', long = "context")]
        contexts: Vec<String>,
    },
    /// Inspect a token's resolved value, alias chain, provenance, and dependents.
    Inspect {
        /// Dot-separated token path (e.g. color.button.primary.background).
        token: String,
        /// Path to kento.toml manifest.
        #[arg(short, long, default_value = "kento.toml")]
        manifest: PathBuf,
        /// Modifier context override in `key=value` format (repeatable, e.g. `-c theme=dark`).
        #[arg(short = 'c', long = "context")]
        contexts: Vec<String>,
        /// Output format (`text` or `json`).
        #[arg(short, long, value_enum, default_value = "text")]
        format: OutputFormat,
    },
    /// Watch token files and rebuild on change (planned).
    Watch,
    /// Format DTCG token documents (planned).
    Format,
    /// Run naming and policy lint rules (planned).
    Lint,
    /// Compute semantic diffs and breaking changes between token sets (planned).
    Diff,
    /// Run token assertions and conformance checks (planned).
    Test,
    /// Generate token catalog documentation (planned).
    Docs,
}

fn main() -> ExitCode {
    let cli = Cli::parse();

    match cli.command {
        Command::Init { name } => run_init(&name),
        Command::Check {
            manifest,
            contexts,
            format,
        } => run_check(&manifest, &contexts, format),
        Command::Resolve {
            manifest,
            contexts,
            output,
        } => run_resolve(&manifest, &contexts, output.as_deref()),
        Command::Build { manifest, contexts } => run_build(&manifest, &contexts),
        Command::Inspect {
            token,
            manifest,
            contexts,
            format,
        } => run_inspect(&token, &manifest, &contexts, format),
        Command::Watch
        | Command::Format
        | Command::Lint
        | Command::Diff
        | Command::Test
        | Command::Docs => {
            eprintln!("This subcommand is planned for an upcoming phase.");
            ExitCode::FAILURE
        }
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
    manifest: &Path,
    raw_contexts: &[String],
) -> Result<(Config, PathBuf, CheckOutput), ExitCode> {
    let contexts = parse_contexts(raw_contexts)?;
    let config = match Config::load(manifest) {
        Ok(c) => c,
        Err(err) => {
            eprintln!("error: {err}");
            return Err(ExitCode::FAILURE);
        }
    };
    let base_dir = manifest
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
        .to_path_buf();

    let output = match check_project(&config, &base_dir, &contexts) {
        Ok(o) => o,
        Err(err) => {
            eprintln!("error: {err}");
            return Err(ExitCode::FAILURE);
        }
    };

    Ok((config, base_dir, output))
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

fn run_check(manifest: &Path, contexts: &[String], format: OutputFormat) -> ExitCode {
    let Ok((_config, _base_dir, output)) = load_and_check(manifest, contexts) else {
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
        OutputFormat::Text => {
            for diag in &output.diagnostics {
                eprintln!("{diag}");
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

fn run_resolve(manifest: &Path, contexts: &[String], output_path: Option<&Path>) -> ExitCode {
    let Ok((config, _base_dir, output)) = load_and_check(manifest, contexts) else {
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

fn run_build(manifest: &Path, contexts: &[String]) -> ExitCode {
    let Ok((config, base_dir, output)) = load_and_check(manifest, contexts) else {
        return ExitCode::FAILURE;
    };

    for diag in &output.diagnostics {
        eprintln!("{diag}");
    }

    let errors = output.error_count();
    let warnings = output.warning_count();
    if errors > 0 {
        eprintln!("Build aborted · {errors} error(s) · {warnings} warning(s)");
        return ExitCode::FAILURE;
    }

    let generated = match generate_targets(&config, &output, &base_dir) {
        Ok(files) => files,
        Err(err) => {
            eprintln!("error: {err}");
            return ExitCode::FAILURE;
        }
    };

    if let Err(err) = write_outputs(&generated) {
        eprintln!("error: {err}");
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
    for file in &generated {
        println!("Generated {}", file.path.display());
    }
    println!("Build successful · 0 errors · {warnings} warning(s)");
    ExitCode::SUCCESS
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
    manifest: &Path,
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
        OutputFormat::Text => {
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
