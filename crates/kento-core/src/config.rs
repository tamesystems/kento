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
    #[serde(default)]
    pub tests: TestsConfig,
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
    /// Optional expected lowercase hex SHA-256 checksum for external `.wasm` plugins.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    /// Optional CSS cascade layer for the CSS and Tailwind targets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layer: Option<String>,
    /// Root font size used to convert rem values for native and Figma targets.
    #[serde(default = "default_rem_base")]
    pub rem_base: f64,
}

const fn default_rem_base() -> f64 {
    16.0
}

/// `[validation]` section of `kento.toml`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ValidationConfig {
    #[serde(default)]
    pub strict: bool,
    /// Optional paths to external `.wasm` validator plugins executed by `kento lint`.
    #[serde(default)]
    pub plugins: Vec<PathBuf>,
    /// Optional map of validator plugin path -> expected SHA-256 hex digest.
    #[serde(default)]
    pub checksums: BTreeMap<String, String>,
}

/// `[tests]` section of `kento.toml` for declarative `kento test` assertions.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TestsConfig {
    /// When true, verifies every modifier context resolves with zero errors and full token parity.
    #[serde(default = "default_true")]
    pub all_contexts: bool,
    /// When true, fails `kento test` if any non-deprecated token references a deprecated token.
    #[serde(default)]
    pub no_deprecated_refs: bool,
    /// WCAG 2.1 contrast ratio assertions between foreground and background color tokens.
    #[serde(default)]
    pub contrast: Vec<ContrastAssertion>,
    /// Required token contract assertions (existence, `$type`, non-deprecated).
    #[serde(default)]
    pub require: Vec<TokenAssertion>,
}

impl Default for TestsConfig {
    fn default() -> Self {
        Self {
            all_contexts: true,
            no_deprecated_refs: false,
            contrast: Vec::new(),
            require: Vec::new(),
        }
    }
}

const fn default_true() -> bool {
    true
}

/// A WCAG 2.1 contrast assertion between two color tokens.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContrastAssertion {
    #[serde(default)]
    pub name: Option<String>,
    pub foreground: String,
    pub background: String,
    pub min_ratio: f64,
    /// Optional `key=value` context filters (empty = check across every evaluated context).
    #[serde(default)]
    pub contexts: Vec<String>,
}

/// A required token contract assertion.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TokenAssertion {
    #[serde(default)]
    pub name: Option<String>,
    pub path: String,
    #[serde(default, rename = "type")]
    pub token_type: Option<String>,
    #[serde(default)]
    pub not_deprecated: bool,
}
