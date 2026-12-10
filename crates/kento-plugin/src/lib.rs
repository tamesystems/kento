//! Plugin contracts for target generators, custom validators, and the `kento_plugin_v1`
//! portable WebAssembly plugin wire protocol.

use kento_core::{Diagnostic, TargetConfig, TokenGraph, TokenPath};
use kento_resolver::ResolvedToken;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use thiserror::Error;

/// Current Kento external WASM plugin ABI version (`kento_abi_version() -> i32`).
pub const PLUGIN_ABI_VERSION: i32 = 1;

/// Error returned by a target generator or external WASM plugin.
#[derive(Debug, Error)]
pub enum PluginError {
    #[error("plugin '{plugin}' failed: {message}")]
    Generation { plugin: String, message: String },
    #[error("plugin '{plugin}' exceeded execution fuel limit ({limit} instructions)")]
    FuelExhausted { plugin: String, limit: u64 },
    #[error("plugin '{plugin}' violated ABI contract: {message}")]
    AbiViolation { plugin: String, message: String },
    #[error("plugin '{plugin}' SHA-256 mismatch: expected {expected}, got {actual}")]
    ChecksumMismatch {
        plugin: String,
        expected: String,
        actual: String,
    },
}

/// An artifact produced by a [`Generator`] plugin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GeneratedFile {
    pub path: PathBuf,
    pub contents: String,
}

/// Read-only compilation context passed to generators.
pub struct GenerateContext<'a> {
    pub graph: &'a TokenGraph,
    pub resolved: &'a BTreeMap<TokenPath, ResolvedToken>,
    pub target: &'a TargetConfig,
}

/// Contract implemented by all Kento target generators (built-in or WASM-hosted).
pub trait Generator {
    /// Unique identifier matching `plugin = "<name>"` in `kento.toml`.
    fn name(&self) -> &'static str;

    /// Generates one or more output artifacts from the resolved token graph.
    fn generate(&self, ctx: &GenerateContext<'_>) -> Result<Vec<GeneratedFile>, PluginError>;
}

/// Contract implemented by custom design-system policy or accessibility validators.
pub trait Validator {
    fn name(&self) -> &'static str;
    fn validate(
        &self,
        graph: &TokenGraph,
        resolved: &BTreeMap<TokenPath, ResolvedToken>,
    ) -> Vec<Diagnostic>;
}

/// JSON request payload passed into a WASM plugin's `kento_generate(ptr, len) -> i64`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginGenerateRequest {
    pub abi_version: i32,
    pub target: TargetConfig,
    pub tokens: BTreeMap<TokenPath, ResolvedToken>,
    /// Direct alias edges (`token -> referenced tokens`).
    pub dependencies: BTreeMap<TokenPath, Vec<TokenPath>>,
}

/// JSON response payload returned by a WASM plugin's `kento_generate`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PluginGenerateResponse {
    #[serde(default)]
    pub files: Vec<GeneratedFile>,
    #[serde(default)]
    pub error: Option<String>,
}

/// JSON request payload passed into a WASM plugin's `kento_validate(ptr, len) -> i64`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginValidateRequest {
    pub abi_version: i32,
    pub tokens: BTreeMap<TokenPath, ResolvedToken>,
    pub dependencies: BTreeMap<TokenPath, Vec<TokenPath>>,
}

/// JSON response payload returned by a WASM plugin's `kento_validate`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PluginValidateResponse {
    #[serde(default)]
    pub diagnostics: Vec<Diagnostic>,
    #[serde(default)]
    pub error: Option<String>,
}

/// Packs a `(ptr, len)` 32-bit pair into the `i64` return convention used by `kento_plugin_v1`.
#[must_use]
pub const fn pack_ptr_len(ptr: u32, len: u32) -> i64 {
    #[allow(clippy::cast_possible_wrap)]
    let packed = ((ptr as u64) << 32) | (len as u64);
    #[allow(clippy::cast_possible_wrap)]
    {
        packed as i64
    }
}

/// Unpacks a `kento_plugin_v1` `i64` return value into `(ptr, len)`.
#[must_use]
pub const fn unpack_ptr_len(packed: i64) -> (u32, u32) {
    #[allow(clippy::cast_sign_loss)]
    let bits = packed as u64;
    #[allow(clippy::cast_possible_truncation)]
    let ptr = (bits >> 32) as u32;
    #[allow(clippy::cast_possible_truncation)]
    let len = bits as u32;
    (ptr, len)
}
