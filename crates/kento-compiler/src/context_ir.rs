//! Unified multi-context / multi-axis resolved IR shared by all target emitters,
//! declarative test runner, and codebase auditor.
//!
//! Works identically over filesystem-backed resolvers (`resolve_document_file`) and
//! in-memory virtual file maps (`resolve_document_in_memory`), eliminating duplication
//! between native CLI and WebAssembly builds.

use crate::filter;
use kento_core::{Severity, TargetConfig, TokenGraph, TokenPath};
use kento_resolver::{ResolvedToken, ResolverDocument, ResolverRunOutput};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

/// Upper bound on cartesian multi-axis combinations evaluated for compound override detection.
/// Easily accommodates realistic multi-axis systems (e.g. 4 themes × 4 densities × 2 contrasts = 32)
/// while preventing exponential blowup on adversarial inputs.
pub const MAX_COMPOUND_COMBINATIONS: usize = 64;

/// A single orthogonal modifier axis declared in a DTCG 2025.10 resolver document
/// (e.g. `theme: [light, dark, high-contrast]`, `density: [comfortable, compact, hmi]`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModifierAxis {
    pub name: String,
    pub default_value: String,
    /// Ordered context values for this axis (default first, followed by remaining contexts).
    pub values: Vec<String>,
}

/// A resolved token snapshot for a concrete modifier context assignment.
#[derive(Debug, Clone)]
pub struct ContextSnapshot {
    pub inputs: BTreeMap<String, String>,
    pub graph: TokenGraph,
    pub resolved: BTreeMap<TokenPath, ResolvedToken>,
    /// For each modifier, where its context in `inputs` gets each token its sources set
    /// themselves (see [`ResolverRunOutput::context_origins`]). Empty where the caller
    /// that built the snapshot had no resolver run to take it from.
    pub context_origins: BTreeMap<String, BTreeMap<TokenPath, String>>,
}

/// Token overrides that only arise when two or more non-default modifier axes interact
/// (i.e. values that differ from independent superposition of single-axis slices).
#[derive(Debug, Clone)]
pub struct CompoundOverride {
    /// Only the non-default axes active in this combination (e.g. `theme=high-contrast, density=hmi`).
    pub non_default: BTreeMap<String, String>,
    /// Full modifier assignment for this combination.
    pub full_inputs: BTreeMap<String, String>,
    /// Canonical sorted key (`axis1=val1,axis2=val2`) over `non_default`.
    pub key: String,
    /// Tokens whose resolved value differs from independent single-axis superposition.
    pub tokens: BTreeMap<TokenPath, ResolvedToken>,
}

/// A modifier context (or combination of contexts) whose resolution reported errors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextFailure {
    /// The axes that differ from the build's baseline, with the failing context of each.
    pub varied: BTreeMap<String, String>,
    /// The resolver's error diagnostics for that run.
    pub diagnostics: Vec<String>,
    /// Ids of the targets that need the run (empty when the caller is not a target).
    pub targets: BTreeSet<String>,
}

impl ContextFailure {
    /// Describes a failed `run` at `inputs`; `None` when the run has no error.
    #[must_use]
    pub fn from_run(
        inputs: &BTreeMap<String, String>,
        baseline: &BTreeMap<String, String>,
        run: &ResolverRunOutput,
    ) -> Option<Self> {
        let diagnostics: Vec<String> = run
            .diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .map(ToString::to_string)
            .collect();
        if diagnostics.is_empty() {
            return None;
        }
        let mut varied: BTreeMap<String, String> = inputs
            .iter()
            .filter(|(axis, value)| baseline.get(*axis) != Some(*value))
            .map(|(axis, value)| (axis.clone(), value.clone()))
            .collect();
        if varied.is_empty() {
            varied.clone_from(inputs);
        }
        Some(Self {
            varied,
            diagnostics,
            targets: BTreeSet::new(),
        })
    }
}

impl std::fmt::Display for ContextFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let which: Vec<String> = self
            .varied
            .iter()
            .map(|(axis, context)| format!("axis '{axis}', context '{context}'"))
            .collect();
        write!(f, "{} failed to resolve", which.join(" combined with "))?;
        if !self.targets.is_empty() {
            let targets: Vec<String> = self.targets.iter().map(|t| format!("'{t}'")).collect();
            write!(f, " (needed by target {})", targets.join(", "))?;
        }
        write!(f, ": {}", self.diagnostics.join("; "))
    }
}

