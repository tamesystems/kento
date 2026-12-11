//! Built-in design system lint validators implementing [`kento_plugin::Validator`].

use crate::filter::glob_match;
use kento_core::{
    Diagnostic, DiagnosticCode, LintRulesConfig, NamingCase, Severity, TokenDeprecation,
    TokenGraph, TokenPath, TokenValue, TypedValue,
};
use kento_plugin::Validator;
use kento_resolver::ResolvedToken;
use std::collections::BTreeMap;

/// Warns when a non-deprecated token references a `$deprecated` token directly or transitively.
pub struct DeprecatedReferenceValidator;

impl Validator for DeprecatedReferenceValidator {
    fn name(&self) -> &'static str {
        "deprecated-reference"
    }

    fn validate(
        &self,
        graph: &TokenGraph,
        resolved: &BTreeMap<TokenPath, ResolvedToken>,
    ) -> Vec<Diagnostic> {
        let mut diagnostics = Vec::new();

        for (path, token) in resolved {
            if is_deprecated(token.deprecated.as_ref()) {
                continue;
            }
            let Some(deps) = graph.dependencies_of(path) else {
                continue;
            };
            for dep in deps {
                if let Some(dep_node) = graph.get(dep)
                    && is_deprecated(dep_node.deprecated.as_ref())
                {
                    let reason_suffix = match &dep_node.deprecated {
                        Some(TokenDeprecation::Reason(msg)) => format!(": {msg}"),
                        _ => String::new(),
                    };
                    let mut diag = Diagnostic::warning(
                        DiagnosticCode::DeprecatedReference,
                        format!(
                            "token '{path}' references deprecated token '{dep}'{reason_suffix}"
                        ),
                    )
                    .with_token_path(path.as_str());
                    if let Some(src) = &token.source {
                        diag = diag.with_source(src);
                    }
                    if let Some(span) = graph.get(path).and_then(|n| n.span) {
                        diag = diag.with_span(span);
                    }
                    diagnostics.push(diag);
                }
            }
        }

        diagnostics
    }
}

/// Reports informational diagnostics for unreferenced tokens defined in primitive token files.
pub struct UnusedPrimitiveValidator;

impl Validator for UnusedPrimitiveValidator {
    fn name(&self) -> &'static str {
        "unused-primitive"
    }

    fn validate(
        &self,
        graph: &TokenGraph,
        resolved: &BTreeMap<TokenPath, ResolvedToken>,
    ) -> Vec<Diagnostic> {
        let mut diagnostics = Vec::new();

        for (path, token) in resolved {
            let is_primitive = token
                .source
                .as_ref()
                .and_then(|p| p.file_name())
                .and_then(|n| n.to_str())
                .is_some_and(|name| name.contains("primitive"));

            if is_primitive && graph.transitive_dependents(path).is_empty() {
                let mut diag = Diagnostic {
                    severity: Severity::Info,
                    code: DiagnosticCode::UnusedToken,
                    message: format!(
                        "primitive token '{path}' is not referenced by any other token"
                    ),
                    token_path: Some(path.as_str().to_owned()),
                    source: token.source.clone(),
                    span: graph.get(path).and_then(|n| n.span),
                };
                if let Some(src) = &token.source {
                    diag = diag.with_source(src);
                }
                diagnostics.push(diag);
            }
        }

        diagnostics
    }
}

/// Runs Kento's built-in lint validators against a resolved token graph.
#[must_use]
pub fn run_default_lints(
    graph: &TokenGraph,
    resolved: &BTreeMap<TokenPath, ResolvedToken>,
) -> Vec<Diagnostic> {
    let validators: [&dyn Validator; 2] =
        [&DeprecatedReferenceValidator, &UnusedPrimitiveValidator];
    let mut diagnostics = Vec::new();
    for v in validators {
        diagnostics.extend(v.validate(graph, resolved));
    }
    diagnostics
}

