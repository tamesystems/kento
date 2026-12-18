//! End-to-end compilation pipeline, semantic diff, formatting, linting,
//! and built-in target generators.

pub mod android_xml;
pub mod audit;
pub mod context_ir;
pub mod css_in_js;
pub mod diff;
pub mod docs;
pub mod drift;
pub mod dtcg_bundle;
pub mod filter;
pub mod fix;
pub mod fluid;
pub mod flutter;
pub mod format;
pub mod import_css;
pub mod import_names;
pub mod import_sd;
pub mod interop;
pub mod kotlin;
pub mod ledger;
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
mod tokens_studio_heights;
mod tokens_studio_values;
pub mod typescript;
pub mod units;
pub mod unocss;
pub mod watch;
pub mod xcassets;

pub use android_xml::{AndroidXmlGenerator, generate_multi_context_android_xml};
pub use audit::{
    AuditBaseline, AuditColorEntry, AuditCssVarEntry, AuditFinding, AuditFontSizeEntry,
    AuditManifest, AuditOptions, AuditReport, AuditRule, AuditSeverity, AuditZIndexEntry,
    TokenSuggestion, UnusedToken, audit_sources, discover_audit_sources, path_glob_match,
    render_audit_markdown, render_audit_sarif, render_audit_text, should_ignore_source_file,
};
pub use context_ir::{
    CompoundOverride, ContextFailure, ContextFailureReport, ContextNeed, ContextSnapshot,
    ModifierAxis, MultiAxisIR, context_matches_filters, discover_context_matrix,
    format_context_key,
};
pub use css_in_js::{
    StylexGenerator, VanillaExtractGenerator, generate_multi_context_stylex,
    generate_multi_context_vanilla_extract,
};
pub use diff::{
    ChangeSeverity, DiffSummary, SemVerBump, SemanticDiff, TokenChange, TokenChangeKind,
    diff_snapshots,
};
pub use docs::{
    DocsGenerator, docs_rem_base, html_escape, render_html_catalog,
    render_html_catalog_from_ledger, render_html_catalog_with_rem_base,
    render_multi_context_html_catalog, render_multi_context_html_catalog_from_ledger,
    render_multi_context_html_catalog_with_rem_base,
};
pub use drift::{
    BuildCheckReport, DriftStatus, FileDrift, check_outputs_in_memory, check_outputs_on_disk,
};
pub use dtcg_bundle::{DtcgBundleGenerator, render_dtcg_bundle};
pub use filter::{
    filter_resolved, glob_match, matches_target_filters, split_by_top_level_group,
    split_output_path, transform_token_path_str,
};
pub use fix::{FixChange, FixDocumentResult, fix_dtcg_str};
pub use fluid::{FLUID_EXT_KEY, FORCED_COLORS_EXT_KEY, forced_color_for_token, format_fluid_clamp};
pub use flutter::{
    FlutterGenerator, render_multi_context_flutter, render_multi_context_flutter_checked,
};
pub use format::{canonicalize_json, format_dtcg_str};
pub use import_css::{
    CSS_SYSTEM_COLORS, canonical_system_color, import_css_variables, import_css_variables_with,
};
pub use import_names::ImportOptions;
pub use import_sd::import_style_dictionary;
pub use interop::{
    FigmaGenerator, ImportedProject, InteropError, RootKey, TokensStudioGenerator,
    TokensStudioOptions, export_figma_variables, export_figma_variables_checked,
    export_tokens_studio, export_tokens_studio_checked, export_tokens_studio_checked_with,
    export_tokens_studio_with, import_figma_variables, import_figma_variables_with,
    import_tokens_studio, import_tokens_studio_with, parse_legacy_hex_to_dtcg,
};
pub use kotlin::{
    KotlinGenerator, render_multi_context_kotlin, render_multi_context_kotlin_checked,
};
pub use ledger::{
    Collision, CollisionKind, CollisionReport, EmitLedger, EmitRecord, LedgerTarget, NameRule,
    RoleSeen, Scope, Unplaced, UnplacedWhy, checked_export,
};
pub use lint::{
    DeprecatedReferenceValidator, UnusedPrimitiveValidator, run_configured_lint_rules,
    run_default_lints, run_project_lints,
};
pub use lit::{LitGenerator, generate_multi_context_lit};
pub use panda::{PandaGenerator, generate_multi_context_panda};
pub use react_native::{ReactNativeGenerator, render_multi_axis_rn};
pub use report::{render_diff_markdown, render_lint_markdown, render_test_markdown};
pub use scss::{ScssGenerator, generate_multi_context_scss};
pub use swift::{SwiftGenerator, render_multi_context_swift, render_multi_context_swift_checked};
pub use tailwind::TailwindGenerator;
pub use tailwind_v3::TailwindV3Generator;
pub use test_runner::{
    TestCaseResult, TestReport, evaluate_contrast_assertion, run_project_tests,
    run_project_tests_with_resolver,
};
pub use typescript::{TypeScriptGenerator, render_multi_axis_typescript};
pub use unocss::{UnoCssGenerator, render_unocss};
pub use watch::{WatchDiff, WatchEngine, collect_watch_paths, fnv1a_64, snapshot_files};
pub use xcassets::{XcassetsGenerator, generate_multi_context_xcassets};

use kento_core::{
    Config, Diagnostic, FontFamilyValue, Severity, StrokeStyleValue, TargetConfig, TokenGraph,
    TokenPath, TokenValue, TypedValue,
};
use kento_parser::{extends::TokenDocument, parse_value_into};
use kento_plugin::{GenerateContext, GeneratedFile, Generator, PluginError};
use kento_resolver::{
    PreparedResolver, ResolutionResult, ResolvedToken, ResolverDocument, ResolverRunOutput,
    resolve_document_file, resolve_graph,
};
use serde_json::Value;
use std::borrow::Cow;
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
    /// Generated output would silently lose data; reported before anything is written.
    #[error("{0}")]
    Collisions(CollisionReport),
    /// A modifier context that a target (or tool) needs failed to resolve; reported before
    /// anything is written.
    #[error("{0}")]
    ContextResolution(ContextFailureReport),
    /// A role-aware target would emit one key for a token whose role differs between modes;
    /// reported before anything is written.
    #[error("{0}")]
    RoleConflicts(RoleConflictReport),
    /// A `split_by_group` target would drop tokens that only a non-default context defines,
    /// because their group has no file; reported before anything is written.
    #[error("{0}")]
    StrandedTokens(StrandedTokenReport),
    /// A refused write (`error`) whose empty placeholder files could not all be removed.
    #[error("{error}\n{}", notes.join("\n"))]
    Leftovers {
        error: Box<CompileError>,
        notes: Vec<String>,
    },
}

/// Output of loading, parsing, resolving, and validating a Kento project.
pub struct CheckOutput {
    pub loaded_files: usize,
    pub active_contexts: BTreeMap<String, String>,
    pub graph: TokenGraph,
    pub resolved: BTreeMap<TokenPath, ResolvedToken>,
    pub diagnostics: Vec<Diagnostic>,
    /// For each modifier, where its active context gets each token its sources set
    /// themselves (see [`ResolverRunOutput::context_origins`]). Empty without a resolver.
    pub context_origins: BTreeMap<String, BTreeMap<TokenPath, String>>,
}

impl From<ResolverRunOutput> for CheckOutput {
    fn from(run: ResolverRunOutput) -> Self {
        Self {
            loaded_files: run.loaded_files,
            active_contexts: run.active_contexts,
            graph: run.graph,
            resolved: run.resolution.tokens,
            diagnostics: run.diagnostics,
            context_origins: run.context_origins,
        }
    }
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
        return Ok(resolve_document_file(path, contexts, strict).into());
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
        context_origins: BTreeMap::new(),
    })
}

/// Loads all configured token documents (via a DTCG 2025.10 `.resolver.json` or direct
/// `sources`), parses them into a graph, resolves aliases, and validates every token.
pub fn check_project(
    config: &Config,
    base_dir: &Path,
    contexts: &BTreeMap<String, String>,
) -> Result<CheckOutput, CompileError> {
    if let Some(rel) = &config.project.resolver {
        return Ok(
            resolve_document_file(&base_dir.join(rel), contexts, config.validation.strict).into(),
        );
    }

    if config.project.sources.is_empty() {
        return Err(CompileError::NoSourcesConfigured);
    }

    let mut graph = TokenGraph::new();
    let mut diagnostics = Vec::new();
    let mut merged = TokenDocument::default();
    let mut last_source = None;

    for rel_path in &config.project.sources {
        let full_path = base_dir.join(rel_path);
        let raw =
            std::fs::read_to_string(&full_path).map_err(|source| CompileError::ReadSource {
                path: full_path.clone(),
                source,
            })?;
        match serde_json::from_str::<Value>(&raw) {
            Ok(val) => merged.merge_owned(val),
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

    kento_parser::parse_merged_into(merged, last_source.as_deref(), &mut graph, &mut diagnostics);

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
        context_origins: BTreeMap::new(),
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

/// Builds a full [`AuditManifest`] for a filesystem-backed Kento project, indexing all
/// resolver contexts/axes when a `.resolver.json` is configured.
///
/// # Errors
/// [`CompileError::ContextResolution`] when a modifier context the audit indexes fails to resolve.
pub fn build_audit_manifest(
    config: &Config,
    check: &CheckOutput,
    base_dir: &Path,
) -> Result<AuditManifest, CompileError> {
    let session = load_target_resolver(config, base_dir);
    let resolver_doc = session.as_ref().map(PreparedResolver::document);
    build_audit_manifest_with_resolver(config, check, resolver_doc, |inputs| match &session {
        Some(session) => session.resolve(inputs, config.validation.strict),
        None => ResolverRunOutput::default(),
    })
}

/// Builds a full [`AuditManifest`] using an abstract resolver closure (shared between
/// filesystem CLI and in-memory WASM / VFS).
///
/// # Errors
/// [`CompileError::ContextResolution`] when a modifier context the audit indexes fails to resolve.
pub fn build_audit_manifest_with_resolver(
    config: &Config,
    check: &CheckOutput,
    resolver_doc: Option<&ResolverDocument>,
    resolve: impl Fn(&BTreeMap<String, String>) -> ResolverRunOutput,
) -> Result<AuditManifest, CompileError> {
    let multi_ir = resolver_doc.and_then(|doc| {
        let baseline = ContextSnapshot {
            inputs: check.active_contexts.clone(),
            graph: check.graph.clone(),
            resolved: check.resolved.clone(),
            context_origins: check.context_origins.clone(),
        };
        let ir = MultiAxisIR::build(doc, &check.active_contexts, baseline, &resolve);
        if ir.axes.is_empty() { None } else { Some(ir) }
    });
    // The audit indexes every slice and combination; a missing one would hide real tokens.
    if let Some(ir) = &multi_ir
        && !ir.failed.is_empty()
    {
        return Err(CompileError::ContextResolution(ContextFailureReport(
            ir.failed.clone(),
        )));
    }
    let stylesheets = stylesheet_ledger_with_resolver(
        config,
        check,
        resolver_doc,
        &resolve,
        config.audit.css_var_prefix.as_deref(),
        false,
    )?;
    Ok(AuditManifest::from_project(
        config,
        &check.graph,
        &check.resolved,
        multi_ir.as_ref(),
        &stylesheets,
    ))
}

/// Generated artifacts plus the ledger of what each built-in generator emitted into them.
pub struct BuildOutput {
    pub files: Vec<GeneratedFile>,
    pub ledger: EmitLedger,
    /// One line per target that leaves `roles` off although turning it on would change what
    /// the target emits, with the number of tokens affected.
    pub notes: Vec<String>,
}

/// A token whose role differs between two modes that one role-aware target emits together.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoleConflict {
    pub path: String,
    pub target: String,
    pub plugin: String,
    /// `(context, "role (type)")` for the first mode the target wrote the token for and for
    /// the mode that disagrees.
    pub baseline: (String, String),
    pub other: (String, String),
    /// The `$type` differs (whatever the roles are): only making the types agree settles it.
    pub type_differs: bool,
}

/// Every [`RoleConflict`] of a failed build.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoleConflictReport(pub Vec<RoleConflict>);

impl std::fmt::Display for RoleConflictReport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} token(s) have a different role or type in different modes; no files were written:",
            self.0.len()
        )?;
        for c in &self.0 {
            write!(
                f,
                "\n  - token '{}' is {} in {} but {} in {} (target '{}' [{}], roles = true). ",
                c.path, c.baseline.1, c.baseline.0, c.other.1, c.other.0, c.target, c.plugin,
            )?;
            if c.type_differs {
                write!(f, "Give the token the same $type in every mode.")?;
            } else {
                write!(
                    f,
                    "Set $extensions[\"{}\"] on the token so every mode agrees.",
                    kento_core::role::ROLE_EXTENSION
                )?;
            }
        }
        Ok(())
    }
}

