//! Mechanical autofixer (`kento fix`) that upgrades messy real-world token documents
//! to strict DTCG 2025.10 compliance.

use crate::format::canonicalize_json;
use crate::interop::parse_legacy_hex_to_dtcg;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// A single mechanical DTCG 2025.10 fix applied to a token or group.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FixChange {
    pub token_path: String,
    pub rule: String,
    pub description: String,
}

/// Output of running [`fix_dtcg_str`] on a single JSON token document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FixDocumentResult {
    pub changed: bool,
    pub formatted: String,
    pub changes: Vec<FixChange>,
}

/// Mechanically upgrades common real-world DTCG spec deviations in `input`:
/// - Expands 3-digit `#rgb` hex fallbacks inside color objects (and composite tokens) to `#rrggbb`
/// - Converts legacy CSS hex strings on `color` tokens into structured DTCG 2025.10 sRGB objects
/// - Upgrades `{ "value": 0, "unit": "" }` dimensions to `{ "value": 0, "unit": "px" }`
/// - Upgrades typography `letterSpacing` strings (`"0.16px"`), numbers (`0`), and `em` units
///   into DTCG `dimension` objects
/// - Converts dimension `lineHeight` (`{ "value": 41, "unit": "px" }`) into unitless ratios when
///   `fontSize` shares the same unit
/// - Preserves non-DTCG vendor CSS keys inside typography `$value` under
///   `$extensions["com.kento.preserved-css"]`
/// - Infers missing `$type` (`color`, `dimension`, `duration`, `number`) from unambiguous `$value`
///   objects
///
/// The result is canonically formatted and idempotent (`fix(fix(doc)) == fix(doc)`).
pub fn fix_dtcg_str(input: &str) -> Result<FixDocumentResult, serde_json::Error> {
    let mut root: Value = serde_json::from_str(input)?;
    let mut changes = Vec::new();

    if let Some(obj) = root.as_object_mut() {
        // Skip DTCG resolver manifests (`resolutionOrder` + `sets`/`modifiers`).
        if !is_resolver_document(obj) {
            walk_fix_group(obj, "", None, &mut changes);
        }
    }

    let modified = !changes.is_empty();
    let formatted = if modified {
        let canonical = canonicalize_json(&root);
        let mut out = serde_json::to_string_pretty(&canonical)?;
        out.push('\n');
        out
    } else {
        input.to_owned()
    };

    Ok(FixDocumentResult {
        changed: modified,
        formatted,
        changes,
    })
}

fn is_resolver_document(obj: &Map<String, Value>) -> bool {
    obj.contains_key("resolutionOrder")
        || obj
            .get("$schema")
            .and_then(Value::as_str)
            .is_some_and(|s| s.contains("resolver.json"))
}

fn join_path(prefix: &str, key: &str) -> String {
    if prefix.is_empty() {
        key.to_owned()
    } else {
        format!("{prefix}.{key}")
    }
}

fn walk_fix_group(
    obj: &mut Map<String, Value>,
    prefix: &str,
    inherited_type: Option<&str>,
    changes: &mut Vec<FixChange>,
) {
    let own_type = obj
        .get("$type")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);
    let effective_group_type = own_type.as_deref().or(inherited_type);

    if let Some(root_val) = obj.get_mut("$root")
        && let Some(root_obj) = root_val.as_object_mut()
        && root_obj.contains_key("$value")
    {
        let path = join_path(prefix, "$root");
        fix_token_object(root_obj, &path, effective_group_type, changes);
    }

    let keys: Vec<String> = obj
        .keys()
        .filter(|k| !k.starts_with('$'))
        .cloned()
        .collect();

    for key in keys {
        let path = join_path(prefix, &key);
        if let Some(child_obj) = obj.get_mut(&key).and_then(Value::as_object_mut) {
            if child_obj.contains_key("$value") {
                fix_token_object(child_obj, &path, effective_group_type, changes);
            } else {
                walk_fix_group(child_obj, &path, effective_group_type, changes);
            }
        }
    }
}

