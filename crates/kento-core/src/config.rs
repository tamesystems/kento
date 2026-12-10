use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use thiserror::Error;

/// Error loading or parsing `kento.toml`.
#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("failed to read config file '{path}': {source}")]
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("failed to parse config file '{path}': {source}")]
    Parse {
        path: PathBuf,
        source: toml::de::Error,
    },
}

/// Top-level `kento.toml` project manifest.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    pub project: ProjectConfig,
    #[serde(default)]
    pub targets: BTreeMap<String, TargetConfig>,
    #[serde(default)]
    pub validation: ValidationConfig,
}

impl Config {
    /// Loads and parses a `kento.toml` file from disk.
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        let raw = std::fs::read_to_string(path).map_err(|source| ConfigError::Read {
            path: path.to_path_buf(),
            source,
        })?;
        toml::from_str(&raw).map_err(|source| ConfigError::Parse {
            path: path.to_path_buf(),
            source,
        })
    }
}

/// `[project]` section of `kento.toml`.
///
/// Supports either a DTCG 2025.10 Resolver document (`resolver = "system.resolver.json"`)
/// or direct token document paths (`sources = ["tokens/primitives.tokens.json"]`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectConfig {
    pub name: String,
    #[serde(default = "default_spec")]
    pub spec: String,
    #[serde(default)]
    pub resolver: Option<PathBuf>,
    #[serde(default)]
    pub sources: Vec<PathBuf>,
}

fn default_spec() -> String {
    "2025.10".to_owned()
}

/// `[targets.<name>]` section of `kento.toml`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TargetConfig {
    pub plugin: String,
    pub output: PathBuf,
    #[serde(default)]
    pub preserve_references: bool,
    /// When true and the project uses a DTCG 2025.10 resolver with modifiers,
    /// emits layered context overrides (e.g. `[data-theme="dark"]`) alongside defaults.
    #[serde(default)]
    pub contexts: bool,
}

/// `[validation]` section of `kento.toml`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ValidationConfig {
    #[serde(default)]
    pub strict: bool,
    /// Optional paths to external `.wasm` validator plugins executed by `kento lint`.
    #[serde(default)]
    pub plugins: Vec<PathBuf>,
}
