//! Semantic diff and `SemVer` breaking-change analysis between two resolved token graphs.

use kento_core::{TokenDeprecation, TokenGraph, TokenPath, TokenType};
use kento_resolver::ResolvedToken;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// Recommended semantic version bump derived from token changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SemVerBump {
    None,
    Patch,
    Minor,
    Major,
}

impl fmt::Display for SemVerBump {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            Self::None => "none",
            Self::Patch => "patch",
            Self::Minor => "minor",
            Self::Major => "major",
        };
        f.write_str(s)
    }
}

/// Classification of a single token change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChangeSeverity {
    Breaking,
    Additive,
    Patch,
}

/// Detailed description of how a token changed between two versions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum TokenChangeKind {
    Added {
        token_type: Option<TokenType>,
        value: Value,
    },
    Removed {
        token_type: Option<TokenType>,
        value: Value,
        dependent_count: usize,
        dependents: Vec<TokenPath>,
    },
    TypeChanged {
        old_type: Option<TokenType>,
        new_type: Option<TokenType>,
        dependent_count: usize,
        dependents: Vec<TokenPath>,
    },
    ValueChanged {
        token_type: Option<TokenType>,
        old_value: Value,
        new_value: Value,
        dependent_count: usize,
    },
    Deprecated {
        reason: Option<String>,
        dependent_count: usize,
    },
    Undeprecated,
}

/// A single diff entry for a token path.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TokenChange {
    pub path: TokenPath,
    pub severity: ChangeSeverity,
    pub kind: TokenChangeKind,
}

/// Aggregate counts for a [`SemanticDiff`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffSummary {
    pub breaking: usize,
    pub added: usize,
    pub modified: usize,
    pub removed: usize,
    pub deprecated: usize,
}

/// Complete semantic diff report comparing an older design token snapshot against a newer one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SemanticDiff {
    pub suggested_bump: SemVerBump,
    pub summary: DiffSummary,
    pub changes: Vec<TokenChange>,
}

impl SemanticDiff {
    /// Returns `true` if any breaking change was detected.
    #[must_use]
    pub const fn has_breaking(&self) -> bool {
        self.summary.breaking > 0
    }

    /// Returns `true` if no semantic differences were detected.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.changes.is_empty()
    }
}

fn is_deprecated(dep: Option<&TokenDeprecation>) -> bool {
    match dep {
        Some(TokenDeprecation::Flag(b)) => *b,
        Some(TokenDeprecation::Reason(_)) => true,
        None => false,
    }
}

fn deprecation_reason(dep: Option<&TokenDeprecation>) -> Option<String> {
    match dep {
        Some(TokenDeprecation::Reason(msg)) => Some(msg.clone()),
        _ => None,
    }
}

/// Computes a semantic diff between `old_resolved` (with `old_graph` for blast-radius impact
/// analysis) and `new_resolved`.
#[must_use]
pub fn diff_snapshots(
    old_graph: &TokenGraph,
    old_resolved: &BTreeMap<TokenPath, ResolvedToken>,
    new_resolved: &BTreeMap<TokenPath, ResolvedToken>,
) -> SemanticDiff {
    let mut all_paths: BTreeSet<&TokenPath> = BTreeSet::new();
    all_paths.extend(old_resolved.keys());
    all_paths.extend(new_resolved.keys());

    let mut changes = Vec::new();
    let mut summary = DiffSummary::default();
    let mut bump = SemVerBump::None;

    for path in all_paths {
        match (old_resolved.get(path), new_resolved.get(path)) {
            (None, Some(new_tok)) => {
                summary.added += 1;
                bump = bump.max(SemVerBump::Minor);
                changes.push(TokenChange {
                    path: path.clone(),
                    severity: ChangeSeverity::Additive,
                    kind: TokenChangeKind::Added {
                        token_type: new_tok.token_type,
                        value: new_tok.value.clone(),
                    },
                });
            }
            (Some(old_tok), None) => {
                let dependents: Vec<TokenPath> =
                    old_graph.transitive_dependents(path).into_iter().collect();
                summary.removed += 1;
                summary.breaking += 1;
                bump = bump.max(SemVerBump::Major);
                changes.push(TokenChange {
                    path: path.clone(),
                    severity: ChangeSeverity::Breaking,
                    kind: TokenChangeKind::Removed {
                        token_type: old_tok.token_type,
                        value: old_tok.value.clone(),
                        dependent_count: dependents.len(),
                        dependents,
                    },
                });
            }
            (Some(old_tok), Some(new_tok)) => {
                diff_existing_token(
                    path,
                    old_graph,
                    old_tok,
                    new_tok,
                    &mut summary,
                    &mut bump,
                    &mut changes,
                );
            }
            (None, None) => {}
        }
    }

    SemanticDiff {
        suggested_bump: bump,
        summary,
        changes,
    }
}

fn diff_existing_token(
    path: &TokenPath,
    old_graph: &TokenGraph,
    old_tok: &ResolvedToken,
    new_tok: &ResolvedToken,
    summary: &mut DiffSummary,
    bump: &mut SemVerBump,
    changes: &mut Vec<TokenChange>,
) {
    let dependents: Vec<TokenPath> = old_graph.transitive_dependents(path).into_iter().collect();
    let dep_count = dependents.len();

    if old_tok.token_type != new_tok.token_type {
        summary.breaking += 1;
        summary.modified += 1;
        *bump = (*bump).max(SemVerBump::Major);
        changes.push(TokenChange {
            path: path.clone(),
            severity: ChangeSeverity::Breaking,
            kind: TokenChangeKind::TypeChanged {
                old_type: old_tok.token_type,
                new_type: new_tok.token_type,
                dependent_count: dep_count,
                dependents,
            },
        });
    } else if old_tok.value != new_tok.value {
        summary.modified += 1;
        *bump = (*bump).max(SemVerBump::Patch);
        changes.push(TokenChange {
            path: path.clone(),
            severity: ChangeSeverity::Patch,
            kind: TokenChangeKind::ValueChanged {
                token_type: new_tok.token_type,
                old_value: old_tok.value.clone(),
                new_value: new_tok.value.clone(),
                dependent_count: dep_count,
            },
        });
    }

    let was_dep = is_deprecated(old_tok.deprecated.as_ref());
    let now_dep = is_deprecated(new_tok.deprecated.as_ref());
    if !was_dep && now_dep {
        summary.deprecated += 1;
        *bump = (*bump).max(SemVerBump::Minor);
        changes.push(TokenChange {
            path: path.clone(),
            severity: ChangeSeverity::Additive,
            kind: TokenChangeKind::Deprecated {
                reason: deprecation_reason(new_tok.deprecated.as_ref()),
                dependent_count: dep_count,
            },
        });
    } else if was_dep && !now_dep {
        *bump = (*bump).max(SemVerBump::Patch);
        changes.push(TokenChange {
            path: path.clone(),
            severity: ChangeSeverity::Patch,
            kind: TokenChangeKind::Undeprecated,
        });
    }
}