/// Evaluates configurable built-in design system policy rules from `[validation.rules]`.
#[must_use]
pub fn run_configured_lint_rules(
    rules: &LintRulesConfig,
    graph: &TokenGraph,
    resolved: &BTreeMap<TokenPath, ResolvedToken>,
) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();

    for (path, token) in resolved {
        let raw_path = path.as_str();
        let node = graph.get(path);
        let span = node.and_then(|n| n.span);

        let make_warning = |message: String| {
            let mut diag = Diagnostic::warning(DiagnosticCode::PolicyViolation, message)
                .with_token_path(raw_path);
            if let Some(src) = &token.source {
                diag = diag.with_source(src);
            }
            if let Some(sp) = span {
                diag = diag.with_span(sp);
            }
            diag
        };

        // 1. require_description
        if !rules.require_description.is_empty()
            && rules
                .require_description
                .iter()
                .any(|g| glob_match(g, raw_path))
            && token
                .description
                .as_deref()
                .is_none_or(|d| d.trim().is_empty())
        {
            diagnostics.push(make_warning(format!(
                "token '{raw_path}' is missing a required $description"
            )));
        }

        // 2. naming_case
        if let Some(case) = rules.naming_case {
            for seg in raw_path.split('.') {
                if seg == "$root" || seg.is_empty() {
                    continue;
                }
                if !matches_naming_case(seg, case) {
                    diagnostics.push(make_warning(format!(
                        "token '{raw_path}' segment '{seg}' violates configured naming_case ({case:?})"
                    )));
                    break;
                }
            }
        }

        // 3. no_raw_values_in (semantic layers must alias primitives)
        if !rules.no_raw_values_in.is_empty()
            && rules
                .no_raw_values_in
                .iter()
                .any(|g| glob_match(g, raw_path))
            && let Some(n) = node
            && matches!(n.value, TokenValue::Raw(_))
            && graph
                .dependencies_of(path)
                .is_none_or(std::collections::BTreeSet::is_empty)
        {
            diagnostics.push(make_warning(format!(
                "token '{raw_path}' must reference an alias instead of a raw literal value"
            )));
        }

        // 4. allowed_color_spaces
        if !rules.allowed_color_spaces.is_empty()
            && let Some(TypedValue::Color(c)) = &token.typed
        {
            let space = c.color_space.as_str();
            if !rules
                .allowed_color_spaces
                .iter()
                .any(|allowed| allowed.eq_ignore_ascii_case(space))
            {
                diagnostics.push(make_warning(format!(
                    "color token '{raw_path}' uses disallowed colorSpace '{space}' (allowed: {})",
                    rules.allowed_color_spaces.join(", ")
                )));
            }
        }

        // 5. max_alias_depth
        if let Some(max_depth) = rules.max_alias_depth
            && token.alias_chain.len() > max_depth
        {
            diagnostics.push(make_warning(format!(
                "token '{raw_path}' alias chain depth ({}) exceeds max_alias_depth ({max_depth})",
                token.alias_chain.len()
            )));
        }
    }

    diagnostics
}

fn matches_naming_case(seg: &str, case: NamingCase) -> bool {
    match case {
        NamingCase::KebabCase => {
            !seg.starts_with('-')
                && !seg.ends_with('-')
                && !seg.contains("--")
                && seg
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        }
        NamingCase::SnakeCase => {
            !seg.starts_with('_')
                && !seg.ends_with('_')
                && !seg.contains("__")
                && seg
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        }
        NamingCase::CamelCase => {
            let mut chars = seg.chars();
            let first_ok = chars
                .next()
                .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
            first_ok && chars.all(|c| c.is_ascii_alphanumeric())
        }
        NamingCase::Lowercase => !seg.chars().any(char::is_uppercase),
    }
}

/// Runs built-in lint validators, configurable `[validation.rules]`, plus any external `.wasm`
/// validators configured in `[validation] plugins = [...]` of `kento.toml`.
#[must_use]
pub fn run_project_lints(
    config: &kento_core::Config,
    base_dir: &std::path::Path,
    graph: &TokenGraph,
    resolved: &BTreeMap<TokenPath, ResolvedToken>,
) -> Vec<Diagnostic> {
    let mut diagnostics = run_default_lints(graph, resolved);
    diagnostics.extend(run_configured_lint_rules(
        &config.validation.rules,
        graph,
        resolved,
    ));

    #[cfg(target_arch = "wasm32")]
    {
        let _ = base_dir;
        diagnostics
    }

    #[cfg(not(target_arch = "wasm32"))]
    {
        for raw_path in &config.validation.plugins {
            let raw_str = raw_path.to_string_lossy();
            let (path_part, inline_sha256) = kento_plugin_wasm::split_plugin_checksum(&raw_str);
            let stripped = path_part.strip_prefix("wasm:").unwrap_or(path_part);
            let full_path = if std::path::Path::new(stripped).is_absolute() {
                std::path::PathBuf::from(stripped)
            } else {
                base_dir.join(stripped)
            };
            let expected_sha256 = config
                .validation
                .checksums
                .get(raw_str.as_ref())
                .or_else(|| config.validation.checksums.get(path_part))
                .map(String::as_str)
                .or(inline_sha256);

            match kento_plugin_wasm::WasmPlugin::from_file_verified(&full_path, expected_sha256) {
                Ok(plugin) => diagnostics.extend(plugin.validate(graph, resolved)),
                Err(err) => diagnostics.push(
                    Diagnostic::error(
                        DiagnosticCode::InvalidResolver,
                        format!(
                            "failed to load WASM validator '{}': {err}",
                            full_path.display()
                        ),
                    )
                    .with_source(&full_path),
                ),
            }
        }

        diagnostics
    }
}

const fn is_deprecated(dep: Option<&TokenDeprecation>) -> bool {
    match dep {
        Some(TokenDeprecation::Flag(b)) => *b,
        Some(TokenDeprecation::Reason(_)) => true,
        None => false,
    }
}
