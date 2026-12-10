//! Canonical DTCG 2025.10 JSON formatter.

use serde_json::{Map, Value};

/// Canonical ordering priority for DTCG `$`-prefixed metadata properties.
fn dtcg_key_rank(key: &str) -> (u8, &str) {
    match key {
        "$schema" => (0, key),
        "$type" => (1, key),
        "$value" => (2, key),
        "$description" => (3, key),
        "$deprecated" => (4, key),
        "$extends" => (5, key),
        "$extensions" => (6, key),
        "$root" => (7, key),
        other if other.starts_with('$') => (8, other),
        other => (9, other),
    }
}

/// Recursively canonicalizes key ordering in a JSON value while preserving array order.
#[must_use]
pub fn canonicalize_json(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut entries: Vec<(&String, &Value)> = map.iter().collect();
            entries.sort_by(|(a, _), (b, _)| dtcg_key_rank(a).cmp(&dtcg_key_rank(b)));

            let mut out = Map::with_capacity(entries.len());
            for (k, v) in entries {
                // Keep `$extensions` keys alphabetically sorted too.
                out.insert(k.clone(), canonicalize_json(v));
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(items.iter().map(canonicalize_json).collect()),
        primitive => primitive.clone(),
    }
}

/// Parses and formats a DTCG JSON document canonically with 2-space indentation
/// and a trailing newline.
pub fn format_dtcg_str(input: &str) -> Result<String, serde_json::Error> {
    let val: Value = serde_json::from_str(input)?;
    let canonical = canonicalize_json(&val);
    let mut formatted = serde_json::to_string_pretty(&canonical)?;
    formatted.push('\n');
    Ok(formatted)
}