fn fix_token_object(
    obj: &mut Map<String, Value>,
    path: &str,
    inherited_type: Option<&str>,
    changes: &mut Vec<FixChange>,
) {
    let own_type = obj
        .get("$type")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);
    let mut effective_type = own_type.or_else(|| inherited_type.map(ToOwned::to_owned));

    // Infer missing `$type` when `$value` has an unambiguous DTCG structure.
    if effective_type.is_none()
        && let Some(inferred) = obj.get("$value").and_then(infer_token_type)
    {
        obj.insert("$type".to_owned(), Value::String(inferred.to_owned()));
        changes.push(FixChange {
            token_path: path.to_owned(),
            rule: "infer-type".to_owned(),
            description: format!("inferred missing $type '{inferred}' from $value"),
        });
        effective_type = Some(inferred.to_owned());
    }

    let Some(ty) = effective_type.as_deref() else {
        return;
    };

    match ty {
        "color" => {
            if let Some(val) = obj.get_mut("$value") {
                fix_color_value(val, path, changes);
            }
        }
        "dimension" => {
            if let Some(val) = obj.get_mut("$value") {
                fix_dimension_value(val, path, changes);
            }
        }
        "border" => {
            if let Some(color) = obj
                .get_mut("$value")
                .and_then(Value::as_object_mut)
                .and_then(|v| v.get_mut("color"))
            {
                fix_color_value(color, path, changes);
            }
        }
        "shadow" => {
            if let Some(val) = obj.get_mut("$value") {
                if let Some(arr) = val.as_array_mut() {
                    for layer in arr {
                        if let Some(color) = layer.get_mut("color") {
                            fix_color_value(color, path, changes);
                        }
                    }
                } else if let Some(color) = val.get_mut("color") {
                    fix_color_value(color, path, changes);
                }
            }
        }
        "gradient" => {
            if let Some(arr) = obj.get_mut("$value").and_then(Value::as_array_mut) {
                for stop in arr {
                    if let Some(color) = stop.get_mut("color") {
                        fix_color_value(color, path, changes);
                    }
                }
            }
        }
        "typography" => fix_typography_token(obj, path, changes),
        _ => {}
    }
}

fn infer_token_type(val: &Value) -> Option<&'static str> {
    if let Some(obj) = val.as_object() {
        if obj.contains_key("colorSpace") && obj.contains_key("components") {
            return Some("color");
        }
        if obj.len() == 2
            && obj.get("value").and_then(Value::as_f64).is_some()
            && let Some(unit) = obj.get("unit").and_then(Value::as_str)
        {
            return match unit {
                "px" | "rem" => Some("dimension"),
                "ms" | "s" => Some("duration"),
                _ => None,
            };
        }
    } else if val.is_number() {
        return Some("number");
    }
    None
}

fn expand_short_hex(hex: &str) -> Option<String> {
    let bytes = hex.as_bytes();
    if bytes.len() == 4 && bytes[0] == b'#' && bytes[1..].iter().all(u8::is_ascii_hexdigit) {
        let r = (bytes[1] as char).to_ascii_lowercase();
        let g = (bytes[2] as char).to_ascii_lowercase();
        let b = (bytes[3] as char).to_ascii_lowercase();
        return Some(format!("#{r}{r}{g}{g}{b}{b}"));
    }
    None
}

fn fix_color_value(val: &mut Value, path: &str, changes: &mut Vec<FixChange>) {
    // 1. Legacy hex string -> structured DTCG 2025.10 sRGB object.
    if let Some(s) = val.as_str()
        && !s.starts_with('{')
        && let Some(dtcg_color) = parse_legacy_hex_to_dtcg(s)
    {
        let original = s.to_owned();
        *val = dtcg_color;
        changes.push(FixChange {
            token_path: path.to_owned(),
            rule: "upgrade-legacy-hex".to_owned(),
            description: format!("upgraded legacy color string '{original}' to DTCG color object"),
        });
        return;
    }

    // 2. 3-digit shorthand `#rgb` hex fallback -> 6-digit `#rrggbb`.
    if let Some(obj) = val.as_object_mut()
        && let Some(hex) = obj.get("hex").and_then(Value::as_str)
        && let Some(expanded) = expand_short_hex(hex)
    {
        let original = hex.to_owned();
        obj.insert("hex".to_owned(), Value::String(expanded.clone()));
        changes.push(FixChange {
            token_path: path.to_owned(),
            rule: "expand-short-hex".to_owned(),
            description: format!("expanded shorthand hex fallback '{original}' to '{expanded}'"),
        });
    }
}

fn fix_dimension_value(val: &mut Value, path: &str, changes: &mut Vec<FixChange>) {
    if let Some(obj) = val.as_object_mut()
        && let (Some(num), Some(unit)) = (
            obj.get("value").and_then(Value::as_f64),
            obj.get("unit").and_then(Value::as_str),
        )
        && num == 0.0
        && unit.is_empty()
    {
        obj.insert("unit".to_owned(), Value::String("px".to_owned()));
        changes.push(FixChange {
            token_path: path.to_owned(),
            rule: "zero-dimension-unit".to_owned(),
            description: "set unit 'px' on zero dimension with empty unit".to_owned(),
        });
    }
}

