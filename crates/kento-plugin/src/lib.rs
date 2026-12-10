//! Plugin contracts for target generators and custom validators.
//!
//! These traits define the stable boundary that will later bridge native Rust plugins
//! and portable WASM plugins.

use kento_core::{Diagnostic, TargetConfig, TokenGraph};
use kento_resolver::ResolvedToken;
use std::collections::BTreeMap;
use std::path::PathBuf;
use thiserror::Error;

/// Error returned by a target generator plugin.
#[derive(Debug, Error)]
pub enum PluginError {
    #[error("plugin '{plugin}' failed: {message}")]
    Generation { plugin: String, message: String },
}

/// An artifact produced by a [`Generator`] plugin.
#[derive(Debug, Clone)]
pub struct GeneratedFile {
    pub path: PathBuf,
    pub contents: String,
}

/// Read-only compilation context passed to generators.
pub struct GenerateContext<'a> {
    pub graph: &'a TokenGraph,
    pub resolved: &'a BTreeMap<kento_core::TokenPath, ResolvedToken>,
    pub target: &'a TargetConfig,
}

/// Contract implemented by all Kento target generators (CSS, TypeScript, Swift, etc.).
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
        resolved: &BTreeMap<kento_core::TokenPath, ResolvedToken>,
    ) -> Vec<Diagnostic>;
}
