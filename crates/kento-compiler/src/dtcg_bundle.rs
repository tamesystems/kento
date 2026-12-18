//! Built-in DTCG 2025.10 single-file bundle target generator (`plugin = "dtcg-bundle"`, alias `"dtcg"`).
//!
//! Compiles a multi-file `.resolver.json` / `$extends` token project into one standalone,
//! canonically formatted strict DTCG 2025.10 `.tokens.json` document — preserving `$type`,
//! `$description`, `$deprecated`, `$extensions`, and optionally `{alias}` references when
//! `preserve_references = true`.

use crate::format::canonicalize_json;
use crate::import_css::insert_dtcg_token;
use crate::ledger::{self, Emit, NameRule, Scope};
use kento_core::{TokenDeprecation, TokenValue};
use kento_plugin::{GenerateContext, GeneratedFile, Generator, PluginError};
use serde_json::{Map, Value};

/// Built-in DTCG 2025.10 single-file bundle generator (`plugin = "dtcg-bundle"`).
pub struct DtcgBundleGenerator;

impl Generator for DtcgBundleGenerator {
    fn name(&self) -> &'static str {
        "dtcg-bundle"
    }

    fn generate(&self, ctx: &GenerateContext<'_>) -> Result<Vec<GeneratedFile>, PluginError> {
        let bundled = render_dtcg_bundle(ctx);
        let contents =
            serde_json::to_string_pretty(&bundled).map_err(|err| PluginError::Generation {
                plugin: self.name().to_owned(),
                message: err.to_string(),
            })?;
        Ok(vec![GeneratedFile {
            path: ctx.target.output.clone(),
            contents: format!("{contents}\n"),
        }])
    }
}

/// Renders a single standalone DTCG 2025.10 JSON document from the resolved token graph.
#[must_use]
pub fn render_dtcg_bundle(ctx: &GenerateContext<'_>) -> Value {
    let mut root = Map::new();

    for (path, resolved) in ctx.resolved {
        let mut tok = Map::new();
        if let Some(ty) = resolved.token_type {
            tok.insert(
                "$type".to_owned(),
                Value::String(ty.as_dtcg_str().to_owned()),
            );
        }

        let val = if ctx.target.preserve_references
            && let Some(node) = ctx.graph.get(path)
            && let TokenValue::Alias(alias_target) = &node.value
            && ctx.resolved.contains_key(alias_target)
        {
            Value::String(format!("{{{alias_target}}}"))
        } else {
            resolved.value.clone()
        };
        tok.insert("$value".to_owned(), val);

        if let Some(desc) = &resolved.description {
            tok.insert("$description".to_owned(), Value::String(desc.clone()));
        }
        match &resolved.deprecated {
            Some(TokenDeprecation::Flag(true)) => {
                tok.insert("$deprecated".to_owned(), Value::Bool(true));
            }
            Some(TokenDeprecation::Reason(msg)) => {
                tok.insert("$deprecated".to_owned(), Value::String(msg.clone()));
            }
            _ => {}
        }
        if !resolved.extensions.is_empty() {
            let ext_map: Map<String, Value> = resolved
                .extensions
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();
            tok.insert("$extensions".to_owned(), Value::Object(ext_map));
        }

        // The document keeps the token's own path; every key written under it is recorded.
        for key in tok.keys() {
            ledger::record(path, || {
                Emit::new(
                    Scope::file("DTCG bundle document").rule(NameRule::Nested),
                    format!("{path}.{key}"),
                )
            });
        }
        let segs: Vec<String> = path.segments().map(ToOwned::to_owned).collect();
        insert_dtcg_token(&mut root, &segs, Value::Object(tok));
    }

    canonicalize_json(&Value::Object(root))
}
