//! Deterministic content-hash watch engine for incremental rebuilds (`kento watch`).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// Changes detected between two consecutive watch snapshots.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WatchDiff {
    pub added: Vec<PathBuf>,
    pub modified: Vec<PathBuf>,
    pub removed: Vec<PathBuf>,
}

impl WatchDiff {
    #[must_use]
    pub fn has_changes(&self) -> bool {
        !self.added.is_empty() || !self.modified.is_empty() || !self.removed.is_empty()
    }

    #[must_use]
    pub fn total_changes(&self) -> usize {
        self.added.len() + self.modified.len() + self.removed.len()
    }
}

/// Pure, deterministic state machine tracking content-hash snapshots of watched files.
#[derive(Debug, Default, Clone)]
pub struct WatchEngine {
    initialized: bool,
    last_snapshot: BTreeMap<PathBuf, u64>,
    rebuild_count: u64,
}

impl WatchEngine {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of builds triggered so far.
    #[must_use]
    pub const fn rebuild_count(&self) -> u64 {
        self.rebuild_count
    }

    /// Compares `current` file hashes against the previous snapshot, returning the exact
    /// set of added, modified, and removed paths.
    pub fn step(&mut self, current: BTreeMap<PathBuf, u64>) -> WatchDiff {
        if !self.initialized {
            let added: Vec<PathBuf> = current.keys().cloned().collect();
            self.last_snapshot = current;
            self.initialized = true;
            self.rebuild_count += 1;
            return WatchDiff {
                added,
                modified: Vec::new(),
                removed: Vec::new(),
            };
        }

        let mut all_paths: BTreeSet<&PathBuf> = BTreeSet::new();
        all_paths.extend(self.last_snapshot.keys());
        all_paths.extend(current.keys());

        let mut diff = WatchDiff::default();
        for path in all_paths {
            match (self.last_snapshot.get(path), current.get(path)) {
                (None, Some(_)) => diff.added.push(path.clone()),
                (Some(_), None) => diff.removed.push(path.clone()),
                (Some(prev), Some(next)) if prev != next => diff.modified.push(path.clone()),
                _ => {}
            }
        }

        if diff.has_changes() {
            self.rebuild_count += 1;
            self.last_snapshot = current;
        }

        diff
    }
}

/// Deterministic 64-bit FNV-1a hash of arbitrary bytes.
#[must_use]
pub fn fnv1a_64(bytes: &[u8]) -> u64 {
    const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;
    let mut hash = OFFSET;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(PRIME);
    }
    hash
}

/// Reads each existing path in `paths` and returns a deterministic `PathBuf -> FNV-1a hash` map.
#[must_use]
pub fn snapshot_files(paths: &[PathBuf]) -> BTreeMap<PathBuf, u64> {
    let mut map = BTreeMap::new();
    for path in paths {
        if let Ok(bytes) = std::fs::read(path) {
            map.insert(path.clone(), fnv1a_64(&bytes));
        }
    }
    map
}

/// Collects the manifest path (if present) plus all resolver/token JSON paths belonging to a project.
#[must_use]
pub fn collect_watch_paths(manifest: &Path) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if manifest.is_file() {
        paths.push(manifest.to_path_buf());
    }
    if let Ok((config, base_dir)) = kento_core::Config::load_from_target(manifest) {
        let maybe_toml = base_dir.join("kento.toml");
        if maybe_toml.is_file() && !paths.contains(&maybe_toml) {
            paths.push(maybe_toml);
        }
        for file in crate::discover_project_json_files(&config, &base_dir) {
            if !paths.contains(&file) {
                paths.push(file);
            }
        }
    }
    paths
}
