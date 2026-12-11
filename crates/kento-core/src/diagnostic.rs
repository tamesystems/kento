use serde::{Deserialize, Serialize};
use std::fmt;
use std::path::PathBuf;

/// Diagnostic severity level.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Error,
    Warning,
    Info,
}

impl fmt::Display for Severity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Error => f.write_str("error"),
            Self::Warning => f.write_str("warning"),
            Self::Info => f.write_str("info"),
        }
    }
}

/// Machine-readable diagnostic code covering DTCG Format (K0xx), Alias/Graph (K1xx),
/// Type/Color Validation (K2xx), and Resolver Module (K3xx).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DiagnosticCode {
    InvalidJson,
    InvalidPath,
    UnknownType,
    MissingType,
    DuplicateToken,
    InvalidExtends,
    CircularExtends,
    UnresolvedAlias,
    CircularAlias,
    InvalidColor,
    InvalidValue,
    InvalidResolver,
    UnsupportedResolverVersion,
    UnknownModifierContext,
    MissingModifierContext,
    UnresolvedRef,
    CircularRef,
    DeprecatedReference,
    UnusedToken,
    LowContrast,
    PolicyViolation,
    PluginRule,
}

impl fmt::Display for DiagnosticCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let code = match self {
            Self::InvalidJson => "K001",
            Self::InvalidPath => "K002",
            Self::UnknownType => "K003",
            Self::MissingType => "K004",
            Self::DuplicateToken => "K005",
            Self::InvalidExtends => "K006",
            Self::CircularExtends => "K007",
            Self::UnresolvedAlias => "K101",
            Self::CircularAlias => "K102",
            Self::InvalidColor => "K201",
            Self::InvalidValue => "K202",
            Self::InvalidResolver => "K301",
            Self::UnsupportedResolverVersion => "K302",
            Self::UnknownModifierContext => "K303",
            Self::MissingModifierContext => "K304",
            Self::UnresolvedRef => "K305",
            Self::CircularRef => "K306",
            Self::DeprecatedReference => "K401",
            Self::UnusedToken => "K402",
            Self::LowContrast => "K403",
            Self::PolicyViolation => "K404",
            Self::PluginRule => "K500",
        };
        f.write_str(code)
    }
}

/// 1-based source location span within a design token JSON document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceSpan {
    pub line: usize,
    pub column: usize,
    pub end_line: usize,
    pub end_column: usize,
}

impl SourceSpan {
    #[must_use]
    pub const fn point(line: usize, column: usize) -> Self {
        Self {
            line,
            column,
            end_line: line,
            end_column: column,
        }
    }
}

/// Structured diagnostic emitted during parsing, resolution, or validation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnostic {
    pub severity: Severity,
    pub code: DiagnosticCode,
    pub message: String,
    pub token_path: Option<String>,
    pub source: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub span: Option<SourceSpan>,
}

impl Diagnostic {
    #[must_use]
    pub fn error(code: DiagnosticCode, message: impl Into<String>) -> Self {
        Self {
            severity: Severity::Error,
            code,
            message: message.into(),
            token_path: None,
            source: None,
            span: None,
        }
    }

    #[must_use]
    pub fn warning(code: DiagnosticCode, message: impl Into<String>) -> Self {
        Self {
            severity: Severity::Warning,
            code,
            message: message.into(),
            token_path: None,
            source: None,
            span: None,
        }
    }

    #[must_use]
    pub fn with_token_path(mut self, path: impl Into<String>) -> Self {
        self.token_path = Some(path.into());
        self
    }

    #[must_use]
    pub fn with_source(mut self, source: impl Into<PathBuf>) -> Self {
        self.source = Some(source.into());
        self
    }

    #[must_use]
    pub const fn with_span(mut self, span: SourceSpan) -> Self {
        self.span = Some(span);
        self
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}[{}]: {}", self.severity, self.code, self.message)?;
        if let Some(path) = &self.token_path {
            write!(f, " (token: {path})")?;
        }
        match (&self.source, self.span) {
            (Some(src), Some(sp)) => {
                write!(f, " [{}:{}:{}]", src.display(), sp.line, sp.column)?;
            }
            (Some(src), None) => {
                write!(f, " [{}]", src.display())?;
            }
            (None, Some(sp)) => {
                write!(f, " [{}:{}]", sp.line, sp.column)?;
            }
            (None, None) => {}
        }
        Ok(())
    }
}