/// Every failed context run of a build that some target needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextFailureReport(pub Vec<ContextFailure>);

impl std::fmt::Display for ContextFailureReport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        writeln!(
            f,
            "{} modifier context(s) failed to resolve; no files were written:",
            self.0.len()
        )?;
        for (idx, failure) in self.0.iter().enumerate() {
            if idx > 0 {
                writeln!(f)?;
            }
            write!(f, "  - {failure}")?;
        }
        Ok(())
    }
}

/// Which runs of a [`MultiAxisIR`] a consumer reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContextNeed {
    /// Every single-axis slice and every multi-axis combination.
    All,
    /// Single-axis slices of every axis, no combinations.
    SingleAxis,
    /// Slices of the primary axis only.
    PrimaryAxis,
}

type AxisSlices = BTreeMap<String, BTreeMap<String, Arc<ContextSnapshot>>>;

/// Every write must belong to just one axis, even if it writes the default
/// value. The resolver has already ruled out group changes and inheritance.
/// A token reads its own definition and the transitive `alias_chain` (including
/// property pointers and composite references). If that trace touches only A,
/// varying B cannot change the trace: the first differing read would have to
/// be a B write already on the trace. Check every slice because A can reroute
/// an alias. Requiring monotone keys also makes CSS name membership a union.
fn independent(slices: &AxisSlices, baseline: &ContextSnapshot) -> bool {
    let mut owners = HashMap::new();
    for (axis, values) in slices {
        for snap in values.values() {
            let Some(origins) = snap.context_origins.get(axis) else {
                return false;
            };
            for path in origins.keys() {
                if owners.insert(path, axis).is_some_and(|prior| prior != axis) {
                    return false;
                }
            }
        }
    }
    slices.values().flat_map(BTreeMap::values).all(|snap| {
        baseline
            .resolved
            .keys()
            .all(|path| snap.resolved.contains_key(path))
            && snap.resolved.values().all(|token| {
                let mut reads = std::iter::once(&token.path)
                    .chain(&token.alias_chain)
                    .filter_map(|p| owners.get(p));
                let first = reads.next();
                reads.all(|axis| Some(axis) == first)
            })
    })
}

/// Unified multi-axis resolved Intermediate Representation (IR).
#[derive(Debug, Clone)]
pub struct MultiAxisIR {
    /// Ordered modifier axes from `resolutionOrder`.
    pub axes: Vec<ModifierAxis>,
    /// Complete baseline modifier assignment (defaults merged with explicit overrides).
    pub baseline_inputs: BTreeMap<String, String>,
    /// Resolved snapshot at `baseline_inputs`.
    pub baseline: Arc<ContextSnapshot>,
    /// Single-axis slices: `axis_name -> context_value -> ContextSnapshot`
    /// (varying that single axis while holding all other axes at baseline).
    pub axis_slices: AxisSlices,
    /// Multi-axis combinations where at least 2 axes differ from baseline.
    pub combinations: Vec<ContextSnapshot>,
    /// Slices and combinations that failed to resolve (and are therefore absent above).
    pub failed: Vec<ContextFailure>,
}

impl MultiAxisIR {
    /// Builds a [`MultiAxisIR`] from a parsed [`ResolverDocument`], a baseline [`ContextSnapshot`],
    /// and a pure resolver closure (filesystem or in-memory VFS).
    #[must_use]
    pub fn build(
        doc: &ResolverDocument,
        base_contexts: &BTreeMap<String, String>,
        baseline: ContextSnapshot,
        resolve: &impl Fn(&BTreeMap<String, String>) -> ResolverRunOutput,
    ) -> Self {
        Self::build_for_targets(doc, base_contexts, baseline, resolve, None)
    }