/// A token that a target has nowhere to write for a non-default context, usually because
/// only that context defines it: see [`StrandedReason`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StrandedToken {
    pub path: String,
    pub group: String,
    pub target: String,
    pub plugin: String,
    /// The context that defines it, as `axis=value`.
    pub context: String,
    pub reason: StrandedReason,
    /// For [`StrandedReason::Contested`], the context whose value took the place.
    pub other_context: Option<String>,
}

impl StrandedToken {
    /// A token a generator reported it has nowhere to write. `target` is empty when the
    /// generator ran outside a configured build.
    fn unplaced(unplaced: &ledger::Unplaced) -> Self {
        let (reason, other_context) = match &unplaced.why {
            ledger::UnplacedWhy::Undeclared => {
                (StrandedReason::NoDeclaration(unplaced.needs), None)
            }
            ledger::UnplacedWhy::DefaultType(is) => (
                StrandedReason::DefaultType {
                    is,
                    needs: unplaced.needs,
                },
                None,
            ),
            ledger::UnplacedWhy::Contested(other) => (
                StrandedReason::Contested(unplaced.needs),
                Some(other.to_string()),
            ),
        };
        Self {
            path: unplaced.path.as_str().to_owned(),
            group: filter::top_level_group(&unplaced.path).to_owned(),
            target: unplaced.target.to_string(),
            plugin: unplaced.plugin.to_string(),
            context: unplaced.context.to_string(),
            reason,
            other_context,
        }
    }
}

/// Why a target cannot write a [`StrandedToken`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum StrandedReason {
    /// Its top-level group has no tokens in the default context: a `split_by_group` target
    /// writes one file per default-context group, so no file can carry it.
    NoGroupFile,
    /// The target's format declares every token from the default context and only overrides
    /// values per context; the payload names the declaration the token would have needed
    /// (a `stylex.defineVars` entry, a theme contract entry, a Panda `base` value).
    NoDeclaration(&'static str),
    /// As [`NoDeclaration`](Self::NoDeclaration), but the default context does have the token,
    /// as another type: it is an `is` (a color) in the context, and the format has no `needs`
    /// (a default color) to override.
    DefaultType {
        is: &'static str,
        needs: &'static str,
    },
    /// Two contexts are written to one place of the format (the payload: an Apple
    /// appearance) with different values; [`StrandedToken::other_context`] took it.
    Contested(&'static str),
}

/// Every [`StrandedToken`] of a failed build.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StrandedTokenReport(pub Vec<StrandedToken>);

impl std::fmt::Display for StrandedTokenReport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} token(s) would be dropped from a non-default context; no files were written:",
            self.0.len()
        )?;
        for t in &self.0 {
            // Reported by a generator called directly: there is no target table to edit.
            let (holder, or_else) = if t.target.is_empty() {
                (
                    "the output".to_owned(),
                    "leave it out of the tokens passed in".to_owned(),
                )
            } else {
                (
                    format!("target '{}' [{}]", t.target, t.plugin),
                    format!(
                        "add it to `exclude` under [targets.{}] in kento.toml",
                        t.target
                    ),
                )
            };
            let declares = "the format declares tokens from the default context and only \
                            overrides their values per context";
            match t.reason {
                StrandedReason::NoGroupFile => write!(
                    f,
                    "\n  - token '{}' exists in context {} but its group '{}' has no tokens in \
                     the default context, so target '{}' [{}] (`split_by_group`) writes no '{}' \
                     file to hold it. Give the group a token in the default context, or add the \
                     token to `exclude` under [targets.{}] in kento.toml.",
                    t.path, t.context, t.group, t.target, t.plugin, t.group, t.target,
                )?,
                StrandedReason::NoDeclaration(needs) => write!(
                    f,
                    "\n  - token '{}' exists in context {} but not in the default context, and \
                     {holder} has no {needs} to hold it: {declares}. Give the token a value in \
                     the default context, or {or_else}.",
                    t.path, t.context,
                )?,
                StrandedReason::DefaultType { is, needs } => write!(
                    f,
                    "\n  - token '{}' is a {is} in context {} but not in the default context, \
                     where it has another type, and {holder} has no {needs} to hold it: \
                     {declares}. Make the token a {is} in the default context, or {or_else}.",
                    t.path, t.context,
                )?,
                StrandedReason::Contested(place) => write!(
                    f,
                    "\n  - token '{}' has one value in context {} and another in context {}, \
                     and {holder} writes both contexts as {place}, which holds one value. \
                     Give the token the same value in both, rename a context so that only one \
                     of them is written there, or {or_else}.",
                    t.path,
                    t.context,
                    t.other_context.as_deref().unwrap_or("?"),
                )?,
            }
        }
        Ok(())
    }
}

/// Role-aware targets write one key per token for all modes, so a token must be the same
/// kind of thing in every mode a target writes it for. Computed from what the generators
/// actually wrote ([`ledger::RoleSeen`]): a token a target never emits, or a mode it never
/// reads, cannot conflict.
fn role_conflicts(config: &Config, seen: &[ledger::RoleSeen]) -> Vec<RoleConflict> {
    let label = |context: &str| {
        if context.is_empty() {
            "the default context".to_owned()
        } else {
            context.to_owned()
        }
    };
    let kind = |s: &ledger::RoleSeen| {
        format!(
            "{} ({})",
            s.role.as_str(),
            s.token_type.map_or("untyped", |ty| ty.as_dtcg_str())
        )
    };
    let mut first: BTreeMap<(&str, &TokenPath), &ledger::RoleSeen> = BTreeMap::new();
    let mut out: BTreeMap<(&str, &TokenPath), RoleConflict> = BTreeMap::new();
    for s in seen {
        let Some(target) = config.targets.get(&*s.target).filter(|t| t.roles) else {
            continue;
        };
        let key = (&*s.target, &s.path);
        let base = *first.entry(key).or_insert(s);
        // The type is compared whatever the role is, `unknown` included.
        let type_differs = s.token_type != base.token_type;
        if type_differs || s.role != base.role {
            out.entry(key).or_insert_with(|| RoleConflict {
                path: s.path.as_str().to_owned(),
                target: s.target.to_string(),
                plugin: target.plugin.clone(),
                baseline: (label(&base.context), kind(base)),
                other: (label(&s.context), kind(s)),
                type_differs,
            });
        }
    }
    out.into_values().collect()
}

/// One line per target that leaves `roles` off although turning it on would change its
/// output: the number of distinct tokens, over every mode the target wrote, that would get
/// another name, bucket, unit or scope. References to a renamed token follow it and are not
/// counted separately.
fn role_notes(config: &Config, seen: &[ledger::RoleSeen]) -> Vec<String> {
    let mut would_change: BTreeMap<&str, BTreeSet<&TokenPath>> = BTreeMap::new();
    for s in seen.iter().filter(|s| s.changes) {
        would_change.entry(&s.target).or_default().insert(&s.path);
    }
    would_change
        .into_iter()
        .filter_map(|(id, paths)| {
            let target = config.targets.get(id).filter(|t| !t.roles)?;
            Some(format!(
                "note: target '{id}' [{}]: {} token(s) would get a different name, bucket, unit \
                 or scope with `roles = true` (output unchanged; see the token roles section of \
                 the README)",
                target.plugin,
                paths.len()
            ))
        })
        .collect()
}

/// Runs all configured target generators and returns the generated artifacts.
pub fn generate_targets(
    config: &Config,
    check: &CheckOutput,
    base_dir: &Path,
) -> Result<Vec<GeneratedFile>, CompileError> {
    build_targets(config, check, base_dir).map(|out| out.files)
}

/// Like [`generate_targets`], also returning the [`EmitLedger`]. Nothing is written to disk.
pub fn build_targets(
    config: &Config,
    check: &CheckOutput,
    base_dir: &Path,
) -> Result<BuildOutput, CompileError> {
    let session = load_target_resolver(config, base_dir);
    build_prepared_targets(config, check, Some(base_dir), session.as_ref())
}

/// Builds with the same resolver session that produced the checked baseline.
pub fn build_prepared_targets(
    config: &Config,
    check: &CheckOutput,
    base_dir: Option<&Path>,
    session: Option<&PreparedResolver<'_>>,
) -> Result<BuildOutput, CompileError> {
    let resolver_doc = session.map(PreparedResolver::document);
    check_collisions(run_targets(
        config,
        check,
        base_dir,
        resolver_doc,
        &|inputs| match session {
            Some(session) => session.resolve(inputs, config.validation.strict),
            None => ResolverRunOutput::default(),
        },
        RunMode::Prepared,
    )?)
}

