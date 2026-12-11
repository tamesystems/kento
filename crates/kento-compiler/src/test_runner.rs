//! Declarative design-token assertion engine (`kento test`).
//!
//! Evaluates resolver context parity, WCAG 2.1 contrast invariants, required semantic
//! token contracts, and deprecation policies across single or multi-context token graphs.

use crate::{CheckOutput, CompileError, check_project, lint::DeprecatedReferenceValidator};
use kento_core::{
    Config, ContrastAssertion, Severity, TokenAssertion, TokenDeprecation, TokenPath, TypedValue,
};
use kento_plugin::Validator;
use kento_resolver::{ResolvedToken, ResolverDocument};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// Outcome of an individual declarative token assertion.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TestCaseResult {
    pub name: String,
    pub kind: String,
    pub context: String,
    pub passed: bool,
    pub message: String,
}

/// Aggregated report produced by [`run_project_tests`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TestReport {
    pub passed: usize,
    pub failed: usize,
    pub cases: Vec<TestCaseResult>,
}

impl TestReport {
    #[must_use]
    pub const fn all_passed(&self) -> bool {
        self.failed == 0
    }

    fn push(&mut self, case: TestCaseResult) {
        if case.passed {
            self.passed += 1;
        } else {
            self.failed += 1;
        }
        self.cases.push(case);
    }
}

/// Runs all declarative `[tests]` assertions configured in `kento.toml`.
///
/// When `explicit_contexts` is empty and `config.tests.all_contexts` is enabled on a
/// resolver-backed project, every modifier context permutation is evaluated and checked
/// for error-free resolution and token key parity.
pub fn run_project_tests(
    config: &Config,
    base_dir: &Path,
    explicit_contexts: &BTreeMap<String, String>,
) -> Result<TestReport, CompileError> {
    let mut report = TestReport {
        passed: 0,
        failed: 0,
        cases: Vec::new(),
    };

    let context_matrix = discover_test_contexts(config, base_dir, explicit_contexts);
    let mut snapshots: Vec<(String, BTreeMap<String, String>, CheckOutput)> = Vec::new();

    for ctx_map in context_matrix {
        let label = format_context_label(&ctx_map);
        let check = check_project(config, base_dir, &ctx_map)?;
        let errors = check.error_count();
        report.push(TestCaseResult {
            name: format!("resolve ({label})"),
            kind: "resolution".to_owned(),
            context: label.clone(),
            passed: errors == 0,
            message: if errors == 0 {
                format!("resolved {} token(s) with 0 errors", check.resolved.len())
            } else {
                let first = check
                    .diagnostics
                    .iter()
                    .find(|d| d.severity == Severity::Error)
                    .map_or_else(|| "unknown error".to_owned(), ToString::to_string);
                format!("{errors} error(s); first: {first}")
            },
        });
        snapshots.push((label, ctx_map, check));
    }

    // Context parity check: every non-default context should define the same token keys
    // as the baseline context so themes never drop a semantic token unexpectedly.
    if config.tests.all_contexts && snapshots.len() > 1 {
        let baseline_label = snapshots[0].0.clone();
        let baseline_keys: BTreeSet<&TokenPath> = snapshots[0].2.resolved.keys().collect();
        for (label, _, snap) in &snapshots[1..] {
            let current_keys: BTreeSet<&TokenPath> = snap.resolved.keys().collect();
            let missing: Vec<String> = baseline_keys
                .difference(&current_keys)
                .map(ToString::to_string)
                .collect();
            let passed = missing.is_empty();
            report.push(TestCaseResult {
                name: format!("context parity ({label} vs {baseline_label})"),
                kind: "context_parity".to_owned(),
                context: label.clone(),
                passed,
                message: if passed {
                    format!(
                        "all {} baseline token(s) present in {label}",
                        baseline_keys.len()
                    )
                } else {
                    format!("missing {} token(s): {}", missing.len(), missing.join(", "))
                },
            });
        }
    }

    // Evaluate per-context assertions.
    for (label, ctx_map, snap) in &snapshots {
        for contrast in &config.tests.contrast {
            if !context_matches(ctx_map, &contrast.contexts) {
                continue;
            }
            report.push(evaluate_contrast_assertion(contrast, label, &snap.resolved));
        }

        for req in &config.tests.require {
            report.push(evaluate_required_token(req, label, snap));
        }

        if config.tests.no_deprecated_refs {
            let diags = DeprecatedReferenceValidator.validate(&snap.graph, &snap.resolved);
            let passed = diags.is_empty();
            report.push(TestCaseResult {
                name: format!("no deprecated references ({label})"),
                kind: "no_deprecated_refs".to_owned(),
                context: label.clone(),
                passed,
                message: if passed {
                    "no active token references a deprecated token".to_owned()
                } else {
                    format!("{} deprecated reference(s): {}", diags.len(), diags[0])
                },
            });
        }
    }

    Ok(report)
}