    /// Only delta emitters can omit independent runs. Public IR and audit
    /// consumers enumerate actual snapshots, so they always take the full product.
    #[allow(clippy::too_many_lines)]
    pub(crate) fn build_for_targets(
        doc: &ResolverDocument,
        base_contexts: &BTreeMap<String, String>,
        baseline: ContextSnapshot,
        resolve: &impl Fn(&BTreeMap<String, String>) -> ResolverRunOutput,
        mut omitted: Option<&mut Vec<BTreeMap<String, String>>>,
    ) -> Self {
        let mut axes = Vec::new();
        let mut baseline_inputs = base_contexts.clone();

        for (mod_name, modifier) in doc.modifiers_in_order() {
            if modifier.contexts.is_empty() {
                continue;
            }
            let default_value = base_contexts
                .get(&mod_name)
                .filter(|v| modifier.contexts.contains_key(*v))
                .or(modifier
                    .default
                    .as_ref()
                    .filter(|v| modifier.contexts.contains_key(*v)))
                .or_else(|| modifier.contexts.keys().next())
                .cloned()
                .unwrap_or_default();

            let mut values = Vec::with_capacity(modifier.contexts.len());
            if !default_value.is_empty() {
                values.push(default_value.clone());
            }
            for key in modifier.contexts.keys() {
                if !values.contains(key) {
                    values.push(key.clone());
                }
            }
            baseline_inputs
                .entry(mod_name.clone())
                .or_insert_with(|| default_value.clone());
            axes.push(ModifierAxis {
                name: mod_name,
                default_value,
                values,
            });
        }

        let mut baseline = baseline;
        baseline.inputs.clone_from(&baseline_inputs);

        let baseline = Arc::new(baseline);
        // Each default must occur in a real run, alongside another axis's variation.
        let mut overlays = omitted.is_some()
            && axes.len() == 2
            && axes.iter().all(|a| {
                a.values.len() > 1
                    && !a.default_value.is_empty()
                    && !a.name.contains(['=', ','])
                    && a.values.iter().all(|v| !v.contains(','))
            });

        // Resolve single-axis slices (reusing baseline for each axis's default value).
        let mut failed = Vec::new();
        let mut axis_slices: AxisSlices = BTreeMap::new();
        for axis in &axes {
            let mut slices = BTreeMap::new();
            for val in &axis.values {
                if *val == axis.default_value {
                    slices.insert(val.clone(), baseline.clone());
                    continue;
                }
                let mut inputs = baseline_inputs.clone();
                inputs.insert(axis.name.clone(), val.clone());
                let run = resolve(&inputs);
                overlays &= run.token_overlays;
                if let Some(failure) = ContextFailure::from_run(&inputs, &baseline_inputs, &run) {
                    failed.push(failure);
                } else {
                    slices.insert(
                        val.clone(),
                        Arc::new(ContextSnapshot {
                            inputs,
                            graph: run.graph,
                            resolved: run.resolution.tokens,
                            context_origins: run.context_origins,
                        }),
                    );
                }
            }
            axis_slices.insert(axis.name.clone(), slices);
        }

        // Resolve multi-axis combinations (only combinations with >= 2 non-default axes)
        // when the cartesian size is bounded.
        let mut combinations = Vec::new();
        if axes.len() >= 2 {
            let total_combos: usize = axes
                .iter()
                .try_fold(1usize, |acc, a| acc.checked_mul(a.values.len()))
                .unwrap_or(usize::MAX);
            if total_combos <= MAX_COMPOUND_COMBINATIONS {
                let mut cartesian: Vec<BTreeMap<String, String>> = vec![baseline_inputs.clone()];
                for axis in &axes {
                    let mut next = Vec::with_capacity(cartesian.len() * axis.values.len());
                    for existing in &cartesian {
                        for val in &axis.values {
                            let mut cloned = existing.clone();
                            cloned.insert(axis.name.clone(), val.clone());
                            next.push(cloned);
                        }
                    }
                    cartesian = next;
                }

                let skip = overlays && failed.is_empty() && independent(&axis_slices, &baseline);
                for combo_inputs in cartesian {
                    let diff_axes = axes
                        .iter()
                        .filter(|a| {
                            combo_inputs.get(&a.name).map(String::as_str)
                                != Some(a.default_value.as_str())
                        })
                        .count();
                    if diff_axes < 2 {
                        continue;
                    }
                    if skip && let Some(labels) = &mut omitted {
                        labels.push(combo_inputs);
                        continue;
                    }
                    let run = resolve(&combo_inputs);
                    if let Some(failure) =
                        ContextFailure::from_run(&combo_inputs, &baseline_inputs, &run)
                    {
                        failed.push(failure);
                    } else {
                        combinations.push(ContextSnapshot {
                            inputs: combo_inputs,
                            graph: run.graph,
                            resolved: run.resolution.tokens,
                            context_origins: run.context_origins,
                        });
                    }
                }
            }
        }

        Self {
            axes,
            baseline_inputs,
            baseline,
            axis_slices,
            combinations,
            failed,
        }
    }