/// Runs all configured target generators using an abstract resolver closure (shared between
/// filesystem builds and in-memory WASM / VFS builds).
///
/// When any target enables `contexts = true` and a [`ResolverDocument`] is present, builds the
/// unified [`MultiAxisIR`] **once** and shares it across all targets.
pub fn generate_targets_with_resolver(
    config: &Config,
    check: &CheckOutput,
    base_dir: Option<&Path>,
    resolver_doc: Option<&ResolverDocument>,
    resolve: impl Fn(&BTreeMap<String, String>) -> ResolverRunOutput,
) -> Result<Vec<GeneratedFile>, CompileError> {
    build_targets_with_resolver(config, check, base_dir, resolver_doc, resolve).map(|out| out.files)
}

/// Generates every configured target in memory, then checks the [`EmitLedger`] for collisions.
///
/// Fails with [`CompileError::Collisions`] when two tokens (or two targets) would overwrite
/// each other; because nothing has been written yet, a failed build leaves the disk untouched.
/// Docs targets render last so their snippets come from what the other targets emitted.
pub fn build_targets_with_resolver(
    config: &Config,
    check: &CheckOutput,
    base_dir: Option<&Path>,
    resolver_doc: Option<&ResolverDocument>,
    resolve: impl Fn(&BTreeMap<String, String>) -> ResolverRunOutput,
) -> Result<BuildOutput, CompileError> {
    check_collisions(run_targets(
        config,
        check,
        base_dir,
        resolver_doc,
        &resolve,
        RunMode::Exhaustive {
            tolerate_failures: false,
        },
    )?)
}

fn check_collisions(out: BuildOutput) -> Result<BuildOutput, CompileError> {
    let collisions = out.ledger.check();
    if collisions.is_empty() {
        Ok(out)
    } else {
        Err(CompileError::Collisions(CollisionReport(collisions)))
    }
}

fn declares_css_custom_properties(plugin: &str) -> bool {
    matches!(
        plugin,
        "css" | "tailwind" | "tailwindcss" | "lit" | "css-sheet" | "constructable-css"
    )
}

/// The part of `config` that declares CSS custom properties: its stylesheet targets (CSS,
/// Tailwind, Lit) exactly as configured. A project without one gets a single stand-in `css`
/// target (with a TypeScript target's options when there is one, since `cssVarNames` follow
/// the CSS generator). `prefix_override` is the explicit `audit.css_var_prefix`.
pub(crate) fn stylesheet_config(config: &Config, prefix_override: Option<&str>) -> Config {
    let mut targets: BTreeMap<String, TargetConfig> = config
        .targets
        .iter()
        .filter(|(_, t)| declares_css_custom_properties(&t.plugin))
        .map(|(id, t)| (id.clone(), t.clone()))
        .collect();
    if targets.is_empty() {
        let mut stand_in = config
            .targets
            .values()
            .find(|t| t.plugin == "typescript")
            .cloned()
            .unwrap_or_default();
        "css".clone_into(&mut stand_in.plugin);
        stand_in.split_by_group = false;
        // The TypeScript `cssVarNames` map lists base names only.
        stand_in.contexts = false;
        targets.insert("css".to_owned(), stand_in);
    }
    if let Some(prefix) = prefix_override {
        for target in targets.values_mut() {
            target.prefix = Some(prefix.to_owned());
        }
    }
    Config {
        project: config.project.clone(),
        targets,
        validation: config.validation.clone(),
        tests: config.tests.clone(),
        audit: config.audit.clone(),
    }
}

/// Runs the project's stylesheet targets in memory, as a build would (filters, split groups,
/// contexts), and returns what they emitted. Tooling reads CSS custom property names from it
/// with [`EmitLedger::css_names`]. `check` must be the project's default snapshot.
///
/// # Errors
/// A generator error, or [`CompileError::ContextResolution`] when a context one of the
/// stylesheet targets needs fails to resolve.
pub fn stylesheet_ledger_with_resolver(
    config: &Config,
    check: &CheckOutput,
    resolver_doc: Option<&ResolverDocument>,
    resolve: impl Fn(&BTreeMap<String, String>) -> ResolverRunOutput,
    prefix_override: Option<&str>,
    tolerate_failed_contexts: bool,
) -> Result<EmitLedger, CompileError> {
    let stylesheets = stylesheet_config(config, prefix_override);
    run_targets(
        &stylesheets,
        check,
        None,
        resolver_doc,
        &resolve,
        RunMode::Exhaustive {
            tolerate_failures: tolerate_failed_contexts,
        },
    )
    .map(|out| out.ledger)
}

/// [`stylesheet_ledger_with_resolver`] for a project on disk.
///
/// # Errors
/// Same as [`stylesheet_ledger_with_resolver`].
pub fn stylesheet_ledger(
    config: &Config,
    check: &CheckOutput,
    base_dir: &Path,
    prefix_override: Option<&str>,
    tolerate_failed_contexts: bool,
) -> Result<EmitLedger, CompileError> {
    let session = load_target_resolver(config, base_dir);
    let resolver_doc = session.as_ref().map(PreparedResolver::document);
    stylesheet_ledger_with_resolver(
        config,
        check,
        resolver_doc,
        |inputs| match &session {
            Some(session) => session.resolve(inputs, config.validation.strict),
            None => ResolverRunOutput::default(),
        },
        prefix_override,
        tolerate_failed_contexts,
    )
}

/// What the stylesheet targets of the project at `manifest_path` emit in its default build
/// (see [`stylesheet_ledger`]).
///
/// # Errors
/// The project cannot be loaded, or see [`stylesheet_ledger_with_resolver`].
pub fn project_stylesheet_ledger(manifest_path: &Path) -> Result<EmitLedger, CompileError> {
    let check = load_snapshot(manifest_path, &BTreeMap::new(), false)?;
    if let Ok((config, base_dir)) = Config::load_from_target(manifest_path) {
        return stylesheet_ledger(&config, &check, &base_dir, None, true);
    }
    let config = Config {
        project: kento_core::ProjectConfig {
            name: String::new(),
            spec: "2025.10".to_owned(),
            resolver: None,
            sources: Vec::new(),
        },
        targets: BTreeMap::new(),
        validation: kento_core::ValidationConfig::default(),
        tests: kento_core::TestsConfig::default(),
        audit: kento_core::AuditConfig::default(),
    };
    stylesheet_ledger_with_resolver(
        &config,
        &check,
        None,
        |_| ResolverRunOutput::default(),
        None,
        true,
    )
}

/// Which runs of the shared [`MultiAxisIR`] a built-in generator consumes for `target`
/// (`contexts = true`), following the rendering branch it will actually take. `None` for
/// generators that do not read the IR: they resolve the contexts they need themselves, or
/// use none.
fn shared_ir_need(target: &TargetConfig, ir: &MultiAxisIR) -> Option<ContextNeed> {
    let plugin = target.plugin.as_str();
    let is_tailwind = matches!(plugin, "tailwind" | "tailwindcss");
    let is_lit = matches!(plugin, "lit" | "css-sheet" | "constructable-css");
    match plugin {
        // Lit renders through the CSS generator over an identical IR of its own.
        _ if plugin == "css" || is_tailwind || is_lit => {
            // Uniwind variants and `light-dark()` pairs are written from single-axis slices.
            // Without a resolved light/dark pair, `light_dark` falls back to the regular
            // renderer, which also writes compound blocks.
            let light_dark_pair = || {
                ir.axes.iter().any(|axis| {
                    let slices = ir.axis_slices.get(&axis.name);
                    ["light", "dark"].iter().all(|ctx| {
                        axis.values.iter().any(|v| v == ctx)
                            && slices.is_some_and(|s| s.contains_key(*ctx))
                    })
                })
            };
            let slices_only = (is_tailwind && target.uniwind)
                || (!is_tailwind && target.light_dark && light_dark_pair());
            Some(if slices_only {
                ContextNeed::SingleAxis
            } else {
                ContextNeed::All
            })
        }
        "typescript" | "react-native" | "react-native-stylesheet" => Some(ContextNeed::All),
        "flutter" | "dart" | "swift" | "swiftui" | "kotlin" | "compose" | "tokens-studio"
        | "figma" | "figma-variables" | "docs" | "documentation" | "html" => {
            Some(ContextNeed::PrimaryAxis)
        }
        _ => None,
    }
}

fn is_docs_plugin(plugin: &str) -> bool {
    matches!(plugin, "docs" | "documentation" | "html")
}

/// One unit of generation: a whole target, or one split group of it.
struct TargetRun<'a> {
    id: &'a str,
    group: Option<String>,
    target: TargetConfig,
    tokens: Cow<'a, BTreeMap<TokenPath, ResolvedToken>>,
}

/// The multi-context IR for one run, built on demand so only one run's IR is alive at a time
/// (every snapshot clones its graph). The per-target filter is kept across a target's groups.
fn run_ir<'a, 'ir>(
    shared: Option<&'ir MultiAxisIR>,
    cache: &mut Option<(&'a str, MultiAxisIR)>,
    run: &TargetRun<'a>,
) -> Option<Cow<'ir, MultiAxisIR>> {
    let shared = shared.filter(|_| run.target.contexts)?;
    if run.target.include.is_empty() && run.target.exclude.is_empty() {
        return Some(match &run.group {
            None => Cow::Borrowed(shared),
            Some(group) => {
                Cow::Owned(shared.restrict_where(|path| filter::top_level_group(path) == group))
            }
        });
    }
    if run.group.is_none() {
        return Some(Cow::Owned(shared.filter_for_target(&run.target)));
    }
    if cache.as_ref().is_none_or(|(id, _)| *id != run.id) {
        *cache = Some((run.id, shared.filter_for_target(&run.target)));
    }
    // The group's file holds the group's tokens in every context, including the ones only a
    // context defines (which have no base path to match).
    let group = run.group.as_deref()?;
    cache
        .as_ref()
        .map(|(_, ir)| Cow::Owned(ir.restrict_where(|path| filter::top_level_group(path) == group)))
}

/// Whether `target`'s generator reads any context besides the build's own: from the shared
/// IR, or by resolving contexts itself (the built-in generators [`dispatch_target`] hands the
/// resolver to). The rest write the default context only, and so do external WASM plugins,
/// which are given neither the IR nor the resolver.
fn consumes_contexts(
    target: &TargetConfig,
    shared_ir: Option<&MultiAxisIR>,
    resolver_doc: Option<&ResolverDocument>,
) -> bool {
    if !target.contexts {
        return false;
    }
    if shared_ir.is_some_and(|ir| shared_ir_need(target, ir).is_some()) {
        return true;
    }
    resolver_doc.is_some()
        && matches!(
            target.plugin.as_str(),
            "scss"
                | "sass"
                | "stylex"
                | "vanilla-extract"
                | "android-xml"
                | "xml"
                | "xcassets"
                | "ios-xcassets"
                | "lit"
                | "css-sheet"
                | "constructable-css"
                | "panda"
                | "pandacss"
        )
}

