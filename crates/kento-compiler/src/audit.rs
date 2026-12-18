//! Codebase-to-token enforcement engine (`kento audit`).
//!
//! Scans application source files (`.ts`, `.tsx`, `.js`, `.jsx`, `.css`, `.scss`) against a
//! project's resolved Kento token graph:
//! - Flags raw color literals (`#hex`, `rgb()`, `rgba()`, `hsl()`, `oklch()`, etc.) with
//!   perceptual `OKLab` (`ΔE_OK`) closest-token suggestions
//! - Flags raw / off-scale `fontSize` / `font-size` literals with closest font-size token
//! - Flags raw `zIndex` / `z-index` integer literals with closest z-index token
//! - Flags broken or deprecated `var(--<prefix>-...)` CSS custom property references
//! - Optionally reports unused tokens (`report_unused`) with alias-chain transitivity
//! - Supports deterministic baseline / ratchet mode for incremental adoption
//! - Renders human-readable text, JSON, SARIF 2.1.0, and GitHub-Flavored Markdown reports

use crate::context_ir::MultiAxisIR;
use crate::filter::{glob_match, transform_token_path_str};
use crate::ledger::EmitLedger;
use crate::react_native::to_style_key;
use crate::{format_css_value, stylesheet_config};
use kento_color::ColorValue;
use kento_core::{
    AuditConfig, Config, DimensionUnit, TokenDeprecation, TokenGraph, TokenPath, TokenRole,
    TypedValue,
};
use kento_resolver::ResolvedToken;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;
use std::path::Path;

/// Audit rule identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AuditRule {
    RawColor,
    RawFontSize,
    RawZIndex,
    BrokenCssVar,
    DeprecatedCssVar,
}

impl AuditRule {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::RawColor => "raw-color",
            Self::RawFontSize => "raw-font-size",
            Self::RawZIndex => "raw-z-index",
            Self::BrokenCssVar => "broken-css-var",
            Self::DeprecatedCssVar => "deprecated-css-var",
        }
    }

    #[must_use]
    pub const fn description(self) -> &'static str {
        match self {
            Self::RawColor => "Disallow raw color literals instead of design tokens",
            Self::RawFontSize => "Disallow raw or off-scale fontSize literals instead of tokens",
            Self::RawZIndex => "Disallow raw zIndex numbers instead of design tokens",
            Self::BrokenCssVar => "Disallow var(--...) references to non-existent design tokens",
            Self::DeprecatedCssVar => "Disallow var(--...) references to deprecated design tokens",
        }
    }
}

/// Severity of an audit finding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AuditSeverity {
    Error,
    Warning,
}

/// Closest matching Kento token suggested for a finding.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TokenSuggestion {
    pub token_path: String,
    pub css_var: String,
    pub token_value: String,
    /// Perceptual `OKLab` distance (colors), pixel difference (fontSize), numeric difference (zIndex),
    /// or edit distance (broken CSS var).
    pub distance: f64,
    pub exact: bool,
}

/// A single codebase-to-token violation found by `kento audit`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AuditFinding {
    pub rule: AuditRule,
    pub severity: AuditSeverity,
    pub file: String,
    pub line: usize,
    pub column: usize,
    pub raw_value: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub property: Option<String>,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suggestion: Option<TokenSuggestion>,
    /// Deterministic baseline fingerprint (`rule|file|raw_value|#occurrence`).
    pub fingerprint: String,
}

/// A token in the resolved graph that was not referenced by any scanned source file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnusedToken {
    pub path: String,
    pub css_var: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub token_type: Option<String>,
    pub deprecated: bool,
}

/// Serialized baseline file for incremental ratchet mode.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditBaseline {
    pub version: u32,
    pub entries: BTreeSet<String>,
}

impl AuditBaseline {
    #[must_use]
    pub fn from_findings(findings: &[AuditFinding]) -> Self {
        Self {
            version: 1,
            entries: findings.iter().map(|f| f.fingerprint.clone()).collect(),
        }
    }
}

/// Options controlling a single `audit_sources` invocation.
#[derive(Debug, Clone, Default)]
pub struct AuditOptions {
    pub report_unused: bool,
    pub baseline: Option<AuditBaseline>,
}

/// Aggregated report returned by `kento audit`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AuditReport {
    pub ok: bool,
    pub scanned_files: usize,
    pub findings_count: usize,
    pub suppressed_by_baseline: usize,
    pub stale_baseline_entries: usize,
    pub findings: Vec<AuditFinding>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unused_tokens: Vec<UnusedToken>,
}

