use crate::token::{GroupMetadata, TokenNode, TokenPath, TokenValue, extract_refs_from_value};
use std::collections::{BTreeMap, BTreeSet};

/// A typed, queryable dependency graph of DTCG design tokens and groups.
#[derive(Debug, Default, Clone)]
pub struct TokenGraph {
    tokens: BTreeMap<TokenPath, TokenNode>,
    groups: BTreeMap<TokenPath, GroupMetadata>,
    /// Forward edges: token -> all tokens it references (top-level or composite sub-properties).
    dependencies: BTreeMap<TokenPath, BTreeSet<TokenPath>>,
    /// Reverse edges: token -> tokens that depend on it.
    dependents: BTreeMap<TokenPath, BTreeSet<TokenPath>>,
}

impl TokenGraph {
    /// Creates an empty token graph.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Records metadata for a token group.
    pub fn insert_group(&mut self, path: TokenPath, meta: GroupMetadata) {
        self.groups.insert(path, meta);
    }

    /// Looks up group metadata by path.
    #[must_use]
    pub fn get_group(&self, path: &TokenPath) -> Option<&GroupMetadata> {
        self.groups.get(path)
    }

    /// Inserts or replaces a token node and updates dependency edges (including nested composite refs).
    pub fn insert(&mut self, node: TokenNode) -> Option<TokenNode> {
        let path = node.path.clone();

        // Remove stale dependency edges if replacing an existing node.
        if let Some(prev_deps) = self.dependencies.remove(&path) {
            for dep in prev_deps {
                if let Some(rev) = self.dependents.get_mut(&dep) {
                    rev.remove(&path);
                }
            }
        }

        let mut refs = Vec::new();
        match &node.value {
            TokenValue::Alias(target) => refs.push(target.clone()),
            TokenValue::Raw(raw) => extract_refs_from_value(raw, &mut refs),
        }

        for target in refs {
            self.dependencies
                .entry(path.clone())
                .or_default()
                .insert(target.clone());
            self.dependents
                .entry(target)
                .or_default()
                .insert(path.clone());
        }

        self.tokens.insert(path, node)
    }

    /// Returns the number of tokens in the graph.
    #[must_use]
    pub fn len(&self) -> usize {
        self.tokens.len()
    }

    /// Returns `true` if the graph contains no tokens.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.tokens.is_empty()
    }

    /// Looks up a token by its path.
    #[must_use]
    pub fn get(&self, path: &TokenPath) -> Option<&TokenNode> {
        self.tokens.get(path)
    }

    /// Attach missing source locations without replacing nodes or rebuilding edges.
    pub fn attach_spans(&mut self, spans: &BTreeMap<String, crate::SourceSpan>) {
        for (path, node) in &mut self.tokens {
            if node.span.is_none() {
                node.span = spans.get(path.as_str()).copied();
            }
        }
    }

    /// Iterates over all tokens in deterministic path order.
    pub fn iter(&self) -> impl Iterator<Item = (&TokenPath, &TokenNode)> {
        self.tokens.iter()
    }

    /// Returns the direct alias dependencies of `path`.
    #[must_use]
    pub fn dependencies_of(&self, path: &TokenPath) -> Option<&BTreeSet<TokenPath>> {
        self.dependencies.get(path)
    }

    /// Returns the direct dependents of `path` (tokens referencing `path`).
    #[must_use]
    pub fn dependents_of(&self, path: &TokenPath) -> Option<&BTreeSet<TokenPath>> {
        self.dependents.get(path)
    }

    /// Computes all transitive dependents of `path` (impact analysis).
    #[must_use]
    pub fn transitive_dependents(&self, path: &TokenPath) -> BTreeSet<TokenPath> {
        let mut visited = BTreeSet::new();
        let mut stack = vec![path.clone()];

        while let Some(current) = stack.pop() {
            if let Some(direct) = self.dependents.get(&current) {
                for dep in direct {
                    if visited.insert(dep.clone()) {
                        stack.push(dep.clone());
                    }
                }
            }
        }

        visited
    }
}
