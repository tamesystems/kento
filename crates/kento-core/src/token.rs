use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;
use thiserror::Error;

/// Error returned when parsing or validating a [`TokenPath`].
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum TokenPathError {
    #[error("token path cannot be empty")]
    Empty,
    #[error("token path segment cannot be empty in '{0}'")]
    EmptySegment(String),
    #[error("token path segment '{0}' cannot start with '$' (only terminal '$root' is allowed)")]
    ReservedPrefix(String),
    #[error("token path segment '{0}' contains forbidden character '{1}'")]
    ForbiddenChar(String, char),
}

/// A validated dot-separated design token path (e.g. `color.button.primary.background`
/// or `color.accent.$root`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TokenPath(String);

impl TokenPath {
    /// Creates a validated `TokenPath` from a dot-separated string.
    ///
    /// Per DTCG 2025.10, `$root` is permitted as a terminal token segment inside a group;
    /// all other `$`-prefixed segments and `{` / `}` characters are forbidden.
    pub fn parse(raw: impl AsRef<str>) -> Result<Self, TokenPathError> {
        let s = raw.as_ref();
        if s.is_empty() {
            return Err(TokenPathError::Empty);
        }
        let segments: Vec<&str> = s.split('.').collect();
        let last_idx = segments.len() - 1;
        for (idx, segment) in segments.iter().enumerate() {
            if segment.is_empty() {
                return Err(TokenPathError::EmptySegment(s.to_owned()));
            }
            if segment.starts_with('$') && !(idx == last_idx && *segment == "$root") {
                return Err(TokenPathError::ReservedPrefix((*segment).to_owned()));
            }
            for ch in ['{', '}'] {
                if segment.contains(ch) {
                    return Err(TokenPathError::ForbiddenChar((*segment).to_owned(), ch));
                }
            }
        }
        Ok(Self(s.to_owned()))
    }

    /// Parses a `#/a/b/c` RFC 6901 JSON Pointer into a `TokenPath`.
    /// Strips a trailing `/$value` if present.
    pub fn from_json_pointer(pointer: &str) -> Result<Self, TokenPathError> {
        let trimmed = pointer.strip_prefix("#/").unwrap_or(pointer);
        if trimmed.is_empty() {
            return Err(TokenPathError::Empty);
        }
        let mut parts: Vec<String> = trimmed
            .split('/')
            .map(|seg| seg.replace("~1", "/").replace("~0", "~"))
            .collect();
        if parts.last().is_some_and(|last| last == "$value") {
            parts.pop();
        }
        Self::parse(parts.join("."))
    }

    /// Joins a parent path and child segment into a validated `TokenPath`.
    pub fn join(&self, segment: &str) -> Result<Self, TokenPathError> {
        Self::parse(format!("{}.{segment}", self.0))
    }

    /// Returns the dot-separated path string.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Returns `true` if this path targets a group's `$root` token.
    #[must_use]
    pub fn is_root_token(&self) -> bool {
        self.0 == "$root" || self.0.ends_with(".$root")
    }

    /// Returns an iterator over path segments.
    pub fn segments(&self) -> impl Iterator<Item = &str> {
        self.0.split('.')
    }

    /// Returns an RFC 6901 JSON Pointer (`#/seg1/seg2`).
    #[must_use]
    pub fn to_json_pointer(&self) -> String {
        let mut out = String::from("#");
        for seg in self.segments() {
            out.push('/');
            out.push_str(&seg.replace('~', "~0").replace('/', "~1"));
        }
        out
    }
}

impl fmt::Display for TokenPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// DTCG 2025.10 standard token types.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TokenType {
    Color,
    Dimension,
    FontFamily,
    FontWeight,
    Duration,
    CubicBezier,
    Number,
    StrokeStyle,
    Border,
    Transition,
    Shadow,
    Gradient,
    Typography,
}

impl TokenType {
    /// Parses a DTCG `$type` string.
    #[must_use]
    pub fn from_dtcg_str(value: &str) -> Option<Self> {
        match value {
            "color" => Some(Self::Color),
            "dimension" => Some(Self::Dimension),
            "fontFamily" => Some(Self::FontFamily),
            "fontWeight" => Some(Self::FontWeight),
            "duration" => Some(Self::Duration),
            "cubicBezier" => Some(Self::CubicBezier),
            "number" => Some(Self::Number),
            "strokeStyle" => Some(Self::StrokeStyle),
            "border" => Some(Self::Border),
            "transition" => Some(Self::Transition),
            "shadow" => Some(Self::Shadow),
            "gradient" => Some(Self::Gradient),
            "typography" => Some(Self::Typography),
            _ => None,
        }
    }