/// The non-default runs of `ir` that a generator with `need` reads.
fn snapshots_read(ir: &MultiAxisIR, need: ContextNeed) -> impl Iterator<Item = &ContextSnapshot> {
    let primary = ir.primary_axis().map(|a| &a.name);
    let slices = ir
        .axis_slices
        .iter()
        .filter(move |(axis, _)| need != ContextNeed::PrimaryAxis || Some(*axis) == primary)
        .flat_map(|(_, slices)| slices.values().map(std::sync::Arc::as_ref));
    let combinations = ir
        .combinations
        .iter()
        .filter(move |_| need == ContextNeed::All);
    slices.chain(combinations)
}

/// The tokens a `split_by_group` target would drop because only a non-default context defines
/// them and their top-level group has no file (`groups` are the ones that have), and the
/// context runs that failed while looking.
///
/// Whether a token is the target's to emit is the generator's call, not a second model of
/// it: the generator runs once more over just those tokens, with an empty default context and
/// a ledger of its own, and a token counts when the generator records it (or reports that it
/// cannot place it). A number that an asset catalog never emits is therefore not stranded.
/// This runs once per target, also when no group has a file at all. A target whose generator
/// reads the shared IR is not run again when no context defines such a token.
#[allow(clippy::too_many_arguments)]
fn tokens_without_a_group_file(
    config: &Config,
    check: &CheckOutput,
    base_dir: Option<&Path>,
    resolver_doc: Option<&ResolverDocument>,
    shared_ir: Option<&MultiAxisIR>,
    resolve: &impl Fn(&BTreeMap<String, String>) -> ResolverRunOutput,
    (id, target): (&str, &kento_core::TargetConfig),
    groups: Option<&BTreeSet<&str>>,
) -> (Vec<StrandedToken>, Vec<ContextFailure>) {
    let mut probe_target = target.clone();
    if let Some(dir) = base_dir {
        probe_target.output = dir.join(&target.output);
    }
    let candidate = |path: &TokenPath| {
        groups.is_none_or(|g| !g.contains(filter::top_level_group(path)))
            && filter::matches_target_filters(path, &probe_target)
    };
    // Path -> the first context that defines it.
    let candidates: std::cell::RefCell<BTreeMap<TokenPath, String>> =
        std::cell::RefCell::new(BTreeMap::new());
    let failures: std::cell::RefCell<Vec<ContextFailure>> = std::cell::RefCell::new(Vec::new());
    let note = |path: &TokenPath, inputs: &BTreeMap<String, String>| {
        if candidate(path) {
            candidates
                .borrow_mut()
                .entry(path.clone())
                .or_insert_with(|| varied_context(inputs, &check.active_contexts));
        }
    };

    // What the generator would read from the shared IR is looked at in place first: the IR is
    // copied (once, already cut down) only when some token is in question.
    let shared = shared_ir.and_then(|ir| Some((ir, shared_ir_need(&probe_target, ir)?)));
    if let Some((ir, need)) = shared {
        for snap in snapshots_read(ir, need) {
            for path in snap.resolved.keys() {
                note(path, &snap.inputs);
            }
        }
        if candidates.borrow().is_empty() {
            return (Vec::new(), Vec::new());
        }
    }
    let ir = shared.map(|(ir, _)| ir.restrict_where(candidate));
    let probe_resolve = |inputs: &BTreeMap<String, String>| {
        let mut context_run = resolve(inputs);
        // A failed run is reported as such; what it leaves behind says nothing.
        if let Some(failure) =
            ContextFailure::from_run(inputs, &check.active_contexts, &context_run)
        {
            failures.borrow_mut().push(failure);
        } else {
            for path in context_run.resolution.tokens.keys() {
                note(path, inputs);
            }
        }
        context_run
            .resolution
            .tokens
            .retain(|path, _| candidate(path));
        context_run
    };

    let nothing = BTreeMap::new();
    let ctx = GenerateContext {
        graph: &check.graph,
        resolved: &nothing,
        target: &probe_target,
    };
    let (generated, probe) = ledger::capture(|| {
        ledger::begin_target(id, &probe_target.plugin, &probe_target.output);
        dispatch_target(
            config,
            check,
            base_dir,
            &ctx,
            resolver_doc,
            ir.as_ref(),
            &probe_resolve,
            None,
        )
    });
    // If the generator cannot run on these tokens at all, nothing vouches for dropping them.
    let emitted: Option<BTreeSet<&TokenPath>> = generated
        .is_ok()
        .then(|| probe.records().iter().map(|r| &r.path).collect());
    // A format that declares tokens from the default context needs the token itself there:
    // a file for its group (from some other token) would still have no declaration for it.
    let unplaced: BTreeMap<&TokenPath, &ledger::Unplaced> =
        probe.unplaced().iter().map(|u| (&u.path, u)).collect();
    let stranded = candidates
        .into_inner()
        .into_iter()
        .filter_map(|(path, context)| {
            if let Some(unplaced) = unplaced.get(&path) {
                return Some(StrandedToken::unplaced(unplaced));
            }
            emitted
                .as_ref()
                .is_none_or(|e| e.contains(&path))
                .then(|| StrandedToken {
                    group: filter::top_level_group(&path).to_owned(),
                    path: path.as_str().to_owned(),
                    target: id.to_owned(),
                    plugin: target.plugin.clone(),
                    context,
                    reason: StrandedReason::NoGroupFile,
                    other_context: None,
                })
        })
        .collect();
    (stranded, failures.into_inner())
}

// An arbitrary resolver closure may fail on a combination even if its
// single-axis runs look independent. Only a prepared build can prove otherwise.
#[derive(Clone, Copy)]
pub(crate) enum RunMode {
    Prepared,
    Exhaustive { tolerate_failures: bool },
}

#[allow(clippy::too_many_lines)]
pub(crate) fn run_targets(
    config: &Config,
    check: &CheckOutput,
    base_dir: Option<&Path>,
    resolver_doc: Option<&ResolverDocument>,
    resolve: &impl Fn(&BTreeMap<String, String>) -> ResolverRunOutput,
    mode: RunMode,
) -> Result<BuildOutput, CompileError> {
    let mut omitted = Vec::new();
    let delta_only = matches!(mode, RunMode::Prepared)
        && check.error_count() == 0
        && config.targets.values().filter(|t| t.contexts).all(|t| {
            matches!(
                t.plugin.as_str(),
                "css" | "typescript" | "react-native" | "react-native-stylesheet"
            ) && !t.light_dark
                && !t.split_by_group
                && t.include.is_empty()
                && t.exclude.is_empty()
        });
    let needs_contexts = config.targets.values().any(|t| t.contexts);
    let shared_ir = if needs_contexts && let Some(doc) = resolver_doc {
        let baseline = ContextSnapshot {
            inputs: check.active_contexts.clone(),
            graph: check.graph.clone(),
            resolved: check.resolved.clone(),
            context_origins: check.context_origins.clone(),
        };
        let ir = MultiAxisIR::build_for_targets(
            doc,
            &check.active_contexts,
            baseline,
            &resolve,
            delta_only.then_some(&mut omitted),
        );
        if ir.axes.is_empty() { None } else { Some(ir) }
    } else {
        None
    };

    let mut runs: Vec<TargetRun<'_>> = Vec::new();
    for (id, target) in &config.targets {
        let mut resolved_target = target.clone();
        if let Some(dir) = base_dir {
            resolved_target.output = dir.join(&target.output);
        }

        let filtered = if resolved_target.include.is_empty() && resolved_target.exclude.is_empty() {
            Cow::Borrowed(&check.resolved)
        } else {
            Cow::Owned(filter::filter_resolved(&check.resolved, &resolved_target))
        };

        if resolved_target.split_by_group {
            let ext = fallback_ext_for_plugin(&resolved_target.plugin);
            for (group, group_tokens) in filter::split_by_top_level_group(&filtered) {
                let mut group_target = resolved_target.clone();
                group_target.output =
                    filter::split_output_path(&resolved_target.output, &group, ext);
                runs.push(TargetRun {
                    id,
                    group: Some(group),
                    target: group_target,
                    tokens: Cow::Owned(group_tokens),
                });
            }
        } else {
            runs.push(TargetRun {
                id,
                group: None,
                target: resolved_target,
                tokens: filtered,
            });
        }
    }

    // Everything except docs generates first, recording what it emits.
    let mut slots: Vec<Option<Vec<GeneratedFile>>> = Vec::with_capacity(runs.len());
    let mut ir_cache = None;

    // Context runs that failed, keyed by what they varied, with the targets that need them.
    // Generators skip a failed run, which would silently drop that context from the output.
    let mut failed_contexts: BTreeMap<BTreeMap<String, String>, ContextFailure> = BTreeMap::new();
    let seen_failures: std::cell::RefCell<Vec<ContextFailure>> =
        std::cell::RefCell::new(Vec::new());
    // Generators that resolve contexts themselves go through this, so exactly the runs a
    // target asks for are tracked.
    let tracked_resolve = |inputs: &BTreeMap<String, String>| {
        let run = resolve(inputs);
        if let Some(failure) = ContextFailure::from_run(inputs, &check.active_contexts, &run) {
            seen_failures.borrow_mut().push(failure);
        }
        run
    };
    let mut note_failures = |id: &str, failures: Vec<ContextFailure>| {
        for failure in failures {
            failed_contexts
                .entry(failure.varied.clone())
                .or_insert(failure)
                .targets
                .insert(id.to_owned());
        }
    };
    // The split groups each target is written as.
    let mut target_groups: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for run in &runs {
        if let Some(group) = &run.group {
            target_groups.entry(run.id).or_default().insert(group);
        }
    }
    // Targets that read the shared IR need the runs their generator consumes. This holds per
    // configured target, not per run: a split target whose filtered default context is empty
    // has no run at all, and a context it would have written may still have failed.
    if let Some(ir) = &shared_ir {
        for (id, target) in &config.targets {
            if target.contexts
                && let Some(need) = shared_ir_need(target, ir)
            {
                note_failures(id, ir.failures(need));
            }
        }
    }
    let (generated, mut ledger) = ledger::capture(|| {
        // A configured target counts even when a filter leaves it nothing to generate.
        for (id, target) in &config.targets {
            if !is_docs_plugin(&target.plugin) {
                ledger::declare_target(id, &target.plugin);
            }
        }
        for run in &runs {
            if is_docs_plugin(&run.target.plugin) {
                slots.push(None);
                continue;
            }
            ledger::begin_target(run.id, &run.target.plugin, &run.target.output);
            let ir = run_ir(shared_ir.as_ref(), &mut ir_cache, run);
            let ctx = GenerateContext {
                graph: &check.graph,
                resolved: &run.tokens,
                target: &run.target,
            };
            // A split group's file holds that group's tokens in every context, like its base
            // block: a context run handed to the group's generator is cut down to the group.
            let group_resolve = |inputs: &BTreeMap<String, String>| {
                let mut context_run = tracked_resolve(inputs);
                if let Some(group) = run.group.as_deref() {
                    context_run
                        .resolution
                        .tokens
                        .retain(|path, _| filter::top_level_group(path) == group);
                }
                context_run
            };
            slots.push(Some(dispatch_target(
                config,
                check,
                base_dir,
                &ctx,
                resolver_doc,
                ir.as_deref(),
                &group_resolve,
                None,
            )?));
            if !omitted.is_empty()
                && run.target.plugin == "css"
                && let Some(ir) = ir.as_deref()
            {
                // CSS records each rendered key even when no compound block
                // survives the diff. Names depend only on path and target.
                for inputs in &omitted {
                    let labels = ir
                        .axes
                        .iter()
                        .map(|axis| format!("{}={}", axis.name, inputs[&axis.name]))
                        .collect::<Vec<_>>();
                    ledger::record_css_union(&labels);
                }
            }
            // What a generator resolved itself is what it consumed, except where its need was
            // already taken from the shared IR (Lit resolves every run before picking a branch).
            let resolved_itself = seen_failures.take();
            let from_shared_ir = shared_ir
                .as_ref()
                .is_some_and(|ir| shared_ir_need(&run.target, ir).is_some());
            if !from_shared_ir {
                note_failures(run.id, resolved_itself);
            }
        }
        Ok::<(), CompileError>(())
    });
    generated?;
    let conflicts = role_conflicts(config, ledger.roles_seen());
    if !conflicts.is_empty() {
        return Err(CompileError::RoleConflicts(RoleConflictReport(conflicts)));
    }
    let notes = role_notes(config, ledger.roles_seen());
    let mut stranded: BTreeMap<(String, String), StrandedToken> = BTreeMap::new();
    for (id, target) in &config.targets {
        if target.split_by_group
            && !is_docs_plugin(&target.plugin)
            && consumes_contexts(target, shared_ir.as_ref(), resolver_doc)
        {
            let groups = target_groups.get(id.as_str());
            let (tokens, failures) = tokens_without_a_group_file(
                config,
                check,
                base_dir,
                resolver_doc,
                shared_ir.as_ref(),
                resolve,
                (id, target),
                groups,
            );
            for token in tokens {
                stranded.insert((id.clone(), token.path.clone()), token);
            }
            // A target with no run at all resolved nothing during generation, so the runs its
            // generator asked for here are the only record of the contexts it needs. (With
            // runs, generation already noted them; a reader of the shared IR is covered above.)
            let from_shared_ir = shared_ir
                .as_ref()
                .is_some_and(|ir| shared_ir_need(target, ir).is_some());
            if groups.is_none() && !from_shared_ir {
                note_failures(id, failures);
            }
        }
    }
    for unplaced in ledger.unplaced() {
        stranded
            .entry((
                unplaced.target.to_string(),
                unplaced.path.as_str().to_owned(),
            ))
            .or_insert_with(|| StrandedToken::unplaced(unplaced));
    }
    // Generators that are handed themes by context name alone report that name; the axis it
    // belongs to is the resolver's to say.
    for token in stranded.values_mut() {
        if !token.context.contains('=')
            && let Some(axis) = resolver_doc.and_then(|doc| {
                doc.modifiers_in_order()
                    .into_iter()
                    .find(|(_, modifier)| modifier.contexts.contains_key(&token.context))
                    .map(|(axis, _)| axis)
            })
        {
            token.context = format!("{axis}={}", token.context);
        }
    }
    if !stranded.is_empty() {
        return Err(CompileError::StrandedTokens(StrandedTokenReport(
            stranded.into_values().collect(),
        )));
    }
    if !matches!(
        mode,
        RunMode::Exhaustive {
            tolerate_failures: true
        }
    ) && !failed_contexts.is_empty()
    {
        return Err(CompileError::ContextResolution(ContextFailureReport(
            failed_contexts.into_values().collect(),
        )));
    }

    // Docs render last, from the ledger of the targets configured in this same build.
    for (run, slot) in runs.iter().zip(&mut slots) {
        if slot.is_none() {
            let ir = run_ir(shared_ir.as_ref(), &mut ir_cache, run);
            let ctx = GenerateContext {
                graph: &check.graph,
                resolved: &run.tokens,
                target: &run.target,
            };
            *slot = Some(dispatch_target(
                config,
                check,
                base_dir,
                &ctx,
                resolver_doc,
                ir.as_deref(),
                resolve,
                Some(&ledger),
            )?);
        }
    }

    let mut files = Vec::new();
    for (run, slot) in runs.iter().zip(slots) {
        for file in slot.unwrap_or_default() {
            ledger.add_writer(
                run.id,
                &run.target.plugin,
                run.group.as_deref(),
                &file.path,
                run.group.as_ref().and_then(|_| run.tokens.keys().next()),
            );
            files.push(file);
        }
    }

    Ok(BuildOutput {
        files,
        ledger,
        notes,
    })
}