fn discover_test_contexts(
    config: &Config,
    base_dir: &Path,
    explicit_contexts: &BTreeMap<String, String>,
) -> Vec<BTreeMap<String, String>> {
    if !explicit_contexts.is_empty() || !config.tests.all_contexts {
        return vec![explicit_contexts.clone()];
    }

    let Some(resolver_rel) = &config.project.resolver else {
        return vec![BTreeMap::new()];
    };
    let resolver_path = base_dir.join(resolver_rel);
    let Ok(doc) = ResolverDocument::load(&resolver_path) else {
        return vec![BTreeMap::new()];
    };

    let modifiers = doc.modifiers_in_order();
    if modifiers.is_empty() {
        return vec![BTreeMap::new()];
    }

    // Build cartesian product of modifier contexts (with default context placed first).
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

fn format_context_label(ctx: &BTreeMap<String, String>) -> String {
    if ctx.is_empty() {
        "default".to_owned()
    } else {
        ctx.iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join(",")
    }
}

fn context_matches(active: &BTreeMap<String, String>, filters: &[String]) -> bool {
    if filters.is_empty() {
        return true;
    }
    filters.iter().any(|entry| {
        if let Some((k, v)) = entry.split_once('=') {
            active.get(k.trim()).is_some_and(|val| val == v.trim())
        } else {
            false
        }
    })
}

fn lookup_color_token<'a>(
    raw_path: &str,
    role: &str,
    resolved: &'a BTreeMap<TokenPath, ResolvedToken>,
) -> Result<&'a kento_color::ColorValue, String> {
    let path = TokenPath::parse(raw_path)
        .map_err(|_| format!("invalid {role} token path '{raw_path}'"))?;
    let tok = resolved
        .get(&path)
        .ok_or_else(|| format!("{role} token '{raw_path}' not found"))?;
    match &tok.typed {
        Some(TypedValue::Color(color)) => Ok(color),
        _ => Err(format!(
            "{role} token '{raw_path}' must resolve to a color token"
        )),
    }
}

fn resolve_effective_surface(
    background: &kento_color::ColorValue,
    background_name: &str,
    over: Option<&str>,
    resolved: &BTreeMap<TokenPath, ResolvedToken>,
) -> Result<(kento_color::ColorValue, String), String> {
    if let Some(over_raw) = over {
        let backdrop = lookup_color_token(over_raw, "backdrop 'over'", resolved)?;
        if !backdrop.is_opaque() {
            return Err(format!(
                "backdrop 'over' token '{over_raw}' is translucent (alpha={:.3}); WCAG contrast requires an opaque base surface",
                backdrop.alpha
            ));
        }
        let composited = background
            .composite_over(backdrop)
            .map_err(|err| format!("failed to composite background over '{over_raw}': {err}"))?;
        let desc = if background.is_opaque() {
            composited.to_css()
        } else {
            format!(
                "{} [{} over {}]",
                composited.to_css(),
                background.to_css(),
                backdrop.to_css()
            )
        };
        Ok((composited, desc))
    } else if !background.is_opaque() {
        Err(format!(
            "background token '{background_name}' is translucent (alpha={:.3}); specify 'over = \"<surface.token>\"' to composite it onto an opaque backdrop",
            background.alpha
        ))
    } else {
        Ok((background.clone(), background.to_css()))
    }
}