    /// The failed runs a consumer with the given [`ContextNeed`] depends on.
    #[must_use]
    pub fn failures(&self, need: ContextNeed) -> Vec<ContextFailure> {
        let primary = self.primary_axis().map(|a| a.name.as_str());
        self.failed
            .iter()
            .filter(|f| match need {
                ContextNeed::All => true,
                ContextNeed::SingleAxis => f.varied.len() == 1,
                ContextNeed::PrimaryAxis => {
                    f.varied.len() == 1 && f.varied.keys().next().map(String::as_str) == primary
                }
            })
            .cloned()
            .collect()
    }

    /// Returns a new [`MultiAxisIR`] whose snapshots are filtered by `target.include`/`exclude`.
    #[must_use]
    pub fn filter_for_target(&self, target: &TargetConfig) -> Self {
        if target.include.is_empty() && target.exclude.is_empty() {
            return self.clone();
        }
        let filter_snap = |snap: &ContextSnapshot| ContextSnapshot {
            inputs: snap.inputs.clone(),
            graph: snap.graph.clone(),
            context_origins: snap.context_origins.clone(),
            resolved: filter::filter_resolved(&snap.resolved, target),
        };
        Self {
            axes: self.axes.clone(),
            baseline_inputs: self.baseline_inputs.clone(),
            baseline: Arc::new(filter_snap(&self.baseline)),
            axis_slices: self
                .axis_slices
                .iter()
                .map(|(axis, slices)| {
                    (
                        axis.clone(),
                        slices
                            .iter()
                            .map(|(val, snap)| (val.clone(), Arc::new(filter_snap(snap))))
                            .collect(),
                    )
                })
                .collect(),
            combinations: self.combinations.iter().map(filter_snap).collect(),
            failed: self.failed.clone(),
        }
    }

    /// Returns a new [`MultiAxisIR`] restricted to the given set of token paths
    /// (used when `split_by_group = true` is combined with `contexts = true`).
    #[must_use]
    pub fn restrict_paths(&self, allowed: &BTreeSet<TokenPath>) -> Self {
        self.restrict_where(|path| allowed.contains(path))
    }

    /// Returns a new [`MultiAxisIR`] whose snapshots keep only the token paths `keep` accepts.
    #[must_use]
    pub fn restrict_where(&self, keep: impl Fn(&TokenPath) -> bool) -> Self {
        let restrict_snap = |snap: &ContextSnapshot| ContextSnapshot {
            inputs: snap.inputs.clone(),
            graph: snap.graph.clone(),
            context_origins: snap.context_origins.clone(),
            resolved: snap
                .resolved
                .iter()
                .filter(|(p, _)| keep(p))
                .map(|(p, t)| (p.clone(), t.clone()))
                .collect(),
        };
        Self {
            axes: self.axes.clone(),
            baseline_inputs: self.baseline_inputs.clone(),
            baseline: Arc::new(restrict_snap(&self.baseline)),
            axis_slices: self
                .axis_slices
                .iter()
                .map(|(axis, slices)| {
                    (
                        axis.clone(),
                        slices
                            .iter()
                            .map(|(val, snap)| (val.clone(), Arc::new(restrict_snap(snap))))
                            .collect(),
                    )
                })
                .collect(),
            combinations: self.combinations.iter().map(restrict_snap).collect(),
            failed: self.failed.clone(),
        }
    }

    /// Returns `true` if there is more than one orthogonal modifier axis.
    #[must_use]
    pub const fn is_multi_axis(&self) -> bool {
        self.axes.len() > 1
    }

