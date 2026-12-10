//! Ergonomic Rust SDK for authoring portable Kento WebAssembly plugins (`kento_plugin_v1`).
//!
//! # Generator Example
//! ```rust,ignore
//! use kento_plugin_sdk::{GenerateRequest, GeneratedFile, kento_generator};
//!
//! fn generate(req: GenerateRequest) -> Result<Vec<GeneratedFile>, String> {
//!     Ok(vec![GeneratedFile {
//!         path: req.target.output,
//!         contents: format!("/* {} tokens */\n", req.tokens.len()),
//!     }])
//! }
//!
//! kento_generator!(generate);
//! ```
//!
//! # Validator Example
//! ```rust,ignore
//! use kento_plugin_sdk::{Diagnostic, ValidateRequest, kento_validator};
//!
//! fn validate(req: ValidateRequest) -> Result<Vec<Diagnostic>, String> {
//!     let mut out = Vec::new();
//!     for path in req.tokens.keys() {
//!         if path.chars().any(char::is_uppercase) {
//!             out.push(Diagnostic::warning("token path should be lowercase").with_token_path(path));
//!         }
//!     }
//!     Ok(out)
//! }
//!
//! kento_validator!(validate);
//! ```

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// Current Kento WASM plugin ABI version.
pub const ABI_VERSION: i32 = 1;

/// Target configuration passed from `[targets.<name>]` in `kento.toml`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TargetConfig {
    pub plugin: String,
    pub output: String,
    #[serde(default)]
    pub preserve_references: bool,
    #[serde(default)]
    pub contexts: bool,
}

/// A resolved design token delivered to a Kento plugin.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TokenInfo {
    pub path: String,
    #[serde(default)]
    pub token_type: Option<String>,
    pub value: Value,
    #[serde(default)]
    pub typed: Option<Value>,
    #[serde(default)]
    pub alias_chain: Vec<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub deprecated: Option<Value>,
    #[serde(default)]
    pub source: Option<String>,
}

/// Request delivered to a `kento_generator!` entrypoint.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GenerateRequest {
    pub abi_version: i32,
    pub target: TargetConfig,
    pub tokens: BTreeMap<String, TokenInfo>,
    #[serde(default)]
    pub dependencies: BTreeMap<String, Vec<String>>,
}

/// Output artifact returned by a generator plugin.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GeneratedFile {
    pub path: String,
    pub contents: String,
}

/// Wire response serialized back to the Kento host by `kento_generator!`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GenerateResponse {
    #[serde(default)]
    pub files: Vec<GeneratedFile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Request delivered to a `kento_validator!` entrypoint.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ValidateRequest {
    pub abi_version: i32,
    pub tokens: BTreeMap<String, TokenInfo>,
    #[serde(default)]
    pub dependencies: BTreeMap<String, Vec<String>>,
}

/// Diagnostic severity matching `kento-core::Severity`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Error,
    Warning,
    Info,
}

/// Structured diagnostic returned by a validator plugin.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Diagnostic {
    pub severity: Severity,
    pub code: String,
    pub message: String,
    #[serde(default)]
    pub token_path: Option<String>,
    #[serde(default)]
    pub source: Option<String>,
}

impl Diagnostic {
    /// Creates an error diagnostic using the standard `PluginRule` (`K500`) code.
    #[must_use]
    pub fn error(message: impl Into<String>) -> Self {
        Self {
            severity: Severity::Error,
            code: "PluginRule".to_owned(),
            message: message.into(),
            token_path: None,
            source: None,
        }
    }

    /// Creates a warning diagnostic using the standard `PluginRule` (`K500`) code.
    #[must_use]
    pub fn warning(message: impl Into<String>) -> Self {
        Self {
            severity: Severity::Warning,
            code: "PluginRule".to_owned(),
            message: message.into(),
            token_path: None,
            source: None,
        }
    }

    /// Creates an informational diagnostic using the standard `PluginRule` (`K500`) code.
    #[must_use]
    pub fn info(message: impl Into<String>) -> Self {
        Self {
            severity: Severity::Info,
            code: "PluginRule".to_owned(),
            message: message.into(),
            token_path: None,
            source: None,
        }
    }

    /// Attaches a dot-separated token path to this diagnostic.
    #[must_use]
    pub fn with_token_path(mut self, path: impl Into<String>) -> Self {
        self.token_path = Some(path.into());
        self
    }
}

/// Wire response serialized back to the Kento host by `kento_validator!`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ValidateResponse {
    #[serde(default)]
    pub diagnostics: Vec<Diagnostic>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Internal runtime helpers called by `kento_generator!` and `kento_validator!`.