/// Portable, resolved token manifest used by both `kento audit` (Rust/WASM) and
/// `@tamesystems/kento/lint` (Oxlint / `ESLint` JS plugin).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditManifest {
    pub version: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub css_var_prefix: Option<String>,
    pub css_var_namespaces: Vec<String>,
    pub rem_base: f64,
    pub colors: Vec<AuditColorEntry>,
    pub font_sizes: Vec<AuditFontSizeEntry>,
    pub z_indices: Vec<AuditZIndexEntry>,
    pub css_vars: BTreeMap<String, AuditCssVarEntry>,
    pub all_tokens: Vec<String>,
    pub alias_edges: BTreeMap<String, Vec<String>>,
    pub generated_outputs: Vec<String>,
    pub config: AuditConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditColorEntry {
    pub path: String,
    pub css_var: String,
    pub hex: String,
    pub css_value: String,
    pub oklab: [f64; 3],
    pub alpha: f64,
    pub deprecated: bool,
    pub is_semantic: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditFontSizeEntry {
    pub path: String,
    pub css_var: String,
    pub px: f64,
    pub css_value: String,
    pub deprecated: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditZIndexEntry {
    pub path: String,
    pub css_var: String,
    pub value: i64,
    pub deprecated: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditCssVarEntry {
    pub path: String,
    pub css_value: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deprecated: Option<String>,
}

impl AuditManifest {
    /// Builds an [`AuditManifest`] from a Kento project's configuration, baseline graph/tokens,
    /// and optional [`MultiAxisIR`] (so colors/sizes across all themes and densities are indexed).
    #[must_use]
    #[allow(clippy::too_many_lines)]
    pub fn from_project(
        config: &Config,
        graph: &TokenGraph,
        resolved: &BTreeMap<TokenPath, ResolvedToken>,
        multi_ir: Option<&MultiAxisIR>,
        stylesheets: &EmitLedger,
    ) -> Self {
        // Names come from `stylesheets`, the ledger of the project's own stylesheet targets
        // (see `stylesheet_ledger`), so the index only holds properties the build declares,
        // in the contexts and split files it declares them for.
        let css_names = stylesheets.css_names();
        let css_var_prefix = config.audit.css_var_prefix.clone();
        let effective_css_target = css_names
            .target()
            .and_then(|id| {
                stylesheet_config(config, css_var_prefix.as_deref())
                    .targets
                    .remove(id)
            })
            .unwrap_or_default();
        let rem_base = if config.audit.rem_base.is_finite() && config.audit.rem_base > 0.0 {
            config.audit.rem_base
        } else {
            16.0
        };

        let mut colors = Vec::new();
        let mut seen_color_keys = BTreeSet::new();
        let mut font_sizes = Vec::new();
        let mut seen_font_keys = BTreeSet::new();
        let mut z_indices = Vec::new();
        let mut seen_z_keys = BTreeSet::new();
        let mut css_vars = BTreeMap::new();
        let mut namespaces = BTreeSet::new();

        if let Some(prefix) = &css_var_prefix {
            let norm = prefix.trim_matches(['.', '-']);
            if !norm.is_empty() {
                namespaces.insert(format!("--{norm}-"));
            }
        }

        let mut index_snapshot =
            |ctx_label: Option<&str>,
             snap_graph: &TokenGraph,
             map: &BTreeMap<TokenPath, ResolvedToken>| {
                let _ = snap_graph;
                let wanted: Vec<&str> = ctx_label.map_or_else(Vec::new, |l| l.split(',').collect());
                for (path, tok) in map {
                    // A value is paired with a name only where the stylesheet declares the
                    // token for that context. Where it does not (contexts off, or the token
                    // is not written for this context), the property holds the base value,
                    // which the base pass has indexed; pairing the name with this context's
                    // value would suggest a variable that resolves to something else.
                    let declared = if ctx_label.is_some() {
                        css_names.get_for_context(path, &wanted)
                    } else {
                        css_names.get(path, &wanted, true)
                    };
                    let Some(var_name) = declared.map(str::to_owned) else {
                        continue;
                    };
                    let css_val = format_css_value(tok);
                    let dep_reason = deprecation_reason(tok.deprecated.as_ref());
                    let is_dep = dep_reason.is_some();

                    // Managed namespaces follow the emitted names, whatever produced them
                    // (target prefix, strip_prefix, Tailwind's own namespaces).
                    if let Some(first_seg) = transform_token_path_str(path, &effective_css_target)
                        .split('.')
                        .next()
                        && !first_seg.is_empty()
                    {
                        let from_path = format!("--{first_seg}-");
                        if var_name.starts_with(&from_path) {
                            namespaces.insert(from_path);
                        } else if let Some((head, _)) = var_name[2..].split_once('-') {
                            // The generator renamed the leading segment (e.g. Tailwind's
                            // `elevation.sm` -> `--shadow-sm`).
                            namespaces.insert(format!("--{head}-"));
                        }
                    }

                    css_vars
                        .entry(var_name.clone())
                        .or_insert_with(|| AuditCssVarEntry {
                            path: path.as_str().to_owned(),
                            css_value: css_val.clone(),
                            deprecated: dep_reason.clone(),
                        });

                    let is_semantic =
                        !tok.alias_chain.is_empty() || !is_primitive_path(path.as_str());

                    if let Some(typed) = &tok.typed {
                        match typed {
                            TypedValue::Color(c) => {
                                if let Ok(oklab) = c.to_oklab() {
                                    let hex = c.to_hex().unwrap_or_else(|_| c.to_css());
                                    let key = format!(
                                        "{}|{}|{:.4}|{:.4}|{:.4}|{:.3}",
                                        path.as_str(),
                                        hex,
                                        oklab[0],
                                        oklab[1],
                                        oklab[2],
                                        c.alpha
                                    );
                                    if seen_color_keys.insert(key) {
                                        colors.push(AuditColorEntry {
                                            path: path.as_str().to_owned(),
                                            css_var: var_name.clone(),
                                            hex,
                                            css_value: css_val.clone(),
                                            oklab,
                                            alpha: c.alpha,
                                            deprecated: is_dep,
                                            is_semantic,
                                            context: ctx_label.map(ToOwned::to_owned),
                                        });
                                    }
                                }
                            }
                            TypedValue::Dimension(d) => {
                                if tok.role == TokenRole::FontSize {
                                    let px = match d.unit {
                                        DimensionUnit::Px => d.value,
                                        DimensionUnit::Rem => d.value * rem_base,
                                    };
                                    let key = format!("{}|{px:.3}", path.as_str());
                                    if seen_font_keys.insert(key) {
                                        font_sizes.push(AuditFontSizeEntry {
                                            path: path.as_str().to_owned(),
                                            css_var: var_name.clone(),
                                            px,
                                            css_value: css_val.clone(),
                                            deprecated: is_dep,
                                        });
                                    }
                                }
                            }
                            TypedValue::Typography(t) => {
                                let px = match t.font_size.unit {
                                    DimensionUnit::Px => t.font_size.value,
                                    DimensionUnit::Rem => t.font_size.value * rem_base,
                                };
                                let key = format!("{}|{px:.3}", path.as_str());
                                if seen_font_keys.insert(key) {
                                    font_sizes.push(AuditFontSizeEntry {
                                        path: path.as_str().to_owned(),
                                        css_var: var_name.clone(),
                                        px,
                                        css_value: t.font_size.to_string(),
                                        deprecated: is_dep,
                                    });
                                }
                            }
                            TypedValue::Number(n)
                                if tok.role == TokenRole::ZIndex
                                    && n.is_finite()
                                    && (n.fract().abs() < 1e-9) =>
                            {
                                #[allow(clippy::cast_possible_truncation)]
                                let zi = n.round() as i64;
                                let key = format!("{}|{zi}", path.as_str());
                                if seen_z_keys.insert(key) {
                                    z_indices.push(AuditZIndexEntry {
                                        path: path.as_str().to_owned(),
                                        css_var: var_name.clone(),
                                        value: zi,
                                        deprecated: is_dep,
                                    });
                                }
                            }
                            _ => {}
                        }
                    } else if tok.role == TokenRole::ZIndex
                        && let Some(zi) = tok.value.as_i64()
                    {
                        let key = format!("{}|{zi}", path.as_str());
                        if seen_z_keys.insert(key) {
                            z_indices.push(AuditZIndexEntry {
                                path: path.as_str().to_owned(),
                                css_var: var_name.clone(),
                                value: zi,
                                deprecated: is_dep,
                            });
                        }
                    }
                }
            };

        index_snapshot(None, graph, resolved);
        if let Some(ir) = multi_ir {
            for (axis_name, slices) in &ir.axis_slices {
                for (val, snap) in slices {
                    let label = format!("{axis_name}={val}");
                    index_snapshot(Some(&label), &snap.graph, &snap.resolved);
                }
            }
            for combo in &ir.combinations {
                let label = crate::context_ir::format_context_key(&combo.inputs);
                index_snapshot(Some(&label), &combo.graph, &combo.resolved);
            }
        }

        let all_tokens: Vec<String> = resolved.keys().map(|p| p.as_str().to_owned()).collect();
        let mut alias_edges = BTreeMap::new();
        for path in resolved.keys() {
            if let Some(deps) = graph.dependencies_of(path)
                && !deps.is_empty()
            {
                alias_edges.insert(
                    path.as_str().to_owned(),
                    deps.iter().map(|d| d.as_str().to_owned()).collect(),
                );
            }
        }

        let generated_outputs: Vec<String> = config
            .targets
            .values()
            .map(|t| normalize_rel_path(&t.output.to_string_lossy()))
            .collect();

        Self {
            version: 1,
            css_var_prefix,
            css_var_namespaces: namespaces.into_iter().collect(),
            rem_base,
            colors,
            font_sizes,
            z_indices,
            css_vars,
            all_tokens,
            alias_edges,
            generated_outputs,
            config: config.audit.clone(),
        }
    }

    /// Finds the closest color token by perceptual `OKLab` distance (`ΔE_OK` + alpha penalty).
    #[must_use]
    pub fn suggest_color(&self, color: &ColorValue) -> Option<TokenSuggestion> {
        let target_oklab = color.to_oklab().ok()?;
        let mut best: Option<(&AuditColorEntry, f64)> = None;

        for entry in &self.colors {
            let de = ((target_oklab[0] - entry.oklab[0]).powi(2)
                + (target_oklab[1] - entry.oklab[1]).powi(2)
                + (target_oklab[2] - entry.oklab[2]).powi(2))
            .sqrt();
            let dist = de + (color.alpha - entry.alpha).abs() * 0.5;
            // Small tie-breaker preference for non-deprecated semantic tokens.
            let score = dist
                + if entry.deprecated { 0.05 } else { 0.0 }
                + if entry.is_semantic { 0.0 } else { 0.001 };

            let better = match best {
                None => true,
                Some((prev, prev_dist)) => {
                    let prev_score = prev_dist
                        + if prev.deprecated { 0.05 } else { 0.0 }
                        + if prev.is_semantic { 0.0 } else { 0.001 };
                    score < prev_score
                }
            };
            if better {
                best = Some((entry, dist));
            }
        }

        let (entry, dist) = best?;
        if dist <= self.config.max_color_distance || dist < 0.002 {
            Some(TokenSuggestion {
                token_path: entry.path.clone(),
                css_var: entry.css_var.clone(),
                token_value: entry.hex.clone(),
                distance: round4(dist),
                exact: dist < 0.002,
            })
        } else {
            None
        }
    }

    /// Finds the closest font-size token in pixels.
    #[must_use]
    pub fn suggest_font_size(&self, px: f64) -> Option<TokenSuggestion> {
        let mut best: Option<(&AuditFontSizeEntry, f64)> = None;
        for entry in &self.font_sizes {
            let diff = (px - entry.px).abs();
            let better = match best {
                None => true,
                Some((prev, prev_diff)) => {
                    let score = diff + if entry.deprecated { 1.0 } else { 0.0 };
                    let prev_score = prev_diff + if prev.deprecated { 1.0 } else { 0.0 };
                    score < prev_score
                }
            };
            if better {
                best = Some((entry, diff));
            }
        }
        let (entry, diff) = best?;
        Some(TokenSuggestion {
            token_path: entry.path.clone(),
            css_var: entry.css_var.clone(),
            token_value: entry.css_value.clone(),
            distance: round4(diff),
            exact: diff < 0.01,
        })
    }

    /// Finds the closest z-index token.
    #[must_use]
    pub fn suggest_z_index(&self, z: i64) -> Option<TokenSuggestion> {
        let mut best: Option<(&AuditZIndexEntry, i64)> = None;
        for entry in &self.z_indices {
            let diff = (z - entry.value).abs();
            let better = match best {
                None => true,
                Some((prev, prev_diff)) => (diff, entry.deprecated) < (prev_diff, prev.deprecated),
            };
            if better {
                best = Some((entry, diff));
            }
        }
        let (entry, diff) = best?;
        #[allow(clippy::cast_precision_loss)]
        Some(TokenSuggestion {
            token_path: entry.path.clone(),
            css_var: entry.css_var.clone(),
            token_value: entry.value.to_string(),
            distance: diff as f64,
            exact: diff == 0,
        })
    }

    /// Finds the closest known CSS custom property name by Levenshtein edit distance.
    #[must_use]
    pub fn suggest_css_var(&self, var_name: &str) -> Option<TokenSuggestion> {
        let mut best: Option<(&str, &AuditCssVarEntry, usize)> = None;
        for (known, entry) in &self.css_vars {
            let d = levenshtein(var_name, known);
            let better = match best {
                None => true,
                Some((_, prev_entry, prev_d)) => {
                    (d, entry.deprecated.is_some()) < (prev_d, prev_entry.deprecated.is_some())
                }
            };
            if better {
                best = Some((known.as_str(), entry, d));
            }
        }
        let (known, entry, d) = best?;
        let max_len = var_name.len().max(known.len()).max(1);
        #[allow(clippy::cast_precision_loss)]
        if d <= (max_len / 2).max(4) {
            Some(TokenSuggestion {
                token_path: entry.path.clone(),
                css_var: known.to_owned(),
                token_value: entry.css_value.clone(),
                distance: d as f64,
                exact: d == 0,
            })
        } else {
            None
        }
    }

    fn owns_css_var(&self, var_name: &str) -> bool {
        if let Some(prefix) = &self.css_var_prefix {
            let norm = prefix.trim_matches(['.', '-']);
            if !norm.is_empty() {
                return var_name.starts_with(&format!("--{norm}-"));
            }
        }
        self.css_var_namespaces
            .iter()
            .any(|ns| var_name.starts_with(ns.as_str()))
    }
}

/// Scans an in-memory map of source files (`relative_path -> contents`) against `manifest`.
///
/// Works identically in native CLI and WebAssembly builds.
#[must_use]
pub fn audit_sources(
    manifest: &AuditManifest,
    sources: &BTreeMap<String, String>,
    options: &AuditOptions,
) -> AuditReport {
    let mut raw_findings = Vec::new();
    let mut used_tokens = BTreeSet::new();
    let mut scanned_files = 0usize;

    let style_key_to_token: HashMap<String, String> = manifest
        .all_tokens
        .iter()
        .filter_map(|p| {
            TokenPath::parse(p)
                .ok()
                .map(|tp| (to_style_key(&tp), p.clone()))
        })
        .collect();

    for (raw_path, content) in sources {
        let rel = normalize_rel_path(raw_path);
        if should_ignore_source_file(&rel, content, manifest) {
            continue;
        }
        scanned_files += 1;

        let ext = Path::new(&rel)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();

        let mut file_findings = Vec::new();
        match ext.as_str() {
            "css" | "scss" | "sass" | "less" => {
                scan_css_file(
                    &rel,
                    content,
                    manifest,
                    &mut file_findings,
                    &mut used_tokens,
                );
            }
            "ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs" | "mts" | "cts" => {
                scan_js_ts_file(
                    &rel,
                    content,
                    manifest,
                    &mut file_findings,
                    &mut used_tokens,
                );
            }
            _ => {}
        }

        // Track direct token path & style-key references for `--unused`.
        if options.report_unused {
            collect_token_references(content, manifest, &style_key_to_token, &mut used_tokens);
        }

        // Assign deterministic occurrence-indexed fingerprints within each file.
        let mut occ_counts: HashMap<(AuditRule, String), usize> = HashMap::new();
        for finding in &mut file_findings {
            let count = occ_counts
                .entry((finding.rule, finding.raw_value.clone()))
                .or_insert(0);
            *count += 1;
            finding.fingerprint = format!(
                "{}|{}|{}|#{}",
                finding.rule.as_str(),
                finding.file,
                finding.raw_value,
                *count
            );
        }
        raw_findings.extend(file_findings);
    }

    // Apply baseline / ratchet suppression if provided.
    let (findings, suppressed_by_baseline, stale_baseline_entries) =
        if let Some(baseline) = &options.baseline {
            let mut matched = BTreeSet::new();
            let mut active = Vec::new();
            let mut suppressed = 0usize;
            for f in raw_findings {
                if baseline.entries.contains(&f.fingerprint) {
                    matched.insert(f.fingerprint.clone());
                    suppressed += 1;
                } else {
                    active.push(f);
                }
            }
            let stale = baseline.entries.len().saturating_sub(matched.len());
            (active, suppressed, stale)
        } else {
            (raw_findings, 0, 0)
        };

    // Compute unused tokens (with transitive alias closure so primitives referenced by used
    // semantic tokens are NOT falsely reported as unused).
    let unused_tokens = if options.report_unused {
        compute_unused_tokens(manifest, &used_tokens)
    } else {
        Vec::new()
    };

    let findings_count = findings.len();
    AuditReport {
        ok: findings_count == 0,
        scanned_files,
        findings_count,
        suppressed_by_baseline,
        stale_baseline_entries,
        findings,
        unused_tokens,
    }
}

/// Discovers application source files on disk matching `manifest.config.include` and
/// excluding generated outputs, tests, and `manifest.config.exclude`.
#[must_use]
pub fn discover_audit_sources(
    base_dir: &Path,
    manifest: &AuditManifest,
    override_globs: &[String],
) -> BTreeMap<String, String> {
    let patterns = if override_globs.is_empty() {
        &manifest.config.include
    } else {
        override_globs
    };
    let expanded_patterns: Vec<String> = patterns.iter().flat_map(|p| expand_braces(p)).collect();

    let mut files = BTreeMap::new();
    walk_audit_dir(
        base_dir,
        base_dir,
        &expanded_patterns,
        manifest,
        &mut files,
        0,
    );
    files
}

fn walk_audit_dir(
    root: &Path,
    dir: &Path,
    patterns: &[String],
    manifest: &AuditManifest,
    out: &mut BTreeMap<String, String>,
    depth: usize,
) {
    const SKIP_DIRS: &[&str] = &[
        "node_modules",
        "dist",
        "target",
        ".git",
        "build",
        ".next",
        ".turbo",
        "coverage",
    ];
    if depth > 24 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<_> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();

    for path in paths {
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if path.is_dir() {
            if !SKIP_DIRS.contains(&name) && !name.starts_with('.') {
                walk_audit_dir(root, &path, patterns, manifest, out, depth + 1);
            }
            continue;
        }
        let Ok(rel_path) = path.strip_prefix(root) else {
            continue;
        };
        let rel = normalize_rel_path(&rel_path.to_string_lossy());
        if !patterns.is_empty() && !patterns.iter().any(|p| path_glob_match(p, &rel)) {
            continue;
        }
        if is_excluded_path(&rel, manifest) {
            continue;
        }
        if let Ok(content) = std::fs::read_to_string(&path)
            && !is_generated_by_kento(&content)
        {
            out.insert(rel, content);
        }
    }
}

/// Checks whether a source file should be ignored by `kento audit`.
#[must_use]
pub fn should_ignore_source_file(rel: &str, content: &str, manifest: &AuditManifest) -> bool {
    is_excluded_path(rel, manifest) || is_generated_by_kento(content)
}

fn is_generated_by_kento(content: &str) -> bool {
    let head = content.chars().take(240).collect::<String>();
    head.contains("Generated by Kento")
}

fn is_excluded_path(rel: &str, manifest: &AuditManifest) -> bool {
    let norm = normalize_rel_path(rel);
    if manifest
        .generated_outputs
        .iter()
        .any(|g| g == &norm || norm.ends_with(&format!("/{g}")))
    {
        return true;
    }
    let lower = norm.to_ascii_lowercase();
    if lower.contains("/node_modules/")
        || lower.starts_with("node_modules/")
        || lower.contains("/__tests__/")
        || lower.starts_with("__tests__/")
        || lower.contains("/__mocks__/")
        || lower.starts_with("__mocks__/")
        || lower.contains(".test.")
        || lower.contains(".spec.")
        || lower.contains(".stories.")
    {
        return true;
    }
    manifest
        .config
        .exclude
        .iter()
        .flat_map(|p| expand_braces(p))
        .any(|pat| path_glob_match(&pat, &norm))
}

/// Matches a relative file path against a glob supporting `**`, `*`, `?`, and brace patterns.
#[must_use]
pub fn path_glob_match(pattern: &str, path: &str) -> bool {
    let pat = normalize_rel_path(pattern);
    let txt = normalize_rel_path(path);
    for expanded in expand_braces(&pat) {
        if glob_match_segments(&expanded, &txt) {
            return true;
        }
    }
    false
}

fn glob_match_segments(pattern: &str, path: &str) -> bool {
    // Handle `**/` matching zero or more directory levels.
    if let Some(idx) = pattern.find("**/") {
        let prefix = &pattern[..idx];
        let rest = &pattern[idx + 3..];
        if !prefix.is_empty() && !path.starts_with(prefix) {
            return false;
        }
        let tail = &path[prefix.len()..];
        if glob_match_segments(rest, tail) {
            return true;
        }
        for (slash_idx, ch) in tail.char_indices() {
            if ch == '/' && glob_match_segments(rest, &tail[slash_idx + 1..]) {
                return true;
            }
        }
        return false;
    }
    glob_match(pattern, path)
}

fn expand_braces(pattern: &str) -> Vec<String> {
    let Some(open) = pattern.find('{') else {
        return vec![pattern.to_owned()];
    };
    let Some(close_rel) = pattern[open + 1..].find('}') else {
        return vec![pattern.to_owned()];
    };
    let close = open + 1 + close_rel;
    let prefix = &pattern[..open];
    let suffix = &pattern[close + 1..];
    let mut out = Vec::new();
    for choice in pattern[open + 1..close].split(',') {
        let combined = format!("{prefix}{choice}{suffix}");
        out.extend(expand_braces(&combined));
    }
    out
}

// ---------------------------------------------------------------------------
// CSS / SCSS Scanner
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_lines)]
fn scan_css_file(
    file: &str,
    content: &str,
    manifest: &AuditManifest,
    findings: &mut Vec<AuditFinding>,
    used_tokens: &mut BTreeSet<String>,
) {
    let ignored_lines = collect_ignored_lines(content);
    let stripped = mask_comments_preserving_layout(content, true);
    let line_starts = compute_line_starts(&stripped);
    let bytes = stripped.as_bytes();
    let len = bytes.len();

    let mut brace_depth = 0usize;
    let mut i = 0usize;
    let mut stmt_start = 0usize;

    while i < len {
        match bytes[i] {
            b'{' => {
                brace_depth += 1;
                i += 1;
                stmt_start = i;
            }
            b'}' => {
                if brace_depth > 0 {
                    check_css_declaration(
                        file,
                        &stripped[stmt_start..i],
                        stmt_start,
                        &line_starts,
                        &ignored_lines,
                        manifest,
                        findings,
                        used_tokens,
                    );
                    brace_depth -= 1;
                }
                i += 1;
                stmt_start = i;
            }
            b';' => {
                let slice = &stripped[stmt_start..i];
                if brace_depth > 0 || slice.trim_start().starts_with('$') {
                    check_css_declaration(
                        file,
                        slice,
                        stmt_start,
                        &line_starts,
                        &ignored_lines,
                        manifest,
                        findings,
                        used_tokens,
                    );
                }
                i += 1;
                stmt_start = i;
            }
            b'"' | b'\'' => {
                let q = bytes[i];
                i += 1;
                while i < len && bytes[i] != q {
                    if bytes[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
                if i < len {
                    i += 1;
                }
            }
            _ => i += 1,
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn check_css_declaration(
    file: &str,
    decl: &str,
    decl_offset: usize,
    line_starts: &[usize],
    ignored_lines: &BTreeSet<usize>,
    manifest: &AuditManifest,
    findings: &mut Vec<AuditFinding>,
    used_tokens: &mut BTreeSet<String>,
) {
    let Some(colon_idx) = decl.find(':') else {
        return;
    };
    let prop_raw = decl[..colon_idx].trim();
    if prop_raw.is_empty() || prop_raw.starts_with('@') || prop_raw.contains('{') {
        return;
    }
    let prop_lower = prop_raw.to_ascii_lowercase();
    let val_start_rel = colon_idx + 1;
    let val_slice = &decl[val_start_rel..];
    let val_trimmed = val_slice.trim();
    if val_trimmed.is_empty() || contains_svg_or_data_uri(val_trimmed) {
        return;
    }
    let val_offset = decl_offset + val_start_rel;

    // 1. Check `var(--...)` references in declaration values.
    if manifest.config.check_css_vars {
        scan_css_var_refs(
            file,
            val_slice,
            val_offset,
            Some(&prop_lower),
            line_starts,
            ignored_lines,
            manifest,
            findings,
            used_tokens,
        );
    }

    // 2. Check raw color literals in declaration values.
    if manifest.config.check_colors {
        scan_colors_in_css_value(
            file,
            val_slice,
            val_offset,
            Some(&prop_lower),
            line_starts,
            ignored_lines,
            manifest,
            findings,
        );
    }

    // 3. Check `font-size` raw / off-scale literals.
    if manifest.config.check_font_sizes && prop_lower == "font-size" {
        let clean = val_trimmed.trim_end_matches("!important").trim();
        let leading_ws = val_slice.len() - val_slice.trim_start().len();
        let (line, col) = offset_to_line_col(line_starts, val_offset + leading_ws);
        if !ignored_lines.contains(&line) {
            check_font_size_literal(file, line, col, "font-size", clean, manifest, findings);
        }
    }

    // 4. Check `z-index` raw integer literals.
    if manifest.config.check_z_index && prop_lower == "z-index" {
        let clean = val_trimmed.trim_end_matches("!important").trim();
        if let Ok(z) = clean.parse::<i64>() {
            let leading_ws = val_slice.len() - val_slice.trim_start().len();
            let (line, col) = offset_to_line_col(line_starts, val_offset + leading_ws);
            if !ignored_lines.contains(&line) {
                check_z_index_literal(file, line, col, "z-index", z, manifest, findings);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// TS / TSX / JS / JSX Scanner
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_lines)]
fn scan_js_ts_file(
    file: &str,
    content: &str,
    manifest: &AuditManifest,
    findings: &mut Vec<AuditFinding>,
    used_tokens: &mut BTreeSet<String>,
) {
    let ignored_lines = collect_ignored_lines(content);
    let stripped = mask_comments_preserving_layout(content, true);
    let line_starts = compute_line_starts(&stripped);
    let bytes = stripped.as_bytes();
    let len = bytes.len();

    let mut i = 0usize;
    while i < len {
        // 1. String & template literals -> check raw colors, `var(--...)`, CSS-in-JS props.
        if bytes[i] == b'\'' || bytes[i] == b'"' || bytes[i] == b'`' {
            let quote = bytes[i];
            let lit_start = i + 1;
            i += 1;
            while i < len && bytes[i] != quote {
                if bytes[i] == b'\\' {
                    i += 2;
                    continue;
                }
                i += 1;
            }
            let lit_end = i.min(len);
            if i < len {
                i += 1;
            }
            let raw_str = &stripped[lit_start..lit_end];
            if !raw_str.is_empty() && !contains_svg_or_data_uri(raw_str) {
                if manifest.config.check_css_vars && raw_str.contains("var(--") {
                    scan_css_var_refs(
                        file,
                        raw_str,
                        lit_start,
                        None,
                        &line_starts,
                        &ignored_lines,
                        manifest,
                        findings,
                        used_tokens,
                    );
                }
                if manifest.config.check_colors {
                    scan_colors_in_js_string(
                        file,
                        raw_str,
                        lit_start,
                        &line_starts,
                        &ignored_lines,
                        manifest,
                        findings,
                    );
                }
                // Also inspect CSS-in-JS template literals for `font-size:` and `z-index:`.
                if quote == b'`' && (raw_str.contains("font-size") || raw_str.contains("z-index")) {
                    scan_css_in_js_props(
                        file,
                        raw_str,
                        lit_start,
                        &line_starts,
                        &ignored_lines,
                        manifest,
                        findings,
                    );
                }
            }
            continue;
        }

        // 2. Identifiers (`fontSize`, `zIndex`) followed by `:` (JS object) or `=` (JSX prop).
        if is_ident_start(bytes[i]) {
            let id_start = i;
            i += 1;
            while i < len && is_ident_continue(bytes[i]) {
                i += 1;
            }
            let ident = &stripped[id_start..i];
            if ident == "fontSize" && manifest.config.check_font_sizes {
                if let Some((val_text, val_offset, next_i)) =
                    parse_js_or_jsx_prop_value(bytes, &stripped, i)
                {
                    let (line, col) = offset_to_line_col(&line_starts, val_offset);
                    if !ignored_lines.contains(&line) {
                        check_font_size_literal(
                            file, line, col, "fontSize", &val_text, manifest, findings,
                        );
                    }
                    i = next_i;
                }
            } else if ident == "zIndex"
                && manifest.config.check_z_index
                && let Some((val_text, val_offset, next_i)) =
                    parse_js_or_jsx_prop_value(bytes, &stripped, i)
                && let Ok(z) = val_text.parse::<i64>()
            {
                let (line, col) = offset_to_line_col(&line_starts, val_offset);
                if !ignored_lines.contains(&line) {
                    check_z_index_literal(file, line, col, "zIndex", z, manifest, findings);
                }
                i = next_i;
            }
            continue;
        }

        i += 1;
    }
}

fn parse_js_or_jsx_prop_value(
    bytes: &[u8],
    src: &str,
    mut i: usize,
) -> Option<(String, usize, usize)> {
    let len = bytes.len();
    while i < len && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    if i >= len {
        return None;
    }
    let is_jsx = match bytes[i] {
        b':' => false,
        b'=' => true,
        _ => return None,
    };
    i += 1;
    while i < len && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    if i >= len {
        return None;
    }
    if is_jsx && bytes[i] == b'{' {
        i += 1;
        while i < len && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
    }
    if i >= len {
        return None;
    }
    // Quoted literal e.g. `fontSize: "15px"` or `fontSize="0.9rem"`.
    if bytes[i] == b'\'' || bytes[i] == b'"' {
        let q = bytes[i];
        let start = i + 1;
        i += 1;
        while i < len && bytes[i] != q {
            if bytes[i] == b'\\' {
                i += 2;
                continue;
            }
            i += 1;
        }
        let end = i.min(len);
        let next = (i + 1).min(len);
        return Some((src[start..end].trim().to_owned(), start, next));
    }
    // Numeric literal e.g. `fontSize: 15`, `zIndex: 999`, `zIndex={-1}`.
    let start = i;
    if bytes[i] == b'-' || bytes[i] == b'+' {
        i += 1;
    }
    let digits_start = i;
    let mut saw_dot = false;
    while i < len {
        if bytes[i].is_ascii_digit() {
            i += 1;
        } else if bytes[i] == b'.' && !saw_dot {
            saw_dot = true;
            i += 1;
        } else {
            break;
        }
    }
    if i == digits_start {
        return None;
    }
    // Reject if immediately followed by identifier chars (e.g. `12n` or expression part like `16 * scale`).
    if i < len && (is_ident_continue(bytes[i]) || bytes[i] == b'*' || bytes[i] == b'/') {
        return None;
    }
    Some((src[start..i].to_owned(), start, i))
}

fn scan_css_in_js_props(
    file: &str,
    raw: &str,
    base_offset: usize,
    line_starts: &[usize],
    ignored_lines: &BTreeSet<usize>,
    manifest: &AuditManifest,
    findings: &mut Vec<AuditFinding>,
) {
    for part in raw.split([';', '\n']) {
        let Some(colon) = part.find(':') else {
            continue;
        };
        let prop = part[..colon].trim().to_ascii_lowercase();
        let val = part[colon + 1..].trim();
        if val.is_empty() || val.contains("${") {
            continue;
        }
        let part_offset = part.as_ptr() as usize - raw.as_ptr() as usize;
        let val_offset = base_offset + part_offset + colon + 1;
        let (line, col) = offset_to_line_col(line_starts, val_offset);
        if ignored_lines.contains(&line) {
            continue;
        }
        if prop == "font-size" && manifest.config.check_font_sizes {
            check_font_size_literal(file, line, col, "font-size", val, manifest, findings);
        } else if prop == "z-index"
            && manifest.config.check_z_index
            && let Ok(z) = val.parse::<i64>()
        {
            check_z_index_literal(file, line, col, "z-index", z, manifest, findings);
        }
    }
}

// ---------------------------------------------------------------------------
// Shared Value Checkers
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn scan_css_var_refs(
    file: &str,
    text: &str,
    base_offset: usize,
    property: Option<&str>,
    line_starts: &[usize],
    ignored_lines: &BTreeSet<usize>,
    manifest: &AuditManifest,
    findings: &mut Vec<AuditFinding>,
    used_tokens: &mut BTreeSet<String>,
) {
    let mut search_from = 0usize;
    while let Some(rel_idx) = text[search_from..].find("var(") {
        let start = search_from + rel_idx;
        let after_open = start + 4;
        let trimmed_start = after_open
            + text[after_open..]
                .bytes()
                .take_while(u8::is_ascii_whitespace)
                .count();
        search_from = after_open;
        if !text[trimmed_start..].starts_with("--") {
            continue;
        }
        let var_len = text[trimmed_start..]
            .bytes()
            .take_while(|b| b.is_ascii_alphanumeric() || *b == b'-' || *b == b'_')
            .count();
        if var_len <= 2 {
            continue;
        }
        let var_name = &text[trimmed_start..trimmed_start + var_len];
        let (line, col) = offset_to_line_col(line_starts, base_offset + trimmed_start);

        if let Some(entry) = manifest.css_vars.get(var_name) {
            used_tokens.insert(entry.path.clone());
            if let Some(reason) = &entry.deprecated
                && !ignored_lines.contains(&line)
            {
                let msg = if reason.is_empty() {
                    format!(
                        "CSS variable '{var_name}' references deprecated token '{}'",
                        entry.path
                    )
                } else {
                    format!(
                        "CSS variable '{var_name}' references deprecated token '{}' ({reason})",
                        entry.path
                    )
                };
                findings.push(AuditFinding {
                    rule: AuditRule::DeprecatedCssVar,
                    severity: AuditSeverity::Warning,
                    file: file.to_owned(),
                    line,
                    column: col,
                    raw_value: var_name.to_owned(),
                    property: property.map(ToOwned::to_owned),
                    message: msg,
                    suggestion: None,
                    fingerprint: String::new(),
                });
            }
        } else if manifest.owns_css_var(var_name) && !ignored_lines.contains(&line) {
            let suggestion = manifest.suggest_css_var(var_name);
            let msg = if let Some(s) = &suggestion {
                format!(
                    "Unknown CSS variable '{var_name}' does not match any Kento token; did you mean '{}' ({})?",
                    s.css_var, s.token_path
                )
            } else {
                format!("Unknown CSS variable '{var_name}' does not match any Kento token")
            };
            findings.push(AuditFinding {
                rule: AuditRule::BrokenCssVar,
                severity: AuditSeverity::Error,
                file: file.to_owned(),
                line,
                column: col,
                raw_value: var_name.to_owned(),
                property: property.map(ToOwned::to_owned),
                message: msg,
                suggestion,
                fingerprint: String::new(),
            });
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn scan_colors_in_css_value(
    file: &str,
    val: &str,
    base_offset: usize,
    property: Option<&str>,
    line_starts: &[usize],
    ignored_lines: &BTreeSet<usize>,
    manifest: &AuditManifest,
    findings: &mut Vec<AuditFinding>,
) {
    for (raw_color, rel_off) in extract_color_literals(val, false) {
        let (line, col) = offset_to_line_col(line_starts, base_offset + rel_off);
        if ignored_lines.contains(&line) {
            continue;
        }
        emit_color_finding(file, line, col, property, &raw_color, manifest, findings);
    }
}

fn scan_colors_in_js_string(
    file: &str,
    raw: &str,
    base_offset: usize,
    line_starts: &[usize],
    ignored_lines: &BTreeSet<usize>,
    manifest: &AuditManifest,
    findings: &mut Vec<AuditFinding>,
) {
    let trimmed = raw.trim();
    // Skip URLs with hash anchors (`https://...#anchor`), CSS selectors (`#app`), SVG paths.
    if trimmed.starts_with("http://")
        || trimmed.starts_with("https://")
        || trimmed.starts_with("mailto:")
        || trimmed.starts_with("data:")
    {
        return;
    }

    for (raw_color, rel_off) in extract_color_literals(raw, true) {
        let (line, col) = offset_to_line_col(line_starts, base_offset + rel_off);
        if ignored_lines.contains(&line) {
            continue;
        }
        emit_color_finding(file, line, col, None, &raw_color, manifest, findings);
    }
}

fn emit_color_finding(
    file: &str,
    line: usize,
    col: usize,
    property: Option<&str>,
    raw_color: &str,
    manifest: &AuditManifest,
    findings: &mut Vec<AuditFinding>,
) {
    let lower = raw_color.trim().to_ascii_lowercase();
    if manifest
        .config
        .allow_colors
        .iter()
        .any(|a| a.trim().to_ascii_lowercase() == lower)
    {
        return;
    }
    let Some(parsed) = ColorValue::parse_css(raw_color) else {
        return;
    };
    if let Ok(hex) = parsed.to_hex()
        && manifest
            .config
            .allow_colors
            .iter()
            .any(|a| a.trim().eq_ignore_ascii_case(&hex))
    {
        return;
    }

    let suggestion = manifest.suggest_color(&parsed);
    let message = if let Some(s) = &suggestion {
        if s.exact {
            format!(
                "Raw color literal '{raw_color}'; exact match: token '{}' ({})",
                s.token_path, s.css_var
            )
        } else {
            format!(
                "Raw color literal '{raw_color}'; closest token: '{}' ({}, {}, ΔE={:.3})",
                s.token_path, s.css_var, s.token_value, s.distance
            )
        }
    } else {
        format!("Raw color literal '{raw_color}'; use a Kento color token instead")
    };

    findings.push(AuditFinding {
        rule: AuditRule::RawColor,
        severity: AuditSeverity::Error,
        file: file.to_owned(),
        line,
        column: col,
        raw_value: raw_color.to_owned(),
        property: property.map(ToOwned::to_owned),
        message,
        suggestion,
        fingerprint: String::new(),
    });
}

fn extract_color_literals(text: &str, js_string: bool) -> Vec<(String, usize)> {
    let mut out = Vec::new();
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;

    while i < len {
        // 1. Hex colors (`#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`).
        if bytes[i] == b'#' {
            let prev_ok = i == 0
                || matches!(
                    bytes[i - 1],
                    b' ' | b'\t' | b'\n' | b'\r' | b':' | b',' | b'(' | b';'
                );
            let mut j = i + 1;
            while j < len && bytes[j].is_ascii_hexdigit() {
                j += 1;
            }
            let hex_len = j - (i + 1);
            let next_ok = j == len
                || !bytes[j].is_ascii_alphanumeric() && bytes[j] != b'_' && bytes[j] != b'-';
            let valid_len = matches!(hex_len, 3 | 4 | 6 | 8);
            // In JS strings, avoid flagging short 3-char strings like "#abc" unless standalone or preceded by CSS delimiters.
            let js_ok = !js_string || (i == 0 && j == len) || hex_len >= 6 || prev_ok;
            if prev_ok && next_ok && valid_len && js_ok {
                out.push((text[i..j].to_owned(), i));
                i = j;
                continue;
            }
            i += 1;
            continue;
        }

        // 2. Functional CSS colors (`rgb(`, `rgba(`, `hsl(`, `hsla(`, `oklch(`, `oklab(`, `hwb(`, `lab(`, `lch(`).
        if bytes[i].is_ascii_alphabetic() {
            let prev_ok = i == 0
                || (!bytes[i - 1].is_ascii_alphanumeric()
                    && bytes[i - 1] != b'-'
                    && bytes[i - 1] != b'_');
            let start = i;
            while i < len && bytes[i].is_ascii_alphabetic() {
                i += 1;
            }
            if prev_ok && i < len && bytes[i] == b'(' {
                let fn_name = text[start..i].to_ascii_lowercase();
                if matches!(
                    fn_name.as_str(),
                    "rgb"
                        | "rgba"
                        | "hsl"
                        | "hsla"
                        | "oklch"
                        | "oklab"
                        | "hwb"
                        | "lab"
                        | "lch"
                        | "color"
                ) && let Some(close_idx) = find_matching_paren(bytes, i)
                {
                    let candidate = &text[start..=close_idx];
                    // Skip dynamic CSS expressions like `rgb(var(--...) / 50%)` or `${...}`.
                    if !candidate.contains("var(")
                        && !candidate.contains("${")
                        && ColorValue::parse_css(candidate).is_some()
                    {
                        out.push((candidate.to_owned(), start));
                    }
                    i = close_idx + 1;
                    continue;
                }
            }
            continue;
        }

        i += 1;
    }

    out
}

fn find_matching_paren(bytes: &[u8], open_idx: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (idx, &b) in bytes.iter().enumerate().skip(open_idx) {
        match b {
            b'(' => depth += 1,
            b')' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(idx);
                }
            }
            _ => {}
        }
    }
    None
}

fn check_font_size_literal(
    file: &str,
    line: usize,
    col: usize,
    property: &str,
    raw: &str,
    manifest: &AuditManifest,
    findings: &mut Vec<AuditFinding>,
) {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.contains("var(")
        || trimmed.contains("${")
        || matches!(
            trimmed.to_ascii_lowercase().as_str(),
            "0" | "0px" | "0rem" | "inherit" | "initial" | "unset" | "revert" | "auto"
        )
    {
        return;
    }
    if manifest
        .config
        .allow_font_sizes
        .iter()
        .any(|a| a.trim().eq_ignore_ascii_case(trimmed))
    {
        return;
    }

    let Some(px) = parse_font_size_px(trimmed, manifest.rem_base) else {
        return;
    };
    if px <= 0.0 {
        return;
    }

    let suggestion = manifest.suggest_font_size(px);
    let message = if let Some(s) = &suggestion {
        if s.exact {
            format!(
                "Raw {property} literal '{trimmed}'; use token '{}' ({} = {})",
                s.token_path, s.css_var, s.token_value
            )
        } else {
            format!(
                "Off-scale {property} literal '{trimmed}' ({px}px); closest token: '{}' ({} = {})",
                s.token_path, s.css_var, s.token_value
            )
        }
    } else {
        format!("Raw {property} literal '{trimmed}'; use a Kento typography/fontSize token instead")
    };

    findings.push(AuditFinding {
        rule: AuditRule::RawFontSize,
        severity: AuditSeverity::Error,
        file: file.to_owned(),
        line,
        column: col,
        raw_value: trimmed.to_owned(),
        property: Some(property.to_owned()),
        message,
        suggestion,
        fingerprint: String::new(),
    });
}

fn parse_font_size_px(raw: &str, rem_base: f64) -> Option<f64> {
    let lower = raw.trim().to_ascii_lowercase();
    if let Some(v) = lower.strip_suffix("px") {
        v.trim().parse::<f64>().ok().filter(|n| n.is_finite())
    } else if let Some(v) = lower.strip_suffix("rem") {
        v.trim()
            .parse::<f64>()
            .ok()
            .filter(|n| n.is_finite())
            .map(|n| n * rem_base)
    } else if let Some(v) = lower.strip_suffix("pt") {
        v.trim()
            .parse::<f64>()
            .ok()
            .filter(|n| n.is_finite())
            .map(|n| n * (96.0 / 72.0))
    } else {
        // Bare numeric literal (React Native `fontSize: 15`) -> dp/px.
        lower.parse::<f64>().ok().filter(|n| n.is_finite())
    }
}

fn check_z_index_literal(
    file: &str,
    line: usize,
    col: usize,
    property: &str,
    z: i64,
    manifest: &AuditManifest,
    findings: &mut Vec<AuditFinding>,
) {
    if manifest.config.allow_z_index.contains(&z) {
        return;
    }

    let suggestion = manifest.suggest_z_index(z);
    let message = if let Some(s) = &suggestion {
        if s.exact {
            format!(
                "Raw {property} literal '{z}'; use token '{}' ({} = {})",
                s.token_path, s.css_var, s.token_value
            )
        } else {
            format!(
                "Raw {property} literal '{z}'; closest token: '{}' ({} = {})",
                s.token_path, s.css_var, s.token_value
            )
        }
    } else {
        format!("Raw {property} literal '{z}'; use a Kento zIndex token instead")
    };

    findings.push(AuditFinding {
        rule: AuditRule::RawZIndex,
        severity: AuditSeverity::Error,
        file: file.to_owned(),
        line,
        column: col,
        raw_value: z.to_string(),
        property: Some(property.to_owned()),
        message,
        suggestion,
        fingerprint: String::new(),
    });
}

// ---------------------------------------------------------------------------
// Unused Token Computation
// ---------------------------------------------------------------------------

fn collect_token_references(
    content: &str,
    manifest: &AuditManifest,
    style_key_to_token: &HashMap<String, String>,
    used_tokens: &mut BTreeSet<String>,
) {
    for tok_path in &manifest.all_tokens {
        if content.contains(tok_path.as_str()) {
            used_tokens.insert(tok_path.clone());
        }
    }
    for (css_var, entry) in &manifest.css_vars {
        if content.contains(css_var.as_str()) {
            used_tokens.insert(entry.path.clone());
        }
    }
    for (style_key, tok_path) in style_key_to_token {
        if style_key.len() >= 4 && content.contains(style_key.as_str()) {
            used_tokens.insert(tok_path.clone());
        }
    }
}

fn compute_unused_tokens(
    manifest: &AuditManifest,
    directly_used: &BTreeSet<String>,
) -> Vec<UnusedToken> {
    // Propagate usage transitively along alias dependencies.
    let mut used = directly_used.clone();
    let mut stack: Vec<String> = directly_used.iter().cloned().collect();
    while let Some(tok) = stack.pop() {
        if let Some(deps) = manifest.alias_edges.get(&tok) {
            for dep in deps {
                if used.insert(dep.clone()) {
                    stack.push(dep.clone());
                }
            }
        }
    }

    // Build reverse lookup for CSS var and deprecation info.
    let mut by_path: HashMap<&str, (&str, bool)> = HashMap::new();
    for (var, entry) in &manifest.css_vars {
        by_path.insert(
            entry.path.as_str(),
            (var.as_str(), entry.deprecated.is_some()),
        );
    }

    manifest
        .all_tokens
        .iter()
        .filter(|path| !used.contains(path.as_str()))
        .map(|path| {
            let (css_var, deprecated) = by_path.get(path.as_str()).copied().unwrap_or(("", false));
            UnusedToken {
                path: path.clone(),
                css_var: css_var.to_owned(),
                token_type: None,
                deprecated,
            }
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Reporters: Text, Markdown, SARIF 2.1.0
// ---------------------------------------------------------------------------

/// Renders an [`AuditReport`] in human-readable terminal text format.
#[must_use]
pub fn render_audit_text(report: &AuditReport) -> String {
    let mut out = String::new();
    let mut by_file: BTreeMap<&str, Vec<&AuditFinding>> = BTreeMap::new();
    for f in &report.findings {
        by_file.entry(f.file.as_str()).or_default().push(f);
    }

    for (file, list) in by_file {
        let _ = writeln!(out, "{file}");
        for f in list {
            let sev = match f.severity {
                AuditSeverity::Error => "error",
                AuditSeverity::Warning => "warning",
            };
            let _ = writeln!(
                out,
                "  {}:{}  {sev}[{}]  {}",
                f.line,
                f.column,
                f.rule.as_str(),
                f.message
            );
        }
        out.push('\n');
    }

    if !report.unused_tokens.is_empty() {
        let _ = writeln!(out, "Unused tokens ({}):", report.unused_tokens.len());
        for tok in &report.unused_tokens {
            let _ = writeln!(out, "  - {} ({})", tok.path, tok.css_var);
        }
        out.push('\n');
    }

    let baseline_note = if report.suppressed_by_baseline > 0 || report.stale_baseline_entries > 0 {
        format!(
            " · {} baselined · {} resolved from baseline",
            report.suppressed_by_baseline, report.stale_baseline_entries
        )
    } else {
        String::new()
    };

    if report.ok {
        let _ = writeln!(
            out,
            "Audit passed · scanned {} file(s) · 0 findings{baseline_note}",
            report.scanned_files
        );
    } else {
        let _ = writeln!(
            out,
            "Audit failed · scanned {} file(s) · {} finding(s){baseline_note}",
            report.scanned_files, report.findings_count
        );
    }

    out
}

/// Renders an [`AuditReport`] as a GitHub-Flavored Markdown PR summary.
#[must_use]
pub fn render_audit_markdown(report: &AuditReport) -> String {
    let mut out = String::new();
    let status = if report.ok {
        "✅ **PASSED**"
    } else {
        "❌ **FAILED**"
    };
    let _ = writeln!(out, "### Kento Codebase Token Audit — {status}\n");
    let _ = writeln!(
        out,
        "Scanned **{}** file(s) · **{}** finding(s) · **{}** baselined",
        report.scanned_files, report.findings_count, report.suppressed_by_baseline
    );

    if !report.findings.is_empty() {
        out.push_str("\n| Location | Rule | Value | Suggestion |\n");
        out.push_str("| :--- | :--- | :--- | :--- |\n");
        for f in &report.findings {
            let sug = f.suggestion.as_ref().map_or_else(
                || "—".to_owned(),
                |s| format!("`{}` (`{}`)", s.token_path, s.css_var),
            );
            let _ = writeln!(
                out,
                "| `{}:{}:{}` | `{}` | `{}` | {} |",
                f.file,
                f.line,
                f.column,
                f.rule.as_str(),
                f.raw_value.replace('|', "\\|"),
                sug
            );
        }
    }

    if !report.unused_tokens.is_empty() {
        let _ = writeln!(
            out,
            "\n#### Unused Tokens ({})\n",
            report.unused_tokens.len()
        );
        for tok in &report.unused_tokens {
            let _ = writeln!(out, "- `{}` (`{}`)", tok.path, tok.css_var);
        }
    }

    out
}

/// Renders an [`AuditReport`] as a SARIF 2.1.0 JSON document (GitHub Code Scanning / IDE compatible).
#[must_use]
pub fn render_audit_sarif(report: &AuditReport) -> Value {
    let rules: Vec<Value> = [
        AuditRule::RawColor,
        AuditRule::RawFontSize,
        AuditRule::RawZIndex,
        AuditRule::BrokenCssVar,
        AuditRule::DeprecatedCssVar,
    ]
    .iter()
    .map(|r| {
        json!({
            "id": format!("kento/{}", r.as_str()),
            "name": r.as_str(),
            "shortDescription": { "text": r.description() },
            "defaultConfiguration": {
                "level": if *r == AuditRule::DeprecatedCssVar { "warning" } else { "error" }
            }
        })
    })
    .collect();

    let results: Vec<Value> = report
        .findings
        .iter()
        .map(|f| {
            let level = match f.severity {
                AuditSeverity::Error => "error",
                AuditSeverity::Warning => "warning",
            };
            json!({
                "ruleId": format!("kento/{}", f.rule.as_str()),
                "level": level,
                "message": { "text": f.message },
                "locations": [{
                    "physicalLocation": {
                        "artifactLocation": { "uri": f.file },
                        "region": {
                            "startLine": f.line,
                            "startColumn": f.column
                        }
                    }
                }],
                "partialFingerprints": {
                    "kentoAuditFingerprint/v1": f.fingerprint
                }
            })
        })
        .collect();

    json!({
        "$schema": "https://json.schemastore.org/sarif-2.1.0.json",
        "version": "2.1.0",
        "runs": [{
            "tool": {
                "driver": {
                    "name": "kento",
                    "informationUri": "https://github.com/tamesystems/kento",
                    "rules": rules
                }
            },
            "results": results
        }]
    })
}

// ---------------------------------------------------------------------------
// Low-level Helpers
// ---------------------------------------------------------------------------

fn deprecation_reason(dep: Option<&TokenDeprecation>) -> Option<String> {
    match dep {
        Some(TokenDeprecation::Flag(true)) => Some(String::new()),
        Some(TokenDeprecation::Reason(r)) => Some(r.clone()),
        _ => None,
    }
}

fn is_primitive_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.starts_with("primitive.")
        || lower.starts_with("primitives.")
        || lower.starts_with("palette.")
        || lower.starts_with("core.")
        || lower.starts_with("ref.")
}

fn contains_svg_or_data_uri(s: &str) -> bool {
    let lower = s.to_ascii_lowercase();
    lower.contains("data:image/")
        || lower.contains("http://www.w3.org/2000/svg")
        || lower.contains("<svg")
}

fn normalize_rel_path(raw: &str) -> String {
    raw.trim_start_matches("./").replace('\\', "/")
}

fn collect_ignored_lines(content: &str) -> BTreeSet<usize> {
    let mut ignored = BTreeSet::new();
    for (idx, line) in content.lines().enumerate() {
        let line_no = idx + 1;
        if line.contains("kento-audit-ignore-next-line") {
            ignored.insert(line_no + 1);
        } else if line.contains("kento-audit-ignore") {
            ignored.insert(line_no);
        }
    }
    ignored
}

/// Replaces `/* ... */` and `// ...` comments with spaces while preserving newlines and byte
/// offsets so line/column reporting remains exact.
fn mask_comments_preserving_layout(src: &str, strip_line_comments: bool) -> String {
    let bytes = src.as_bytes();
    let len = bytes.len();
    let mut out = Vec::with_capacity(len);
    let mut i = 0usize;

    while i < len {
        // Preserve string literals verbatim so `http://` inside strings isn't treated as a comment!
        if bytes[i] == b'\'' || bytes[i] == b'"' || bytes[i] == b'`' {
            let q = bytes[i];
            out.push(q);
            i += 1;
            while i < len && bytes[i] != q {
                if bytes[i] == b'\\' && i + 1 < len {
                    out.push(bytes[i]);
                    out.push(bytes[i + 1]);
                    i += 2;
                    continue;
                }
                out.push(bytes[i]);
                i += 1;
            }
            if i < len {
                out.push(bytes[i]);
                i += 1;
            }
            continue;
        }

        // Block comment `/* ... */`.
        if i + 1 < len && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            out.push(b' ');
            out.push(b' ');
            i += 2;
            while i < len {
                if i + 1 < len && bytes[i] == b'*' && bytes[i + 1] == b'/' {
                    out.push(b' ');
                    out.push(b' ');
                    i += 2;
                    break;
                }
                if bytes[i] == b'\n' {
                    out.push(b'\n');
                } else {
                    out.push(b' ');
                }
                i += 1;
            }
            continue;
        }

        // Line comment `// ...`.
        if strip_line_comments && i + 1 < len && bytes[i] == b'/' && bytes[i + 1] == b'/' {
            while i < len && bytes[i] != b'\n' {
                out.push(b' ');
                i += 1;
            }
            continue;
        }

        out.push(bytes[i]);
        i += 1;
    }

    String::from_utf8(out).unwrap_or_else(|_| src.to_owned())
}

fn compute_line_starts(src: &str) -> Vec<usize> {
    let mut starts = vec![0usize];
    for (idx, b) in src.bytes().enumerate() {
        if b == b'\n' {
            starts.push(idx + 1);
        }
    }
    starts
}

fn offset_to_line_col(line_starts: &[usize], offset: usize) -> (usize, usize) {
    let idx = match line_starts.binary_search(&offset) {
        Ok(i) => i,
        Err(i) => i.saturating_sub(1),
    };
    let line = idx + 1;
    let col = offset.saturating_sub(line_starts[idx]) + 1;
    (line, col)
}

const fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_' || b == b'$'
}

const fn is_ident_continue(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'$'
}

fn round4(v: f64) -> f64 {
    (v * 10_000.0).round() / 10_000.0
}

fn levenshtein(a: &str, b: &str) -> usize {
    let a_chars: Vec<char> = a.chars().collect();
    let b_chars: Vec<char> = b.chars().collect();
    let m = a_chars.len();
    let n = b_chars.len();
    if m == 0 {
        return n;
    }
    if n == 0 {
        return m;
    }
    let mut prev: Vec<usize> = (0..=n).collect();
    let mut curr = vec![0usize; n + 1];
    for i in 1..=m {
        curr[0] = i;
        for j in 1..=n {
            let cost = usize::from(a_chars[i - 1] != b_chars[j - 1]);
            curr[j] = (prev[j] + 1).min(curr[j - 1] + 1).min(prev[j - 1] + cost);
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    prev[n]
}