    /// Returns the first modifier axis in `resolutionOrder`, if any.
    #[must_use]
    pub fn primary_axis(&self) -> Option<&ModifierAxis> {
        self.axes.first()
    }

    /// Returns resolved token maps for every value of the primary axis.
    #[must_use]
    pub fn primary_axis_tokens(&self) -> BTreeMap<String, BTreeMap<TokenPath, ResolvedToken>> {
        let Some(primary) = self.primary_axis() else {
            return BTreeMap::new();
        };
        let Some(slices) = self.axis_slices.get(&primary.name) else {
            return BTreeMap::new();
        };
        slices
            .iter()
            .map(|(val, snap)| (val.clone(), snap.resolved.clone()))
            .collect()
    }

    /// Returns full `(graph, resolved)` snapshots for every value of the primary axis.
    #[must_use]
    pub fn primary_axis_snapshots(
        &self,
    ) -> BTreeMap<String, (TokenGraph, BTreeMap<TokenPath, ResolvedToken>)> {
        let Some(primary) = self.primary_axis() else {
            return BTreeMap::new();
        };
        let Some(slices) = self.axis_slices.get(&primary.name) else {
            return BTreeMap::new();
        };
        slices
            .iter()
            .map(|(val, snap)| (val.clone(), (snap.graph.clone(), snap.resolved.clone())))
            .collect()
    }

    /// Returns all snapshots (baseline, single-axis slices, and compound combinations).
    pub fn all_snapshots(&self) -> impl Iterator<Item = &ContextSnapshot> {
        std::iter::once(self.baseline.as_ref())
            .chain(
                self.axis_slices
                    .values()
                    .flat_map(BTreeMap::values)
                    .map(Arc::as_ref),
            )
            .chain(self.combinations.iter())
    }

    /// Returns tokens whose resolved value is identical across every resolved context and axis.
    #[must_use]
    pub fn invariant_tokens(&self) -> BTreeMap<TokenPath, ResolvedToken> {
        let mut out = BTreeMap::new();
        for (path, base_tok) in &self.baseline.resolved {
            let is_invariant = self.all_snapshots().all(|snap| {
                snap.resolved
                    .get(path)
                    .is_some_and(|tok| tok.value == base_tok.value)
            });
            if is_invariant {
                out.insert(path.clone(), base_tok.clone());
            }
        }
        out
    }

    /// Returns the set of token paths that vary across values of `axis_name`.
    #[must_use]
    pub fn axis_varying_paths(&self, axis_name: &str) -> BTreeSet<TokenPath> {
        let mut varying = BTreeSet::new();
        let Some(slices) = self.axis_slices.get(axis_name) else {
            return varying;
        };
        for snap in slices.values() {
            for (path, tok) in &snap.resolved {
                if self
                    .baseline
                    .resolved
                    .get(path)
                    .is_none_or(|b| b.value != tok.value)
                {
                    varying.insert(path.clone());
                }
            }
            for path in self.baseline.resolved.keys() {
                if !snap.resolved.contains_key(path) {
                    varying.insert(path.clone());
                }
            }
        }
        varying
    }

    /// Returns the resolved tokens for `axis_name = value` restricted to paths varying on `axis_name`.
    #[must_use]
    pub fn axis_varying_tokens(
        &self,
        axis_name: &str,
        value: &str,
    ) -> BTreeMap<TokenPath, ResolvedToken> {
        let varying = self.axis_varying_paths(axis_name);
        let Some(snap) = self.axis_slices.get(axis_name).and_then(|m| m.get(value)) else {
            return BTreeMap::new();
        };
        varying
            .into_iter()
            .filter_map(|p| snap.resolved.get(&p).map(|t| (p, t.clone())))
            .collect()
    }