/// Plugin authors do not need to call these directly.
#[doc(hidden)]
pub mod __private {
    use super::{
        GenerateRequest, GenerateResponse, GeneratedFile, ValidateRequest, ValidateResponse,
    };
    use crate::Diagnostic;

    #[must_use]
    pub fn alloc(len: i32) -> i32 {
        let size = usize::try_from(len).unwrap_or(0);
        let mut buf = Vec::<u8>::with_capacity(size);
        let ptr = buf.as_mut_ptr();
        std::mem::forget(buf);
        #[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
        {
            ptr as usize as i32
        }
    }

    fn leak_bytes(bytes: Vec<u8>) -> i64 {
        #[allow(clippy::cast_possible_truncation)]
        let out_len = bytes.len() as u32;
        #[allow(clippy::cast_possible_truncation)]
        let out_ptr = bytes.as_ptr() as usize as u32;
        std::mem::forget(bytes);
        #[allow(clippy::cast_possible_wrap)]
        {
            ((u64::from(out_ptr) << 32) | u64::from(out_len)) as i64
        }
    }

    /// Reads guest bytes written by the host, invokes the user's generator function, and
    /// leaks the JSON response buffer for the host to read.
    #[must_use]
    pub fn dispatch_generate(
        ptr: i32,
        len: i32,
        handler: fn(GenerateRequest) -> Result<Vec<GeneratedFile>, String>,
    ) -> i64 {
        let input = read_guest_slice(ptr, len);
        let resp = match serde_json::from_slice::<GenerateRequest>(input) {
            Ok(req) => match handler(req) {
                Ok(files) => GenerateResponse { files, error: None },
                Err(err) => GenerateResponse {
                    files: Vec::new(),
                    error: Some(err),
                },
            },
            Err(err) => GenerateResponse {
                files: Vec::new(),
                error: Some(format!("invalid GenerateRequest JSON: {err}")),
            },
        };
        leak_bytes(serde_json::to_vec(&resp).unwrap_or_default())
    }

    /// Reads guest bytes written by the host, invokes the user's validator function, and
    /// leaks the JSON response buffer for the host to read.
    #[must_use]
    pub fn dispatch_validate(
        ptr: i32,
        len: i32,
        handler: fn(ValidateRequest) -> Result<Vec<Diagnostic>, String>,
    ) -> i64 {
        let input = read_guest_slice(ptr, len);
        let resp = match serde_json::from_slice::<ValidateRequest>(input) {
            Ok(req) => match handler(req) {
                Ok(diagnostics) => ValidateResponse {
                    diagnostics,
                    error: None,
                },
                Err(err) => ValidateResponse {
                    diagnostics: Vec::new(),
                    error: Some(err),
                },
            },
            Err(err) => ValidateResponse {
                diagnostics: Vec::new(),
                error: Some(format!("invalid ValidateRequest JSON: {err}")),
            },
        };
        leak_bytes(serde_json::to_vec(&resp).unwrap_or_default())
    }

    fn read_guest_slice<'a>(ptr: i32, len: i32) -> &'a [u8] {
        let n = usize::try_from(len).unwrap_or(0);
        if n == 0 {
            return &[];
        }
        #[allow(clippy::cast_sign_loss)]
        let raw_ptr = ptr as usize as *const u8;
        // SAFETY: The Kento WASM host allocates this exact buffer via `kento_alloc(len)`
        // and writes `len` valid UTF-8 JSON bytes into it before calling the entrypoint.
        unsafe { std::slice::from_raw_parts(raw_ptr, n) }
    }
}

/// Exports a safe Rust generator function as a `kento_plugin_v1` WebAssembly plugin.
#[macro_export]
macro_rules! kento_generator {
    ($handler:path) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn kento_abi_version() -> i32 {
            $crate::ABI_VERSION
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn kento_alloc(len: i32) -> i32 {
            $crate::__private::alloc(len)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn kento_generate(ptr: i32, len: i32) -> i64 {
            $crate::__private::dispatch_generate(ptr, len, $handler)
        }
    };
}

/// Exports a safe Rust validator function as a `kento_plugin_v1` WebAssembly plugin.
#[macro_export]
macro_rules! kento_validator {
    ($handler:path) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn kento_abi_version() -> i32 {
            $crate::ABI_VERSION
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn kento_alloc(len: i32) -> i32 {
            $crate::__private::alloc(len)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn kento_validate(ptr: i32, len: i32) -> i64 {
            $crate::__private::dispatch_validate(ptr, len, $handler)
        }
    };
}