fn fix_typography_token(obj: &mut Map<String, Value>, path: &str, changes: &mut Vec<FixChange>) {
    let mut preserved_vendor = Map::new();

    if let Some(val_obj) = obj.get_mut("$value").and_then(Value::as_object_mut) {
        let font_size_dim: Option<(f64, String)> = val_obj.get("fontSize").and_then(|fs| {
            let v = fs.get("value")?.as_f64()?;
            let u = fs.get("unit")?.as_str()?.to_owned();
            Some((v, u))
        });

        // Fix `letterSpacing` (numeric, CSS string, or `em` dimension).
        if let Some(ls) = val_obj.get("letterSpacing").cloned()
            && let Some((fixed, reason)) = fix_letter_spacing(&ls, font_size_dim.as_ref())
        {
            val_obj.insert("letterSpacing".to_owned(), fixed);
            changes.push(FixChange {
                token_path: path.to_owned(),
                rule: "typography-letter-spacing".to_owned(),
                description: reason,
            });
        }

        // Convert dimension `lineHeight` to unitless ratio when matching `fontSize` unit.
        if let Some(lh) = val_obj.get("lineHeight").and_then(Value::as_object)
            && let (Some(lh_val), Some(lh_unit), Some((fs_val, fs_unit))) = (
                lh.get("value").and_then(Value::as_f64),
                lh.get("unit").and_then(Value::as_str),
                font_size_dim.as_ref(),
            )
            && lh_unit == fs_unit
            && *fs_val > 0.0
        {
            let ratio = ((lh_val / *fs_val) * 10_000.0).round() / 10_000.0;
            let description = format!(
                "converted dimension lineHeight ({lh_val}{lh_unit}) to unitless ratio {ratio}"
            );
            if let Some(num) = serde_json::Number::from_f64(ratio) {
                val_obj.insert("lineHeight".to_owned(), Value::Number(num));
                changes.push(FixChange {
                    token_path: path.to_owned(),
                    rule: "typography-line-height".to_owned(),
                    description,
                });
            }
        }

        // Move non-DTCG vendor CSS keys out of `$value` into `$extensions`.
        let extra_keys: Vec<String> = val_obj
            .keys()
            .filter(|k| {
                !matches!(
                    k.as_str(),
                    "fontFamily" | "fontSize" | "fontWeight" | "letterSpacing" | "lineHeight"
                )
            })
            .cloned()
            .collect();

        for key in extra_keys {
            if let Some(extra_val) = val_obj.remove(&key) {
                preserved_vendor.insert(key, extra_val);
            }
        }
    }

    if !preserved_vendor.is_empty() {
        let moved_keys: Vec<String> = preserved_vendor.keys().cloned().collect();
        let ext_entry = obj
            .entry("$extensions".to_owned())
            .or_insert_with(|| Value::Object(Map::new()));
        if let Some(ext_obj) = ext_entry.as_object_mut() {
            let kento_entry = ext_obj
                .entry("com.kento.preserved-css".to_owned())
                .or_insert_with(|| Value::Object(Map::new()));
            if let Some(kento_obj) = kento_entry.as_object_mut() {
                for (k, v) in preserved_vendor {
                    kento_obj.insert(k, v);
                }
            }
        }
        changes.push(FixChange {
            token_path: path.to_owned(),
            rule: "typography-preserve-vendor-keys".to_owned(),
            description: format!(
                "moved non-DTCG typography properties ({}) to $extensions[\"com.kento.preserved-css\"]",
                moved_keys.join(", ")
            ),
        });
    }
}

fn fix_letter_spacing(val: &Value, font_size: Option<&(f64, String)>) -> Option<(Value, String)> {
    if let Some(n) = val.as_f64() {
        return Some((
            serde_json::json!({ "value": n, "unit": "px" }),
            format!("converted numeric letterSpacing {n} to dimension object"),
        ));
    }

    if let Some(s) = val.as_str() {
        let trimmed = s.trim();
        if trimmed.starts_with('{') {
            return None;
        }
        if let Some(num_str) = trimmed.strip_suffix("rem")
            && let Ok(n) = num_str.trim().parse::<f64>()
        {
            return Some((
                serde_json::json!({ "value": n, "unit": "rem" }),
                format!("converted string letterSpacing '{trimmed}' to dimension object"),
            ));
        }
        if let Some(num_str) = trimmed.strip_suffix("px")
            && let Ok(n) = num_str.trim().parse::<f64>()
        {
            return Some((
                serde_json::json!({ "value": n, "unit": "px" }),
                format!("converted string letterSpacing '{trimmed}' to dimension object"),
            ));
        }
        if let Ok(n) = trimmed.parse::<f64>() {
            return Some((
                serde_json::json!({ "value": n, "unit": "px" }),
                format!("converted string letterSpacing '{trimmed}' to dimension object"),
            ));
        }
        return None;
    }

    if let Some(obj) = val.as_object()
        && let (Some(n), Some(unit)) = (
            obj.get("value").and_then(Value::as_f64),
            obj.get("unit").and_then(Value::as_str),
        )
        && unit == "em"
    {
        if n == 0.0 {
            return Some((
                serde_json::json!({ "value": 0, "unit": "px" }),
                "converted 0em letterSpacing to 0px dimension".to_owned(),
            ));
        }
        if let Some((fs_val, fs_unit)) = font_size
            && (fs_unit == "px" || fs_unit == "rem")
        {
            let converted = ((n * fs_val) * 10_000.0).round() / 10_000.0;
            return Some((
                serde_json::json!({ "value": converted, "unit": fs_unit }),
                format!("converted {n}em letterSpacing to {converted}{fs_unit} dimension"),
            ));
        }
    }

    None
}