    /// Returns the canonical DTCG `$type` name.
    #[must_use]
    pub const fn as_dtcg_str(&self) -> &'static str {
        match self {
            Self::Color => "color",
            Self::Dimension => "dimension",
            Self::FontFamily => "fontFamily",
            Self::FontWeight => "fontWeight",
            Self::Duration => "duration",
            Self::CubicBezier => "cubicBezier",
            Self::Number => "number",
            Self::StrokeStyle => "strokeStyle",
            Self::Border => "border",
            Self::Transition => "transition",
            Self::Shadow => "shadow",
            Self::Gradient => "gradient",
            Self::Typography => "typography",
        }
    }
}

impl fmt::Display for TokenType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_dtcg_str())
    }
}

/// A parsed reference to another token (either `{a.b.c}` or `{ "$ref": "#/a/b/c" }`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum TokenRef {
    Curly(TokenPath),
    JsonPointer(TokenPath),
}

impl TokenRef {
    #[must_use]
    pub const fn target(&self) -> &TokenPath {
        match self {
            Self::Curly(p) | Self::JsonPointer(p) => p,
        }
    }
}

/// A token's `$value`, either a top-level alias reference or a raw JSON value
/// (which may itself contain nested sub-property aliases in composite tokens).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum TokenValue {
    Alias(TokenPath),
    Raw(Value),
}

impl TokenValue {
    /// Returns the target path if the entire `$value` is a single alias reference.
    #[must_use]
    pub const fn as_alias(&self) -> Option<&TokenPath> {
        match self {
            Self::Alias(path) => Some(path),
            Self::Raw(_) => None,
        }
    }
}

/// Attempts to parse a JSON value as a single token reference (`"{a.b}"` or `{"$ref": "#/a/b"}`).
#[must_use]
pub fn parse_inline_ref(val: &Value) -> Option<Result<TokenRef, TokenPathError>> {
    if let Some(s) = val.as_str()
        && s.starts_with('{')
        && s.ends_with('}')
        && s.len() > 2
    {
        let inner = &s[1..s.len() - 1];
        return Some(TokenPath::parse(inner).map(TokenRef::Curly));
    }

    if let Some(obj) = val.as_object()
        && obj.len() == 1
        && let Some(ref_str) = obj.get("$ref").and_then(Value::as_str)
        && ref_str.starts_with("#/")
    {
        return Some(TokenPath::from_json_pointer(ref_str).map(TokenRef::JsonPointer));
    }

    None
}

/// Recursively collects all token alias targets referenced inside a JSON value
/// (supporting both top-level aliases and composite sub-property aliases).
pub fn extract_refs_from_value(val: &Value, out: &mut Vec<TokenPath>) {
    if let Some(Ok(r)) = parse_inline_ref(val) {
        out.push(r.target().clone());
        return;
    }

    match val {
        Value::Array(items) => {
            for item in items {
                extract_refs_from_value(item, out);
            }
        }
        Value::Object(map) => {
            for v in map.values() {
                extract_refs_from_value(v, out);
            }
        }
        _ => {}
    }
}

/// Optional deprecation metadata (`$deprecated`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum TokenDeprecation {
    Flag(bool),
    Reason(String),
}

/// Metadata recorded on a DTCG token group.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GroupMetadata {
    pub token_type: Option<TokenType>,
    pub description: Option<String>,
    pub deprecated: Option<TokenDeprecation>,
    pub extends: Option<String>,
    pub extensions: BTreeMap<String, Value>,
}

/// A single design token node inside a [`crate::TokenGraph`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TokenNode {
    pub path: TokenPath,
    pub token_type: Option<TokenType>,
    /// Non-standard `$type` string declared on the token or inherited from a parent group
    /// (e.g. `"string"` or `"custom-string"`), preserved so the resolver does not emit
    /// a duplicate `MissingType` diagnostic alongside `UnknownType`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_type: Option<String>,
    pub value: TokenValue,
    pub description: Option<String>,
    pub deprecated: Option<TokenDeprecation>,
    pub extensions: BTreeMap<String, Value>,
    pub source: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub span: Option<crate::SourceSpan>,
}
