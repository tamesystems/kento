//! Example external Kento WASM validator plugin written with `kento-plugin-sdk` (zero `unsafe`).
//!
//! Enforces lowercase kebab/dot naming on all design token paths (flags camelCase segments).
//!
//! Reference in `kento.toml`:
//!   [validation]
//!   strict = true
//!   plugins = ["./plugins/kento_example_naming_policy.wasm"]

use kento_plugin_sdk::{Diagnostic, ValidateRequest, kento_validator};

fn validate(req: ValidateRequest) -> Result<Vec<Diagnostic>, String> {
    let mut diagnostics = Vec::new();

    for path in req.tokens.keys() {
        if path.chars().any(char::is_uppercase) {
            diagnostics.push(
                Diagnostic::warning(format!(
                    "token path '{path}' contains uppercase characters; prefer lowercase kebab-case"
                ))
                .with_token_path(path),
            );
        }
    }

    Ok(diagnostics)
}

kento_validator!(validate);
