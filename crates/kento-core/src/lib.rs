//! Canonical design token model, typed DTCG 2025.10 values, dependency graph,
//! diagnostics, and project configuration.

pub mod config;
pub mod diagnostic;
pub mod graph;
pub mod role;
pub mod token;
pub mod typed;

pub use config::{
    AuditConfig, Config, ContrastAssertion, LintRulesConfig, NamingCase, ProjectConfig,
    TargetConfig, TestsConfig, TokenAssertion, ValidationConfig,
};
pub use diagnostic::{Diagnostic, DiagnosticCode, Severity, SourceSpan};
pub use graph::TokenGraph;
pub use role::{RoleSource, TokenRole};
pub use token::{
    GroupMetadata, TokenDeprecation, TokenNode, TokenPath, TokenPathError, TokenRef, TokenType,
    TokenValue, extract_refs_from_value,
};
pub use typed::{
    BorderValue, DimensionUnit, DimensionValue, DurationUnit, DurationValue, FontFamilyValue,
    FontWeightKeyword, FontWeightValue, GradientStop, LineCap, ShadowLayer, StrokeStyleKeyword,
    StrokeStyleValue, TransitionValue, TypedValue, TypographyValue,
};