    /// Computes genuine compound overrides: multi-axis combinations whose resolved tokens
    /// differ from the independent superposition of their single-axis slices in `resolutionOrder`.
    #[must_use]
    pub fn compound_overrides(&self) -> Vec<CompoundOverride> {
        let mut out = Vec::new();
        for combo in &self.combinations {
            let mut non_default = BTreeMap::new();
            let mut active_non_default_ordered: Vec<(&str, &str)> = Vec::new();
            for axis in &self.axes {
                if let Some(val) = combo.inputs.get(&axis.name)
                    && val != &axis.default_value
                {
                    non_default.insert(axis.name.clone(), val.clone());
                    active_non_default_ordered.push((axis.name.as_str(), val.as_str()));
                }
            }
            if active_non_default_ordered.len() < 2 {
                continue;
            }

            let mut diff_tokens = BTreeMap::new();
            for (path, actual_tok) in &combo.resolved {
                let base_val = self.baseline.resolved.get(path).map(|t| &t.value);
                // Independent superposition in `resolutionOrder`: start from baseline,
                // apply each active non-default axis slice if that slice changed `path`.
                let mut predicted = base_val;
                for (axis_name, val) in &active_non_default_ordered {
                    if let Some(slice_tok) = self
                        .axis_slices
                        .get(*axis_name)
                        .and_then(|m| m.get(*val))
                        .and_then(|s| s.resolved.get(path))
                        && Some(&slice_tok.value) != base_val
                    {
                        predicted = Some(&slice_tok.value);
                    }
                }
                if predicted != Some(&actual_tok.value) {
                    diff_tokens.insert(path.clone(), actual_tok.clone());
                }
            }

            if !diff_tokens.is_empty() {
                let key = format_context_key(&non_default);
                out.push(CompoundOverride {
                    non_default,
                    full_inputs: combo.inputs.clone(),
                    key,
                    tokens: diff_tokens,
                });
            }
        }
        out
    }
}

/// Formats a modifier context map into canonical sorted `k1=v1,k2=v2` form.
#[must_use]
pub fn format_context_key(ctx: &BTreeMap<String, String>) -> String {
    if ctx.is_empty() {
        "default".to_owned()
    } else {
        ctx.iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join(",")
    }
}

/// Builds the ordered cartesian product of modifier contexts from a [`ResolverDocument`],
/// placing each axis's default context first.
#[must_use]
pub fn discover_context_matrix(
    doc: &ResolverDocument,
    explicit_contexts: &BTreeMap<String, String>,
) -> Vec<BTreeMap<String, String>> {
    if !explicit_contexts.is_empty() {
        return vec![explicit_contexts.clone()];
    }
    let modifiers = doc.modifiers_in_order();
    if modifiers.is_empty() {
        return vec![BTreeMap::new()];
    }

    let mut combos: Vec<BTreeMap<String, String>> = vec![BTreeMap::new()];
    for (mod_name, modifier) in modifiers {
        let mut ordered_values: Vec<String> = Vec::new();
        if let Some(def) = &modifier.default
            && modifier.contexts.contains_key(def)
        {
            ordered_values.push(def.clone());
        }
        for key in modifier.contexts.keys() {
            if !ordered_values.contains(key) {
                ordered_values.push(key.clone());
            }
        }
        if ordered_values.is_empty() {
            continue;
        }

        let mut next = Vec::with_capacity(combos.len() * ordered_values.len());
        for existing in &combos {
            for val in &ordered_values {
                let mut cloned = existing.clone();
                cloned.insert(mod_name.clone(), val.clone());
                next.push(cloned);
            }
        }
        combos = next;
    }
    combos
}

/// Checks whether an active modifier context map satisfies a list of filter expressions.
///
/// Each entry in `filters` may be a single `axis=value` clause or a comma-separated
/// conjunction (`axis1=val1,axis2=val2`) requiring all clauses in that entry to match.
/// Multiple entries in `filters` are combined with logical OR.
#[must_use]
pub fn context_matches_filters(active: &BTreeMap<String, String>, filters: &[String]) -> bool {
    if filters.is_empty() {
        return true;
    }
    filters.iter().any(|entry| {
        let mut saw_clause = false;
        for clause in entry.split(',') {
            let trimmed = clause.trim();
            if trimmed.is_empty() {
                continue;
            }
            saw_clause = true;
            let Some((k, v)) = trimmed.split_once('=') else {
                return false;
            };
            if active.get(k.trim()).is_none_or(|val| val != v.trim()) {
                return false;
            }
        }
        saw_clause
    })
}
