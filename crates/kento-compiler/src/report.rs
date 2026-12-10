//! GitHub-Flavored Markdown reporters for CI pull request comments
//! (`kento diff --format markdown`, `kento test --format markdown`, `kento lint --format markdown`).

use crate::{ChangeSeverity, SemVerBump, SemanticDiff, TestReport, TokenChangeKind};
use kento_core::{Diagnostic, Severity};
use serde_json::Value;
use std::fmt::Write as _;

/// Renders a [`SemanticDiff`] as a GitHub-Flavored Markdown PR impact report.
#[must_use]
pub fn render_diff_markdown(base_label: &str, head_label: &str, diff: &SemanticDiff) -> String {
    let mut out = String::new();
    let bump_badge = match diff.suggested_bump {
        SemVerBump::Major => "🔴 **MAJOR (Breaking)**",
        SemVerBump::Minor => "🟢 **MINOR (Additive)**",
        SemVerBump::Patch => "🔵 **PATCH**",
        SemVerBump::None => "⚪ **NONE**",
    };

    let _ = writeln!(out, "### Kento Design Token Diff");
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "**Comparison:** `{}` → `{}` · **Suggested release:** {bump_badge}",
        md_code(base_label),
        md_code(head_label)
    );
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "| Breaking | Added | Modified | Removed | Deprecated |"
    );
    let _ = writeln!(out, "| :---: | :---: | :---: | :---: | :---: |");
    let _ = writeln!(
        out,
        "| **{}** | {} | {} | {} | {} |",
        diff.summary.breaking,
        diff.summary.added,
        diff.summary.modified,
        diff.summary.removed,
        diff.summary.deprecated
    );

    if diff.changes.is_empty() {
        let _ = writeln!(out, "\nNo semantic token changes detected.");
        return out;
    }

    let _ = writeln!(out);
    let _ = writeln!(out, "| Severity | Token | Change | Blast Radius |");
    let _ = writeln!(out, "| :--- | :--- | :--- | :---: |");

    for change in &diff.changes {
        let sev = match change.severity {
            ChangeSeverity::Breaking => "🔴 Breaking",
            ChangeSeverity::Additive => "🟢 Additive",
            ChangeSeverity::Patch => "🔵 Patch",
        };
        let (detail, radius) = describe_change(&change.kind);
        let _ = writeln!(
            out,
            "| {sev} | `{}` | {detail} | {radius} |",
            md_code(change.path.as_str())
        );
    }

    out
}

/// Renders a [`TestReport`] as a GitHub-Flavored Markdown summary table.
#[must_use]
pub fn render_test_markdown(report: &TestReport) -> String {
    let mut out = String::new();
    let status = if report.all_passed() {
        "✅ **PASSED**"
    } else {
        "❌ **FAILED**"
    };

    let _ = writeln!(out, "### Kento Token Assertions — {status}");
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "**{} passed** · **{} failed** ({} total)",
        report.passed,
        report.failed,
        report.cases.len()
    );

    if report.cases.is_empty() {
        return out;
    }

    let _ = writeln!(out);
    let _ = writeln!(out, "| Status | Assertion | Context | Details |");
    let _ = writeln!(out, "| :---: | :--- | :--- | :--- |");

    for case in &report.cases {
        let badge = if case.passed { "✅" } else { "❌" };
        let _ = writeln!(
            out,
            "| {badge} | {} | `{}` | {} |",
            md_cell(&case.name),
            md_code(&case.context),
            md_cell(&case.message)
        );
    }

    out
}

/// Renders lint [`Diagnostic`] items as a GitHub-Flavored Markdown table.
#[must_use]
pub fn render_lint_markdown(diagnostics: &[Diagnostic]) -> String {
    let mut out = String::new();
    let errors = diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .count();
    let warnings = diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Warning)
        .count();
    let infos = diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Info)
        .count();

    let status = if errors > 0 {
        "❌ **ERRORS**"
    } else if warnings > 0 {
        "⚠️ **WARNINGS**"
    } else {
        "✅ **CLEAN**"
    };

    let _ = writeln!(out, "### Kento Policy Lint — {status}");
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "**{errors}** error(s) · **{warnings}** warning(s) · **{infos}** info(s)"
    );

    if diagnostics.is_empty() {
        return out;
    }

    let _ = writeln!(out);
    let _ = writeln!(out, "| Severity | Code | Token | Message |");
    let _ = writeln!(out, "| :---: | :--- | :--- | :--- |");

    for diag in diagnostics {
        let badge = match diag.severity {
            Severity::Error => "❌ Error",
            Severity::Warning => "⚠️ Warning",
            Severity::Info => "ℹ️ Info",
        };
        let token = diag
            .token_path
            .as_deref()
            .map_or_else(|| "—".to_owned(), |p| format!("`{}`", md_code(p)));
        let _ = writeln!(
            out,
            "| {badge} | `{}` | {token} | {} |",
            diag.code,
            md_cell(&diag.message)
        );
    }

    out
}

fn describe_change(kind: &TokenChangeKind) -> (String, String) {
    match kind {
        TokenChangeKind::Added { value, .. } => (
            format!("Added `{}`", format_compact_val(value)),
            "0".to_owned(),
        ),
        TokenChangeKind::Removed {
            dependent_count, ..
        } => (
            "Removed token".to_owned(),
            format!("{dependent_count} dependent(s)"),
        ),
        TokenChangeKind::TypeChanged {
            old_type,
            new_type,
            dependent_count,
            ..
        } => (
            format!(
                "Type `{}` → `{}`",
                old_type.map_or("untyped", |t| t.as_dtcg_str()),
                new_type.map_or("untyped", |t| t.as_dtcg_str())
            ),
            format!("{dependent_count} dependent(s)"),
        ),
        TokenChangeKind::ValueChanged {
            old_value,
            new_value,
            dependent_count,
            ..
        } => (
            format!(
                "`{}` → `{}`",
                format_compact_val(old_value),
                format_compact_val(new_value)
            ),
            format!("{dependent_count} dependent(s)"),
        ),
        TokenChangeKind::Deprecated {
            reason,
            dependent_count,
        } => {
            let note = reason.as_deref().map_or_else(
                || "Deprecated".to_owned(),
                |r| format!("Deprecated: {}", md_cell(r)),
            );
            (note, format!("{dependent_count} dependent(s)"))
        }
        TokenChangeKind::Undeprecated => ("Undeprecated".to_owned(), "0".to_owned()),
    }
}

fn format_compact_val(val: &Value) -> String {
    if let Some(obj) = val.as_object() {
        if let Some(hex) = obj.get("hex").and_then(Value::as_str) {
            return md_code(hex);
        }
        if let (Some(v), Some(u)) = (
            obj.get("value").and_then(Value::as_f64),
            obj.get("unit").and_then(Value::as_str),
        ) {
            return md_code(&format!("{v}{u}"));
        }
    }
    let raw = match val {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    };
    let truncated = if raw.len() > 48 {
        format!("{}…", &raw[..48])
    } else {
        raw
    };
    md_code(&truncated)
}

fn md_code(s: &str) -> String {
    s.replace(['`', '\n', '\r', '|'], " ")
}

fn md_cell(s: &str) -> String {
    s.replace('|', "\\|").replace(['\n', '\r'], " ")
}