/// The part of `inputs` that differs from the build's baseline, as `axis=value[,…]`.
fn varied_context(
    inputs: &BTreeMap<String, String>,
    baseline: &BTreeMap<String, String>,
) -> String {
    format_context_key(
        &inputs
            .iter()
            .filter(|(axis, value)| baseline.get(*axis) != Some(*value))
            .map(|(axis, value)| (axis.clone(), value.clone()))
            .collect(),
    )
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

#[allow(clippy::too_many_lines, clippy::too_many_arguments)]
fn dispatch_target(
    config: &Config,
    check: &CheckOutput,
    base_dir: Option<&Path>,
    ctx: &GenerateContext<'_>,
    resolver_doc: Option<&ResolverDocument>,
    multi_ir: Option<&MultiAxisIR>,
    resolve: &impl Fn(&BTreeMap<String, String>) -> ResolverRunOutput,
    docs_ledger: Option<&EmitLedger>,
) -> Result<Vec<GeneratedFile>, CompileError> {
    let target = ctx.target;
    match target.plugin.as_str() {
        "css" | "tailwind" | "tailwindcss" => {
            if let Some(ir) = multi_ir {
                Ok(vec![context_stylesheet_from_ir(ctx, ir)])
            } else if target.plugin == "css" {
                Ok(CssGenerator.generate(ctx)?)
            } else {
                Ok(TailwindGenerator.generate(ctx)?)
            }
        }
        "json" => Ok(JsonGenerator.generate(ctx)?),
        "typescript" => {
            if let Some(ir) = multi_ir {
                Ok(vec![GeneratedFile {
                    path: target.output.clone(),
                    contents: typescript::multi_axis_typescript(ir, target),
                }])
            } else {
                Ok(TypeScriptGenerator.generate(ctx)?)
            }
        }
        "tailwind-v3" | "tailwindcss-v3" => Ok(TailwindV3Generator.generate(ctx)?),
        "scss" | "sass" => {
            if target.contexts
                && let Some(doc) = resolver_doc
            {
                Ok(vec![scss::multi_context_scss(
                    ctx,
                    doc,
                    &check.active_contexts,
                    resolve,
                )])
            } else {
                Ok(ScssGenerator.generate(ctx)?)
            }
        }
        "stylex" => {
            if target.contexts
                && let Some(doc) = resolver_doc
            {
                Ok(vec![css_in_js::multi_context_stylex(
                    ctx,
                    doc,
                    &check.active_contexts,
                    resolve,
                )?])
            } else {
                Ok(StylexGenerator.generate(ctx)?)
            }
        }
        "vanilla-extract" => {
            if target.contexts
                && let Some(doc) = resolver_doc
            {
                Ok(vec![css_in_js::multi_context_vanilla_extract(
                    ctx,
                    doc,
                    &check.active_contexts,
                    resolve,
                )?])
            } else {
                Ok(VanillaExtractGenerator.generate(ctx)?)
            }
        }
        "flutter" | "dart" => {
            if let Some(ir) = multi_ir {
                let themes = ir.primary_axis_tokens();
                if !themes.is_empty() {
                    return Ok(vec![GeneratedFile {
                        path: target.output.clone(),
                        contents: render_multi_context_flutter(
                            ctx.resolved,
                            &themes,
                            target.rem_base,
                        ),
                    }]);
                }
            }
            Ok(FlutterGenerator.generate(ctx)?)
        }
        "android-xml" | "xml" => {
            if target.contexts
                && let Some(doc) = resolver_doc
            {
                Ok(android_xml::multi_context_android_xml(
                    ctx,
                    doc,
                    &check.active_contexts,
                    resolve,
                ))
            } else {
                Ok(AndroidXmlGenerator.generate(ctx)?)
            }
        }
        "xcassets" | "ios-xcassets" => {
            if target.contexts
                && let Some(doc) = resolver_doc
            {
                Ok(xcassets::multi_context_xcassets(
                    ctx,
                    doc,
                    &check.active_contexts,
                    resolve,
                ))
            } else {
                Ok(XcassetsGenerator.generate(ctx)?)
            }
        }
        "tokens-studio" => {
            if let Some(ir) = multi_ir {
                let sets = ir.primary_axis_tokens();
                if !sets.is_empty() {
                    let default_name = ir
                        .primary_axis()
                        .map_or("global", |a| a.default_value.as_str());
                    let mut options = interop::tokens_studio_options(target)?;
                    // Each mode's own graph says which of its tokens are references there.
                    if let Some(slices) = ir
                        .primary_axis()
                        .and_then(|axis| ir.axis_slices.get(&axis.name))
                    {
                        options.set_graphs = slices
                            .iter()
                            .map(|(mode, snapshot)| (mode.clone(), &snapshot.graph))
                            .collect();
                        // And what each mode's own sources set, the default mode's too.
                        if let Some(axis) = ir.primary_axis() {
                            options.set_origins = slices
                                .iter()
                                .filter_map(|(mode, snapshot)| {
                                    let declared = snapshot.context_origins.get(&axis.name)?;
                                    Some((mode.clone(), declared))
                                })
                                .collect();
                        }
                    }
                    let payload = interop::export_tokens_studio_with(
                        ctx.graph,
                        default_name,
                        &sets,
                        &options,
                    );
                    let contents = serde_json::to_string_pretty(&payload).map_err(|err| {
                        PluginError::Generation {
                            plugin: "tokens-studio".to_owned(),
                            message: err.to_string(),
                        }
                    })?;
                    return Ok(vec![GeneratedFile {
                        path: target.output.clone(),
                        contents: format!("{contents}\n"),
                    }]);
                }
            }
            Ok(TokensStudioGenerator.generate(ctx)?)
        }
        "lit" | "css-sheet" | "constructable-css" => {
            if target.contexts
                && let Some(doc) = resolver_doc
            {
                Ok(vec![lit::multi_context_lit(
                    ctx,
                    doc,
                    &check.active_contexts,
                    resolve,
                )])
            } else {
                Ok(LitGenerator.generate(ctx)?)
            }
        }
        "dtcg-bundle" | "dtcg" => Ok(DtcgBundleGenerator.generate(ctx)?),
        "panda" | "pandacss" => {
            if target.contexts
                && let Some(doc) = resolver_doc
            {
                Ok(vec![panda::multi_context_panda(
                    ctx,
                    doc,
                    &check.active_contexts,
                    resolve,
                )])
            } else {
                Ok(PandaGenerator.generate(ctx)?)
            }
        }
        "unocss" | "uno" => Ok(UnoCssGenerator.generate(ctx)?),
        "swift" | "swiftui" => {
            if let Some(ir) = multi_ir {
                let themes = ir.primary_axis_tokens();
                if !themes.is_empty() {
                    return Ok(vec![GeneratedFile {
                        path: target.output.clone(),
                        contents: render_multi_context_swift(
                            ctx.resolved,
                            &themes,
                            target.rem_base,
                        ),
                    }]);
                }
            }
            Ok(SwiftGenerator.generate(ctx)?)
        }
        "kotlin" | "compose" => {
            if let Some(ir) = multi_ir {
                let themes = ir.primary_axis_tokens();
                if !themes.is_empty() {
                    let default_name = ir
                        .primary_axis()
                        .map_or("light", |a| a.default_value.as_str());
                    return Ok(vec![GeneratedFile {
                        path: target.output.clone(),
                        contents: kotlin::render_multi_context_kotlin_for(
                            default_name,
                            ctx.resolved,
                            &themes,
                            target.rem_base,
                            target.roles,
                        ),
                    }]);
                }
            }
            Ok(KotlinGenerator.generate(ctx)?)
        }
        "docs" | "documentation" | "html" => {
            let project_name = if config.project.name.trim().is_empty() {
                "Design Tokens"
            } else {
                config.project.name.as_str()
            };
            let mut out_path = target.output.clone();
            if out_path.extension().is_none() {
                out_path.push("index.html");
            }
            let multi = multi_ir.and_then(|ir| {
                let snapshots = ir.primary_axis_snapshots();
                (snapshots.len() > 1).then(|| {
                    let default_name = ir
                        .primary_axis()
                        .map_or_else(|| "default".to_owned(), |a| a.default_value.clone());
                    let axis = ir.primary_axis().map_or("", |a| a.name.as_str());
                    (axis, default_name, snapshots)
                })
            });
            let catalog = match &multi {
                Some((axis, default_name, snapshots)) => docs::Catalog::Multi {
                    primary_axis: axis,
                    default_context: default_name,
                    snapshots,
                },
                None => docs::Catalog::Single {
                    graph: ctx.graph,
                    resolved: ctx.resolved,
                    active_contexts: &check.active_contexts,
                },
            };
            let html = docs::render_catalog(project_name, &catalog, docs_ledger, target.rem_base);
            Ok(vec![GeneratedFile {
                path: out_path,
                contents: html,
            }])
        }
        "figma" | "figma-variables" => {
            if let Some(ir) = multi_ir {
                let modes = ir.primary_axis_tokens();
                if !modes.is_empty() {
                    let default_name = ir
                        .primary_axis()
                        .map_or("default", |a| a.default_value.as_str());
                    let payload = interop::export_figma(
                        ctx.graph,
                        default_name,
                        &modes,
                        target.preserve_references,
                        target.rem_base,
                        target.roles,
                    );
                    let contents = serde_json::to_string_pretty(&payload).map_err(|err| {
                        PluginError::Generation {
                            plugin: "figma".to_owned(),
                            message: err.to_string(),
                        }
                    })?;
                    return Ok(vec![GeneratedFile {
                        path: target.output.clone(),
                        contents: format!("{contents}\n"),
                    }]);
                }
            }
            Ok(FigmaGenerator.generate(ctx)?)
        }
        "react-native" | "react-native-stylesheet" => {
            if let Some(ir) = multi_ir {
                Ok(vec![GeneratedFile {
                    path: target.output.clone(),
                    contents: react_native::multi_axis_rn(ir, target.rem_base),
                }])
            } else {
                Ok(ReactNativeGenerator.generate(ctx)?)
            }
        }
        other => match base_dir {
            Some(dir) => generate_external_or_err(other, dir, ctx),
            None => Err(CompileError::UnknownPlugin(other.to_owned())),
        },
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

/// Runs `render` with a resolver that notes every context run that fails. Generators skip a
/// failed run, so without this a direct caller would get output that silently lacks a context.
/// What `render` reports it cannot place ([`ledger::unplaced`]) fails the call the same way:
/// outside a build there is no ledger of the build's to catch it.
///
/// # Errors
/// [`CompileError::ContextResolution`] listing every run `render` asked for that failed;
/// [`CompileError::StrandedTokens`] listing every token only a non-default context defines
/// that the format has no declaration for.
pub(crate) fn require_contexts<R>(
    base_contexts: &BTreeMap<String, String>,
    resolve: impl Fn(&BTreeMap<String, String>) -> ResolverRunOutput,
    render: impl FnOnce(&dyn Fn(&BTreeMap<String, String>) -> ResolverRunOutput) -> R,
) -> Result<R, CompileError> {
    let failed: std::cell::RefCell<BTreeMap<BTreeMap<String, String>, ContextFailure>> =
        std::cell::RefCell::new(BTreeMap::new());
    let (rendered, unplaced) = ledger::unplaced_during(|| {
        render(&|inputs| {
            let run = resolve(inputs);
            if let Some(failure) = ContextFailure::from_run(inputs, base_contexts, &run) {
                failed
                    .borrow_mut()
                    .entry(failure.varied.clone())
                    .or_insert(failure);
            }
            run
        })
    });
    let failed = failed.into_inner();
    if !failed.is_empty() {
        return Err(CompileError::ContextResolution(ContextFailureReport(
            failed.into_values().collect(),
        )));
    }
    if !unplaced.is_empty() {
        return Err(CompileError::StrandedTokens(StrandedTokenReport(
            unplaced.iter().map(StrandedToken::unplaced).collect(),
        )));
    }
    Ok(rendered)
}

/// Runs `render` and fails when it reports a token it has nowhere to write
/// ([`ledger::unplaced`]), for renderers called outside a build.
///
/// # Errors
/// [`CompileError::StrandedTokens`] listing every such token.
pub(crate) fn require_placed<R>(render: impl FnOnce() -> R) -> Result<R, CompileError> {
    let (rendered, unplaced) = ledger::unplaced_during(render);
    if unplaced.is_empty() {
        Ok(rendered)
    } else {
        Err(CompileError::StrandedTokens(StrandedTokenReport(
            unplaced.iter().map(StrandedToken::unplaced).collect(),
        )))
    }
}

/// Fails when a run of `ir` that a consumer with `need` reads did not resolve.
pub(crate) fn require_ir_runs(ir: &MultiAxisIR, need: ContextNeed) -> Result<(), CompileError> {
    let failed = ir.failures(need);
    if failed.is_empty() {
        Ok(())
    } else {
        Err(CompileError::ContextResolution(ContextFailureReport(
            failed,
        )))
    }
}

/// Generates CSS or Tailwind for a resolver project, including orthogonal multi-axis modifier
/// overrides and compound interaction blocks when needed.
///
/// # Errors
/// [`CompileError::ContextResolution`] when a context run the stylesheet is written from
/// fails to resolve: the output would silently lack it.
pub fn generate_context_stylesheet(
    base_ctx: &GenerateContext<'_>,
    doc: &ResolverDocument,
    base_contexts: &BTreeMap<String, String>,
    resolve: impl Fn(&BTreeMap<String, String>) -> ResolverRunOutput,
) -> Result<GeneratedFile, CompileError> {
    let ir = stylesheet_ir(base_ctx, doc, base_contexts, &resolve);
    generate_context_stylesheet_from_ir(base_ctx, &ir)
}

/// [`generate_context_stylesheet`] that skips failed context runs; the caller accounts for them.
pub(crate) fn context_stylesheet(
    base_ctx: &GenerateContext<'_>,
    doc: &ResolverDocument,
    base_contexts: &BTreeMap<String, String>,
    resolve: impl Fn(&BTreeMap<String, String>) -> ResolverRunOutput,
) -> GeneratedFile {
    let ir = stylesheet_ir(base_ctx, doc, base_contexts, &resolve);
    context_stylesheet_from_ir(base_ctx, &ir)
}

fn stylesheet_ir(
    base_ctx: &GenerateContext<'_>,
    doc: &ResolverDocument,
    base_contexts: &BTreeMap<String, String>,
    resolve: &impl Fn(&BTreeMap<String, String>) -> ResolverRunOutput,
) -> MultiAxisIR {
    let baseline = ContextSnapshot {
        inputs: base_contexts.clone(),
        graph: base_ctx.graph.clone(),
        resolved: base_ctx.resolved.clone(),
        context_origins: BTreeMap::new(),
    };
    let ir = MultiAxisIR::build(doc, base_contexts, baseline, resolve);
    if base_ctx.target.include.is_empty() && base_ctx.target.exclude.is_empty() {
        ir
    } else {
        ir.filter_for_target(base_ctx.target)
    }
}

/// Generates CSS or Tailwind directly from a pre-filtered [`MultiAxisIR`].
///
/// # Errors
/// [`CompileError::ContextResolution`] when `ir` records a failed run that the stylesheet
/// would be written from.
pub fn generate_context_stylesheet_from_ir(
    base_ctx: &GenerateContext<'_>,
    ir: &MultiAxisIR,
) -> Result<GeneratedFile, CompileError> {
    require_ir_runs(
        ir,
        shared_ir_need(base_ctx.target, ir).unwrap_or(ContextNeed::All),
    )?;
    Ok(context_stylesheet_from_ir(base_ctx, ir))
}

/// [`generate_context_stylesheet_from_ir`] that writes what resolved; the caller accounts for
/// the failed runs in `ir`.
#[allow(clippy::too_many_lines)]
pub(crate) fn context_stylesheet_from_ir(
    base_ctx: &GenerateContext<'_>,
    ir: &MultiAxisIR,
) -> GeneratedFile {
    if base_ctx.target.uniwind && base_ctx.target.plugin != "css" {
        return stylesheet_file(base_ctx, generate_uniwind_stylesheet_from_ir(base_ctx, ir));
    }

    if base_ctx.target.light_dark
        && base_ctx.target.plugin == "css"
        && let Some(ld_css) = try_generate_light_dark_stylesheet_from_ir(base_ctx, ir)
    {
        return stylesheet_file(base_ctx, ld_css);
    }

    let (mut contents, base_entries, entries) = if base_ctx.target.plugin == "css" {
        let selector = base_ctx.target.base_selector.as_deref().unwrap_or(":root");
        let (css, base) = render_css_and_entries(base_ctx, selector);
        (
            css,
            base,
            render_css_entries as fn(&GenerateContext<'_>) -> BTreeMap<String, String>,
        )
    } else {
        (
            tailwind::render_tailwind(base_ctx),
            tailwind::render_tailwind_entries(base_ctx),
            tailwind::render_tailwind_entries
                as fn(&GenerateContext<'_>) -> BTreeMap<String, String>,
        )
    };

    // Emit independent per-axis selector blocks (no combinatorial explosion when axes are orthogonal).
    let mut axis_entries_map: BTreeMap<(String, String), BTreeMap<String, String>> =
        BTreeMap::new();
    for axis in &ir.axes {
        let Some(slices) = ir.axis_slices.get(&axis.name) else {
            continue;
        };
        for ctx_name in &axis.values {
            if *ctx_name == axis.default_value {
                continue;
            }
            let Some(snap) = slices.get(ctx_name) else {
                continue;
            };
            let override_ctx = GenerateContext {
                graph: &snap.graph,
                resolved: &snap.resolved,
                target: base_ctx.target,
            };
            let override_entries = ledger::in_context(&format!("{}={ctx_name}", axis.name), || {
                entries(&override_ctx)
            });

            let diffs: Vec<(&String, &String)> = override_entries
                .iter()
                .filter(|(k, v)| base_entries.get(*k) != Some(*v))
                .collect();

            if !diffs.is_empty() {
                let selector = resolve_mode_selector(base_ctx.target, &axis.name, ctx_name);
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

            axis_entries_map.insert((axis.name.clone(), ctx_name.clone()), override_entries);
        }
    }

    // Emit compound selector blocks ONLY when two or more non-default axes interact
    // non-orthogonally (differing from CSS cascade superposition of single-axis slices).
    for combo in &ir.combinations {
        let non_default: Vec<(&str, &str)> = ir
            .axes
            .iter()
            .filter_map(|axis| {
                let val = combo.inputs.get(&axis.name)?;
                if val == &axis.default_value {
                    None
                } else {
                    Some((axis.name.as_str(), val.as_str()))
                }
            })
            .collect();
        if non_default.len() < 2 {
            continue;
        }

        let combo_ctx = GenerateContext {
            graph: &combo.graph,
            resolved: &combo.resolved,
            target: base_ctx.target,
        };
        let combo_label = non_default
            .iter()
            .map(|(axis, value)| format!("{axis}={value}"))
            .collect::<Vec<_>>()
            .join(",");
        let combo_entries = ledger::in_context(&combo_label, || entries(&combo_ctx));

        let compound_diffs: Vec<(&String, &String)> = combo_entries
            .iter()
            .filter(|(k, v)| {
                let base_val = base_entries.get(*k);
                let mut predicted = base_val;
                for (axis_name, ctx_name) in &non_default {
                    if let Some(slice_val) = axis_entries_map
                        .get(&((*axis_name).to_owned(), (*ctx_name).to_owned()))
                        .and_then(|m| m.get(*k))
                        && Some(slice_val) != base_val
                    {
                        predicted = Some(slice_val);
                    }
                }
                predicted != Some(*v)
            })
            .collect();

        if !compound_diffs.is_empty() {
            let selector = resolve_compound_mode_selector(base_ctx.target, &non_default);
            write_compound_selector_block(&mut contents, &selector, &compound_diffs);

            if base_ctx.target.gamut_fallbacks {
                let wide_entries = collect_wide_gamut_entries(&combo_ctx);
                let wide_diffs: Vec<(String, String)> = wide_entries
                    .into_iter()
                    .filter(|(k, _)| compound_diffs.iter().any(|(dk, _)| *dk == k))
                    .collect();
                if !wide_diffs.is_empty() {
                    write_compound_supports_wide_gamut_block(&mut contents, &selector, &wide_diffs);
                }
            }
        }
    }

    stylesheet_file(base_ctx, contents)
}

#[must_use]
pub fn load_target_resolver(config: &Config, base_dir: &Path) -> Option<PreparedResolver<'static>> {
    config.project.resolver.as_ref().and_then(|rel| {
        let path = base_dir.join(rel);
        PreparedResolver::file(&path).ok()
    })
}

#[allow(clippy::too_many_lines)]
fn try_generate_light_dark_stylesheet_from_ir(
    base_ctx: &GenerateContext<'_>,
    ir: &MultiAxisIR,
) -> Option<String> {
    // Find a modifier axis with both `light` and `dark` contexts.
    let theme_axis = ir.axes.iter().find(|axis| {
        axis.values.iter().any(|v| v == "light") && axis.values.iter().any(|v| v == "dark")
    })?;
    let theme_slices = ir.axis_slices.get(&theme_axis.name)?;
    let light_snap = theme_slices.get("light")?;
    let dark_snap = theme_slices.get("dark")?;

    let light_ctx = GenerateContext {
        graph: &light_snap.graph,
        resolved: &light_snap.resolved,
        target: base_ctx.target,
    };
    let dark_ctx = GenerateContext {
        graph: &dark_snap.graph,
        resolved: &dark_snap.resolved,
        target: base_ctx.target,
    };

    let light_entries = render_css_entries(&light_ctx);
    let dark_entries = ledger::in_context(&format!("{}=dark", theme_axis.name), || {
        render_css_entries(&dark_ctx)
    });

    // Track which CSS vars are color tokens so we only wrap colors in `light-dark(...)`.
    let color_vars: BTreeSet<String> = light_snap
        .resolved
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
        let dark_sel = resolve_mode_selector(base_ctx.target, &theme_axis.name, "dark");
        write_selector_block(&mut buf, &dark_sel, &remaining_dark_diffs);
    }

    // Emit any additional non-light/non-dark contexts and orthogonal axes (e.g. high-contrast, density=hmi).
    for axis in &ir.axes {
        let Some(slices) = ir.axis_slices.get(&axis.name) else {
            continue;
        };
        for ctx_name in &axis.values {
            if axis.name == theme_axis.name && (ctx_name == "light" || ctx_name == "dark") {
                continue;
            }
            if *ctx_name == axis.default_value {
                continue;
            }
            let Some(snap) = slices.get(ctx_name) else {
                continue;
            };
            let ctx = GenerateContext {
                graph: &snap.graph,
                resolved: &snap.resolved,
                target: base_ctx.target,
            };
            let override_entries = ledger::in_context(&format!("{}={ctx_name}", axis.name), || {
                render_css_entries(&ctx)
            });
            let diffs: Vec<(&String, &String)> = override_entries
                .iter()
                .filter(|(k, v)| light_entries.get(*k) != Some(*v))
                .collect();
            if !diffs.is_empty() {
                let sel = resolve_mode_selector(base_ctx.target, &axis.name, ctx_name);
                write_selector_block(&mut buf, &sel, &diffs);
            }
        }
    }

    if base_ctx.target.forced_colors {
        write_forced_colors_block(&mut buf, &light_ctx, selector);
    }

    Some(buf)
}

struct UniwindVariant {
    name: String,
    entries: BTreeMap<String, String>,
    wide: Vec<(String, String)>,
}

fn generate_uniwind_stylesheet_from_ir(base_ctx: &GenerateContext<'_>, ir: &MultiAxisIR) -> String {
    let base_entries = tailwind::render_tailwind_entries(base_ctx);
    let mut variant_blocks: Vec<UniwindVariant> = Vec::new();

    for axis in &ir.axes {
        let Some(slices) = ir.axis_slices.get(&axis.name) else {
            continue;
        };
        for ctx_name in &axis.values {
            let Some(snap) = slices.get(ctx_name) else {
                continue;
            };
            let ctx = GenerateContext {
                graph: &snap.graph,
                resolved: &snap.resolved,
                target: base_ctx.target,
            };
            let entries = ledger::in_context(&format!("{}={ctx_name}", axis.name), || {
                tailwind::render_tailwind_entries(&ctx)
            });
            let wide = if base_ctx.target.gamut_fallbacks {
                collect_wide_gamut_entries(&ctx)
            } else {
                Vec::new()
            };
            let name = resolve_uniwind_variant_name(base_ctx.target, &axis.name, ctx_name);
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

/// Writes generated artifacts to disk, creating parent directories as needed.
///
/// Fails without writing any contents when two outputs are one file on disk, or when an
/// output path is something other than a regular file. See [`write_build`].
pub fn write_outputs(files: &[GeneratedFile]) -> Result<(), CompileError> {
    write_checked(files, &EmitLedger::default())
}

/// [`write_outputs`] for a build, naming the targets involved when two outputs are one file.
///
/// Two spellings can name one file through symlinks, case folding, Unicode normalization or
/// hard links, and only the filesystem knows. So before any contents are written:
///
/// - a missing output is created empty and exclusively, which proves this call created it
///   (a dangling symlink is refused, not followed);
/// - an existing output must be a regular file and is opened without truncating;
/// - the identities of the open handles are compared, and any repeat is a collision.
///
/// Contents are then written through those same handles, never by reopening a name. When the
/// write is refused, a placeholder is removed only if this call created it, it is still empty
/// and its path still names it; anything else is left alone and listed in the error.
/// Directories created for the outputs stay. Other processes changing the output paths while
/// this runs are not defended against beyond that.
///
/// Identity is device and inode on Unix. Elsewhere it is the canonical path, which does not
/// recognize two hard links to one file.
pub fn write_build(build: &BuildOutput) -> Result<(), CompileError> {
    write_checked(&build.files, &build.ledger)
}

struct OpenOutput<'a> {
    path: &'a Path,
    handle: std::fs::File,
    identity: FileIdentity,
    created: bool,
}

fn open_output(path: &Path) -> std::io::Result<OpenOutput<'_>> {
    use std::io::{Error, ErrorKind};
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let (handle, created) = match std::fs::metadata(path) {
        // Checked before opening: opening a FIFO blocks.
        Ok(meta) if !meta.is_file() => {
            return Err(Error::other(
                "the path exists and is not a regular file (directory, FIFO, device or socket)",
            ));
        }
        Ok(_) => (std::fs::OpenOptions::new().write(true).open(path)?, false),
        Err(err) if err.kind() == ErrorKind::NotFound => {
            let made = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(path)
                .map_err(|err| match err.kind() {
                    ErrorKind::AlreadyExists => Error::other(
                        "the path is a dangling symbolic link, or appeared while the outputs \
                         were being checked; it was left untouched",
                    ),
                    _ => err,
                })?;
            (made, true)
        }
        Err(err) => return Err(err),
    };
    let identity = file_identity(&handle.metadata()?, path)?;
    Ok(OpenOutput {
        path,
        handle,
        identity,
        created,
    })
}

/// Whether the directory entry at `output.path` is still the empty regular file this call created.
/// The entry itself is inspected (no symlink following), so a symlink or other file that replaced
/// the placeholder is never treated as ours. Off Unix there is no handle-based file identity, so
/// placeholders are never removed there and are reported instead.
#[cfg(unix)]
fn placeholder_is_ours(output: &OpenOutput<'_>) -> std::io::Result<bool> {
    let entry = std::fs::symlink_metadata(output.path)?;
    Ok(entry.file_type().is_file()
        && file_identity(&entry, output.path)? == output.identity
        && output.handle.metadata()?.len() == 0)
}

#[cfg(not(unix))]
#[allow(clippy::unnecessary_wraps)]
fn placeholder_is_ours(_: &OpenOutput<'_>) -> std::io::Result<bool> {
    Ok(false)
}

/// Removes the placeholders among `outputs` that are provably this call's and still empty.
/// Returns a note for each one that had to stay.
fn remove_placeholders(outputs: &[OpenOutput<'_>]) -> Vec<String> {
    let mut notes = Vec::new();
    for output in outputs.iter().filter(|o| o.created) {
        let ours = placeholder_is_ours(output);
        let left = match ours {
            Ok(true) => std::fs::remove_file(output.path)
                .err()
                .map(|err| err.to_string()),
            Ok(false) => Some("it changed after it was created".to_owned()),
            Err(err) => Some(err.to_string()),
        };
        if let Some(why) = left {
            notes.push(format!(
                "note: the placeholder '{}' was left in place: {why}",
                output.path.display()
            ));
        }
    }
    notes
}

fn write_checked(files: &[GeneratedFile], ledger: &EmitLedger) -> Result<(), CompileError> {
    let refused = |error: CompileError, outputs: &[OpenOutput<'_>]| {
        let notes = remove_placeholders(outputs);
        if notes.is_empty() {
            error
        } else {
            CompileError::Leftovers {
                error: Box::new(error),
                notes,
            }
        }
    };
    let mut outputs: Vec<OpenOutput<'_>> = Vec::with_capacity(files.len());
    let mut collisions = Vec::new();
    for file in files {
        match open_output(&file.path) {
            Ok(output) => {
                if let Some(first) = outputs.iter().find(|o| o.identity == output.identity) {
                    collisions.push(ledger.same_file_collision(first.path, output.path));
                }
                outputs.push(output);
            }
            Err(source) => {
                let path = file.path.clone();
                return Err(refused(
                    CompileError::WriteOutput { path, source },
                    &outputs,
                ));
            }
        }
    }
    if !collisions.is_empty() {
        return Err(refused(
            CompileError::Collisions(CollisionReport(collisions)),
            &outputs,
        ));
    }
    for (idx, file) in files.iter().enumerate() {
        use std::io::Write;
        let mut handle = &outputs[idx].handle;
        let written = handle
            .set_len(0)
            .and_then(|()| handle.write_all(file.contents.as_bytes()));
        if let Err(source) = written {
            let path = file.path.clone();
            return Err(refused(
                CompileError::WriteOutput { path, source },
                &outputs[idx + 1..],
            ));
        }
    }
    Ok(())
}

/// Read-only companion of [`write_build`] for `build --check`: outputs that already exist
/// and are one file on disk are a collision. Nothing is created, so missing outputs are not
/// compared.
pub fn check_existing_outputs(build: &BuildOutput) -> Result<(), CompileError> {
    let mut seen: Vec<(FileIdentity, &Path)> = Vec::new();
    let mut collisions = Vec::new();
    for file in &build.files {
        let path = file.path.as_path();
        let Ok(identity) = std::fs::metadata(path).and_then(|meta| file_identity(&meta, path))
        else {
            continue;
        };
        if let Some((_, first)) = seen.iter().find(|(known, _)| *known == identity) {
            collisions.push(build.ledger.same_file_collision(first, path));
        }
        seen.push((identity, path));
    }
    if collisions.is_empty() {
        Ok(())
    } else {
        Err(CompileError::Collisions(CollisionReport(collisions)))
    }
}

#[cfg(unix)]
type FileIdentity = (u64, u64);

#[cfg(unix)]
#[allow(clippy::unnecessary_wraps)]
fn file_identity(meta: &std::fs::Metadata, _: &Path) -> std::io::Result<FileIdentity> {
    use std::os::unix::fs::MetadataExt;
    Ok((meta.dev(), meta.ino()))
}

#[cfg(not(unix))]
type FileIdentity = PathBuf;

#[cfg(not(unix))]
fn file_identity(_: &std::fs::Metadata, path: &Path) -> std::io::Result<FileIdentity> {
    std::fs::canonicalize(path)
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
    render_css_and_entries(ctx, base_selector).0
}

fn render_css_and_entries(
    ctx: &GenerateContext<'_>,
    base_selector: &str,
) -> (String, BTreeMap<String, String>) {
    let mut buf = String::from("/* Generated by Kento — do not edit manually */\n");

    if ctx.target.register_properties {
        write_css_property_registrations(&mut buf, ctx);
    }

    let _ = writeln!(buf, "{base_selector} {{");
    let entries = render_css_entries(ctx);
    for (var_name, css_val) in &entries {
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

    (buf, entries)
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

struct CompoundSelector {
    at_rules: Vec<String>,
    selector: String,
}

fn resolve_compound_mode_selector(
    target: &kento_core::TargetConfig,
    axes: &[(&str, &str)],
) -> CompoundSelector {
    let expected_pairs: BTreeMap<&str, &str> = axes.iter().copied().collect();
    for (raw_key, selector) in &target.mode_selectors {
        if !raw_key.contains(',') {
            continue;
        }
        let parsed: Option<BTreeMap<&str, &str>> = raw_key
            .split(',')
            .map(|part| {
                part.trim()
                    .split_once('=')
                    .map(|(k, v)| (k.trim(), v.trim()))
            })
            .collect();
        if parsed.as_ref() == Some(&expected_pairs) {
            let trimmed = selector.trim();
            if is_at_rule_selector(trimmed) {
                return CompoundSelector {
                    at_rules: vec![trimmed.to_owned()],
                    selector: ":root".to_owned(),
                };
            }
            return CompoundSelector {
                at_rules: Vec::new(),
                selector: trimmed.to_owned(),
            };
        }
    }

    let mut at_rules = Vec::new();
    let mut plain_selectors = Vec::new();
    for (axis_name, ctx_name) in axes {
        let sel = resolve_mode_selector(target, axis_name, ctx_name);
        let trimmed = sel.trim();
        if is_at_rule_selector(trimmed) {
            at_rules.push(trimmed.to_owned());
        } else {
            plain_selectors.push(trimmed.to_owned());
        }
    }

    let selector = if plain_selectors.is_empty() {
        ":root".to_owned()
    } else {
        combine_css_selectors(&plain_selectors)
    };
    CompoundSelector { at_rules, selector }
}

fn is_at_rule_selector(s: &str) -> bool {
    s.starts_with("@media")
        || s.starts_with("@container")
        || s.starts_with("@supports")
        || s.starts_with("@variant")
}

fn combine_css_selectors(selectors: &[String]) -> String {
    let mut acc = vec![String::new()];
    for group in selectors {
        let parts: Vec<&str> = group
            .split(',')
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .collect();
        if parts.is_empty() {
            continue;
        }
        let mut next = Vec::with_capacity(acc.len() * parts.len());
        for prefix in &acc {
            for part in &parts {
                next.push(format!("{prefix}{part}"));
            }
        }
        acc = next;
    }
    acc.join(", ")
}

fn write_compound_selector_block(
    buf: &mut String,
    compound: &CompoundSelector,
    entries: &[(&String, &String)],
) {
    if compound.at_rules.is_empty() {
        write_selector_block(buf, &compound.selector, entries);
        return;
    }
    buf.push('\n');
    for (depth, rule) in compound.at_rules.iter().enumerate() {
        let indent = "  ".repeat(depth);
        let _ = writeln!(buf, "{indent}{rule} {{");
    }
    let inner_indent = "  ".repeat(compound.at_rules.len());
    let _ = writeln!(buf, "{inner_indent}{} {{", compound.selector);
    for (var_name, css_val) in entries {
        let _ = writeln!(buf, "{inner_indent}  {var_name}: {css_val};");
    }
    let _ = writeln!(buf, "{inner_indent}}}");
    for depth in (0..compound.at_rules.len()).rev() {
        let indent = "  ".repeat(depth);
        let _ = writeln!(buf, "{indent}}}");
    }
}

fn write_compound_supports_wide_gamut_block(
    buf: &mut String,
    compound: &CompoundSelector,
    entries: &[(String, String)],
) {
    buf.push_str("\n@supports (color: oklch(0 0 0)) {\n");
    for (depth, rule) in compound.at_rules.iter().enumerate() {
        let indent = "  ".repeat(depth + 1);
        let _ = writeln!(buf, "{indent}{rule} {{");
    }
    let inner_indent = "  ".repeat(compound.at_rules.len() + 1);
    let _ = writeln!(buf, "{inner_indent}{} {{", compound.selector);
    for (var_name, css_val) in entries {
        let _ = writeln!(buf, "{inner_indent}  {var_name}: {css_val};");
    }
    let _ = writeln!(buf, "{inner_indent}}}");
    for depth in (0..compound.at_rules.len()).rev() {
        let indent = "  ".repeat(depth + 1);
        let _ = writeln!(buf, "{indent}}}");
    }
    buf.push_str("}\n");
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
                tailwind::tailwind_var(path, resolved, ctx.target)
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
        ledger::record(path, || {
            ledger::Emit::new(
                ledger::Scope::target(ledger::CSS_CUSTOM_PROPERTIES),
                &var_name,
            )
            .access(format!("var({var_name})"))
        });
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
        // One entry per token, keyed by the token's own path.
        for path in ctx.resolved.keys() {
            ledger::record(path, || {
                ledger::Emit::new(ledger::Scope::file("JSON token entries"), path.as_str())
            });
        }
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

#[cfg(all(test, unix))]
mod placeholder_cleanup_tests {
    use super::{file_identity, open_output, remove_placeholders};

    #[test]
    fn a_symlink_that_replaced_a_placeholder_is_never_removed() {
        let dir = std::env::temp_dir().join(format!(
            "kento-placeholder-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a");
        let output = open_output(&path).unwrap();
        assert!(output.created);
        // Another process moves the placeholder aside and leaves a symlink to it in its place.
        let moved = dir.join("moved");
        std::fs::rename(&path, &moved).unwrap();
        std::os::unix::fs::symlink("moved", &path).unwrap();
        // Following the link would still find our (empty) inode.
        assert_eq!(
            file_identity(&std::fs::metadata(&path).unwrap(), &path).unwrap(),
            output.identity
        );

        let notes = remove_placeholders(std::slice::from_ref(&output));

        assert_eq!(notes.len(), 1, "the kept entry must be reported: {notes:?}");
        assert!(
            std::fs::symlink_metadata(&path)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert!(moved.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
