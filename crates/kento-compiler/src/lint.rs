//! Built-in design system lint validators implementing [`kento_plugin::Validator`].

use kento_core::{Diagnostic, DiagnosticCode, Severity, TokenDeprecation, TokenGraph, TokenPath};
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

const fn is_deprecated(dep: Option<&TokenDeprecation>) -> bool {
    match dep {
        Some(TokenDeprecation::Flag(b)) => *b,
        Some(TokenDeprecation::Reason(_)) => true,
        None => false,
    }
}