/// Evaluates a single WCAG 2.1 contrast assertion against a resolved token map.
///
/// Automatically alpha-composites translucent foregrounds (`alpha < 1.0`) over the
/// effective background. When `assertion.over` is specified, `background` is first
/// alpha-composited onto the opaque `over` backdrop token.
#[must_use]
pub fn evaluate_contrast_assertion(
    assertion: &ContrastAssertion,
    context_label: &str,
    resolved: &BTreeMap<TokenPath, ResolvedToken>,
) -> TestCaseResult {
    let base_name = assertion.name.clone().unwrap_or_else(|| {
        if let Some(over) = &assertion.over {
            format!(
                "{} on {} over {over}",
                assertion.foreground, assertion.background
            )
        } else {
            format!("{} on {}", assertion.foreground, assertion.background)
        }
    });
    let name = format!("{base_name} ({context_label})");
    let fail = |message: String| TestCaseResult {
        name: name.clone(),
        kind: "contrast".to_owned(),
        context: context_label.to_owned(),
        passed: false,
        message,
    };

    let ink = match lookup_color_token(&assertion.foreground, "foreground", resolved) {
        Ok(c) => c,
        Err(msg) => return fail(msg),
    };
    let bg_raw = match lookup_color_token(&assertion.background, "background", resolved) {
        Ok(c) => c,
        Err(msg) => return fail(msg),
    };
    let (surface, surface_desc) = match resolve_effective_surface(
        bg_raw,
        &assertion.background,
        assertion.over.as_deref(),
        resolved,
    ) {
        Ok(res) => res,
        Err(msg) => return fail(msg),
    };

    let (painted_ink, ink_desc) = if ink.is_opaque() {
        (ink.clone(), ink.to_css())
    } else {
        match ink.composite_over(&surface) {
            Ok(composited) => {
                let desc = format!(
                    "{} [{} over {}]",
                    composited.to_css(),
                    ink.to_css(),
                    surface.to_css()
                );
                (composited, desc)
            }
            Err(err) => {
                return fail(format!(
                    "failed to composite foreground over background: {err}"
                ));
            }
        }
    };

    match painted_ink.contrast_ratio(&surface) {
        Ok(ratio) => {
            let passed = ratio >= assertion.min_ratio;
            TestCaseResult {
                name,
                kind: "contrast".to_owned(),
                context: context_label.to_owned(),
                passed,
                message: if passed {
                    format!(
                        "{ratio:.2}:1 >= {:.2}:1 ({ink_desc} vs {surface_desc})",
                        assertion.min_ratio
                    )
                } else {
                    format!(
                        "{ratio:.2}:1 < required {:.2}:1 ({ink_desc} vs {surface_desc})",
                        assertion.min_ratio
                    )
                },
            }
        }
        Err(err) => fail(format!("failed to compute contrast ratio: {err}")),
    }
}

fn evaluate_required_token(
    assertion: &TokenAssertion,
    context_label: &str,
    snap: &CheckOutput,
) -> TestCaseResult {
    let base_name = assertion
        .name
        .clone()
        .unwrap_or_else(|| format!("require {}", assertion.path));
    let name = format!("{base_name} ({context_label})");

    let Ok(path) = TokenPath::parse(&assertion.path) else {
        return TestCaseResult {
            name,
            kind: "require".to_owned(),
            context: context_label.to_owned(),
            passed: false,
            message: format!("invalid token path '{}'", assertion.path),
        };
    };

    let Some(tok) = snap.resolved.get(&path) else {
        return TestCaseResult {
            name,
            kind: "require".to_owned(),
            context: context_label.to_owned(),
            passed: false,
            message: format!("required token '{}' is missing", assertion.path),
        };
    };

    if let Some(expected_type) = &assertion.token_type {
        let actual_type = tok
            .token_type
            .as_ref()
            .map_or("untyped", kento_core::TokenType::as_dtcg_str);
        if actual_type != expected_type {
            return TestCaseResult {
                name,
                kind: "require".to_owned(),
                context: context_label.to_owned(),
                passed: false,
                message: format!(
                    "expected type '{expected_type}', found '{actual_type}' on '{}'",
                    assertion.path
                ),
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
            context: context_label.to_owned(),
            passed: false,
            message: format!(
                "token '{}' is deprecated but asserted as non-deprecated",
                assertion.path
            ),
        };
    }

    TestCaseResult {
        name,
        kind: "require".to_owned(),
        context: context_label.to_owned(),
        passed: true,
        message: format!(
            "present (type: {})",
            tok.token_type
                .as_ref()
                .map_or("untyped", kento_core::TokenType::as_dtcg_str)
        ),
    }
}
