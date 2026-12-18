//! Built-in CI drift gate (`kento build --check` and `checkBuild`).
//!
//! Compares freshly generated target outputs against existing files on disk (or in a virtual
//! file map) without mutating anything, reporting stale or missing outputs clearly.

use kento_plugin::GeneratedFile;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Drift classification for a single generated output file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DriftStatus {
    UpToDate,
    Stale,
    Missing,
}

/// Per-file drift report produced by [`check_outputs_on_disk`] or [`check_outputs_in_memory`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileDrift {
    pub path: PathBuf,
    pub status: DriftStatus,
    pub expected_bytes: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub actual_bytes: Option<usize>,
}

/// Aggregated CI drift check report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildCheckReport {
    pub ok: bool,
    pub checked: usize,
    pub up_to_date: usize,
    pub stale: usize,
    pub missing: usize,
    pub files: Vec<FileDrift>,
}

impl BuildCheckReport {
    /// Returns all files that are either stale or missing.
    pub fn drifted_files(&self) -> impl Iterator<Item = &FileDrift> {
        self.files
            .iter()
            .filter(|f| f.status != DriftStatus::UpToDate)
    }
}

/// Compares generated artifacts against existing files on disk without writing or mutating files.
#[must_use]
pub fn check_outputs_on_disk(generated: &[GeneratedFile]) -> BuildCheckReport {
    let mut files = Vec::with_capacity(generated.len());
    let mut up_to_date = 0usize;
    let mut stale = 0usize;
    let mut missing = 0usize;

    for file in generated {
        let expected_bytes = file.contents.len();
        // Only a regular file is read: opening a FIFO blocks until a writer appears, and a
        // directory or device can never match. Such an output is stale, not missing.
        let kind = std::fs::metadata(&file.path).map(|meta| meta.is_file());
        let (status, actual_bytes) = if matches!(kind, Ok(false)) {
            stale += 1;
            (DriftStatus::Stale, None)
        } else if kind.is_ok() {
            match std::fs::read_to_string(&file.path) {
                Ok(existing) if existing == file.contents => {
                    up_to_date += 1;
                    (DriftStatus::UpToDate, Some(existing.len()))
                }
                Ok(existing) => {
                    stale += 1;
                    (DriftStatus::Stale, Some(existing.len()))
                }
                Err(_) => {
                    stale += 1;
                    (DriftStatus::Stale, None)
                }
            }
        } else {
            missing += 1;
            (DriftStatus::Missing, None)
        };
        files.push(FileDrift {
            path: file.path.clone(),
            status,
            expected_bytes,
            actual_bytes,
        });
    }

    BuildCheckReport {
        ok: stale == 0 && missing == 0,
        checked: files.len(),
        up_to_date,
        stale,
        missing,
        files,
    }
}

/// Compares generated artifacts against an in-memory map of existing outputs (`path -> contents`).
#[must_use]
pub fn check_outputs_in_memory(
    generated: &[GeneratedFile],
    existing_files: &BTreeMap<String, String>,
) -> BuildCheckReport {
    let mut files = Vec::with_capacity(generated.len());
    let mut up_to_date = 0usize;
    let mut stale = 0usize;
    let mut missing = 0usize;

    for file in generated {
        let key = normalize_path_key(&file.path.to_string_lossy());
        let expected_bytes = file.contents.len();
        let found = existing_files
            .get(&key)
            .or_else(|| existing_files.get(&file.path.to_string_lossy().into_owned()));

        let (status, actual_bytes) = match found {
            None => {
                missing += 1;
                (DriftStatus::Missing, None)
            }
            Some(existing) if existing == &file.contents => {
                up_to_date += 1;
                (DriftStatus::UpToDate, Some(existing.len()))
            }
            Some(existing) => {
                stale += 1;
                (DriftStatus::Stale, Some(existing.len()))
            }
        };

        files.push(FileDrift {
            path: file.path.clone(),
            status,
            expected_bytes,
            actual_bytes,
        });
    }

    BuildCheckReport {
        ok: stale == 0 && missing == 0,
        checked: files.len(),
        up_to_date,
        stale,
        missing,
        files,
    }
}

fn normalize_path_key(raw: &str) -> String {
    raw.trim_start_matches("./").replace('\\', "/")
}
