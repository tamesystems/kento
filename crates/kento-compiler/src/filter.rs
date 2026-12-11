//! Target token filtering (`include`/`exclude` globs), prefixing/stripping, and group splitting.

use kento_core::{TargetConfig, TokenPath};
use kento_resolver::ResolvedToken;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Matches a token path against a simple glob pattern supporting `*` (any sequence of chars),
/// `**` (synonym for `*`), and `?` (any single char).
#[must_use]
pub fn glob_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let mut star_idx: Option<usize> = None;
    let mut match_idx = 0usize;

    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            while pi < p.len() && p[pi] == '*' {
                pi += 1;
            }
            star_idx = Some(pi);
            match_idx = ti;
        } else if let Some(si) = star_idx {
            pi = si;
            match_idx += 1;
            ti = match_idx;
        } else {
            return false;
        }
    }

    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }

    pi == p.len()
}

/// Returns true if `path` passes the target's `include` and `exclude` glob filters.
#[must_use]
pub fn matches_target_filters(path: &TokenPath, target: &TargetConfig) -> bool {
    let raw = path.as_str();
    let included = target.include.is_empty() || target.include.iter().any(|g| glob_match(g, raw));
    if !included {
        return false;
    }
    !target.exclude.iter().any(|g| glob_match(g, raw))
}

/// Filters a resolved token map according to `target.include` and `target.exclude`.
#[must_use]
pub fn filter_resolved(
    resolved: &BTreeMap<TokenPath, ResolvedToken>,
    target: &TargetConfig,
) -> BTreeMap<TokenPath, ResolvedToken> {
    if target.include.is_empty() && target.exclude.is_empty() {
        return resolved.clone();
    }
    resolved
        .iter()
        .filter(|(p, _)| matches_target_filters(p, target))
        .map(|(p, v)| (p.clone(), v.clone()))
        .collect()
}

/// Applies `strip_prefix` and `prefix` to a token path (after trimming `.$root`).
#[must_use]
pub fn transform_token_path_str(path: &TokenPath, target: &TargetConfig) -> String {
    let raw = path.as_str();
    let mut base = raw.strip_suffix(".$root").unwrap_or(raw).to_owned();

    if let Some(strip) = &target.strip_prefix {
        let norm = strip.trim_end_matches('.');
        if let Some(rest) = base.strip_prefix(norm).and_then(|r| r.strip_prefix('.')) {
            base = rest.to_owned();
        }
    }

    if let Some(prefix) = &target.prefix {
        let norm = prefix.trim_matches(['.', '-']);
        if !norm.is_empty() {
            return format!("{norm}.{base}");
        }
    }

    base
}

/// Splits a resolved token map by top-level path segment (e.g. `color`, `spacing`, `typography`).
#[must_use]
pub fn split_by_top_level_group(
    resolved: &BTreeMap<TokenPath, ResolvedToken>,
) -> BTreeMap<String, BTreeMap<TokenPath, ResolvedToken>> {
    let mut groups: BTreeMap<String, BTreeMap<TokenPath, ResolvedToken>> = BTreeMap::new();
    for (path, tok) in resolved {
        let group = path
            .as_str()
            .split('.')
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or("tokens")
            .to_owned();
        groups
            .entry(group)
            .or_default()
            .insert(path.clone(), tok.clone());
    }
    groups
}

/// Computes the per-group output file path when `split_by_group = true`.
///
/// If `output` has an extension (e.g. `dist/css/tokens.css`), writes `dist/css/<group>.css`.
/// If `output` is a directory path (e.g. `dist/css`), writes `dist/css/<group>.<fallback_ext>`.
#[must_use]
pub fn split_output_path(output: &Path, group: &str, fallback_ext: &str) -> PathBuf {
    let safe_group: String = group
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();

    if let Some(ext) = output.extension().and_then(|e| e.to_str()) {
        let dir = output.parent().unwrap_or_else(|| Path::new("."));
        dir.join(format!("{safe_group}.{ext}"))
    } else {
        output.join(format!("{safe_group}.{fallback_ext}"))
    }
}
