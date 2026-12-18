//! Style Dictionary v3 / v4 JSON importer (`kento import style-dictionary` / `importStyleDictionary`).
//!
//! Converts both nested Style Dictionary token trees (`value`/`type`/`comment`/`original.value`,
//! or Salesforce `props` envelopes) and flat resolved token arrays (`path`/`$modes`, as emitted
//! by Style Dictionary v4 / `HashiCorp` Helios) into canonical strict DTCG 2025.10 files.

use crate::import_css::{
    collect_promoted_roots, count_leaf_tokens, format_canonical_json, insert_dtcg_token,
    parse_css_color, parse_css_cubic_bezier, parse_css_dimension, parse_css_duration,
    parse_css_font_family, parse_css_shadow, parse_typed_css_value, rewrite_promoted_aliases,
    sanitize_segment,
};
use crate::import_names::ImportOptions;
use crate::interop::{ImportedProject, InteropError};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

const MAX_SD_DEPTH: usize = 64;

#[derive(Debug, Clone)]
struct SdLeaf {
    path: Vec<String>,
    raw_value: Value,
    original_ref: Option<String>,
    type_hint: Option<String>,
    description: Option<String>,
    modes: BTreeMap<String, Value>,
}

/// Imports a Style Dictionary v3 or v4 JSON document into a canonical strict DTCG 2025.10 project.
#[allow(clippy::too_many_lines)]
pub fn import_style_dictionary(raw_json: &str) -> Result<ImportedProject, InteropError> {
    let root: Value = serde_json::from_str(raw_json)?;
    let mut leaves = Vec::new();

    match &root {
        Value::Array(items) => {
            for item in items {
                if let Some(leaf) = parse_sd_array_item(item) {
                    leaves.push(leaf);
                }
            }
        }
        Value::Object(obj) => {
            // Support Salesforce Theo/Style Dictionary `props` envelope too.
            let walk_root = obj.get("props").and_then(Value::as_object).unwrap_or(obj);
            collect_sd_tree(walk_root, &mut Vec::new(), None, &mut leaves, 0);
        }
        _ => {
            return Err(InteropError::InvalidStyleDictionary(
                "expected a JSON object or token array at root".to_owned(),
            ));
        }
    }

    if leaves.is_empty() {
        return Err(InteropError::InvalidStyleDictionary(
            "no Style Dictionary tokens (`value` or `$value`) found in document".to_owned(),
        ));
    }

    // Collect all mode names if `$modes` was present on any tokens.
    let mut all_modes: BTreeSet<String> = BTreeSet::new();
    for leaf in &leaves {
        all_modes.extend(leaf.modes.keys().cloned());
    }

    // Track valid token dot-paths so `{alias.path}` references never dangle.
    let mut valid_paths: BTreeSet<String> = BTreeSet::new();
    for leaf in &leaves {
        if convert_sd_value(&leaf.path, &leaf.raw_value, leaf.type_hint.as_deref()).is_some() {
            valid_paths.insert(leaf.path.join("."));
        }
    }

    let mut base_tree = Map::new();
    let mut mode_trees: BTreeMap<String, Map<String, Value>> = BTreeMap::new();

    for leaf in &leaves {
        let path_str = leaf.path.join(".");
        if !valid_paths.contains(&path_str) {
            continue;
        }
        let Some((dtcg_type, converted_val)) =
            convert_sd_value(&leaf.path, &leaf.raw_value, leaf.type_hint.as_deref())
        else {
            continue;
        };

        if leaf.modes.is_empty() {
            let tok = build_sd_token(
                dtcg_type,
                converted_val,
                leaf.original_ref.as_deref(),
                &path_str,
                &valid_paths,
                leaf.description.as_deref(),
            );
            insert_dtcg_token(&mut base_tree, &leaf.path, tok);
        } else {
            for mode_name in &all_modes {
                let mode_raw = leaf.modes.get(mode_name).unwrap_or(&leaf.raw_value);
                let Some((m_type, m_val)) =
                    convert_sd_value(&leaf.path, mode_raw, leaf.type_hint.as_deref())
                else {
                    continue;
                };
                // Only preserve original alias on the default/light mode.
                let orig = if mode_name == "default" || mode_name == "light" {
                    leaf.original_ref.as_deref()
                } else {
                    None
                };
                let tok = build_sd_token(
                    m_type,
                    m_val,
                    orig,
                    &path_str,
                    &valid_paths,
                    leaf.description.as_deref(),
                );
                insert_dtcg_token(
                    mode_trees.entry(mode_name.clone()).or_default(),
                    &leaf.path,
                    tok,
                );
            }
        }
    }

    if base_tree.is_empty() && mode_trees.is_empty() {
        return Err(InteropError::InvalidStyleDictionary(
            "no convertible DTCG design tokens found in Style Dictionary payload".to_owned(),
        ));
    }

    // Rewrite any aliases targeting nodes promoted into `$root`.
    let mut promoted = BTreeSet::new();
    collect_promoted_roots(
        &Value::Object(base_tree.clone()),
        &mut Vec::new(),
        &mut promoted,
    );
    for tree in mode_trees.values() {
        collect_promoted_roots(&Value::Object(tree.clone()), &mut Vec::new(), &mut promoted);
    }
    if !promoted.is_empty() {
        let mut base_val = Value::Object(std::mem::take(&mut base_tree));
        rewrite_promoted_aliases(&mut base_val, &promoted);
        if let Value::Object(m) = base_val {
            base_tree = m;
        }
        for tree in mode_trees.values_mut() {
            let mut val = Value::Object(std::mem::take(tree));
            rewrite_promoted_aliases(&mut val, &promoted);
            if let Value::Object(m) = val {
                *tree = m;
            }
        }
    }

    let mut files: BTreeMap<PathBuf, String> = BTreeMap::new();
    let mut sets_map = Map::new();
    let mut resolution_order = Vec::new();
    let mut sets_imported = 0usize;
    let mut token_count = 0usize;

    if !base_tree.is_empty() {
        let rel = PathBuf::from("tokens/primitives.tokens.json");
        token_count += count_leaf_tokens(&Value::Object(base_tree.clone()));
        files.insert(rel, format_canonical_json(&Value::Object(base_tree)));
        sets_map.insert(
            "primitives".to_owned(),
            json!({ "sources": [{ "$ref": "tokens/primitives.tokens.json" }] }),
        );
        resolution_order.push(json!({ "$ref": "#/sets/primitives" }));
        sets_imported += 1;
    }

    let mut modifiers_map = Map::new();
    let modes_imported = mode_trees.len();
    if !mode_trees.is_empty() {
        let default_mode = if mode_trees.contains_key("default") {
            "default".to_owned()
        } else if mode_trees.contains_key("light") {
            "light".to_owned()
        } else {
            mode_trees.keys().next().cloned().unwrap_or_default()
        };
        let mut contexts_map = Map::new();
        for (mode_name, tree) in &mode_trees {
            let slug = sanitize_segment(mode_name);
            let rel_str = format!("tokens/{slug}.tokens.json");
            if mode_name == &default_mode {
                token_count += count_leaf_tokens(&Value::Object(tree.clone()));
            }
            files.insert(
                PathBuf::from(&rel_str),
                format_canonical_json(&Value::Object(tree.clone())),
            );
            contexts_map.insert(slug, json!([{ "$ref": rel_str }]));
        }
        modifiers_map.insert(
            "theme".to_owned(),
            json!({
                "description": "Theme modes imported from Style Dictionary",
                "default": sanitize_segment(&default_mode),
                "contexts": Value::Object(contexts_map),
            }),
        );
        resolution_order.push(json!({ "$ref": "#/modifiers/theme" }));
    }

    let mut resolver_obj = Map::new();
    resolver_obj.insert(
        "name".to_owned(),
        Value::String("Style Dictionary Design Tokens".to_owned()),
    );
    resolver_obj.insert("version".to_owned(), Value::String("2025.10".to_owned()));
    if !sets_map.is_empty() {
        resolver_obj.insert("sets".to_owned(), Value::Object(sets_map));
    }
    if !modifiers_map.is_empty() {
        resolver_obj.insert("modifiers".to_owned(), Value::Object(modifiers_map));
    }
    resolver_obj.insert("resolutionOrder".to_owned(), Value::Array(resolution_order));

    files.insert(
        PathBuf::from("system.resolver.json"),
        format_canonical_json(&Value::Object(resolver_obj)),
    );
    files.insert(
        PathBuf::from("kento.toml"),
        format!(
            "[project]\nname = \"style-dictionary-tokens\"\nspec = \"2025.10\"\nresolver = \"system.resolver.json\"\n\n\
             [targets.css]\nplugin = \"css\"\noutput = \"dist/css/tokens.css\"\npreserve_references = true\ncontexts = {}\n\n\
             [targets.ts]\nplugin = \"typescript\"\noutput = \"dist/ts/tokens.ts\"\n",
            !mode_trees.is_empty()
        ),
    );

    Ok(ImportedProject {
        files,
        token_count,
        sets_imported,
        modes_imported,
        warnings: Vec::new(),
    })
}

fn parse_sd_array_item(item: &Value) -> Option<SdLeaf> {
    let obj = item.as_object()?;
    let path: Vec<String> = obj
        .get("path")
        .and_then(Value::as_array)?
        .iter()
        .filter_map(Value::as_str)
        .map(sanitize_segment)
        .filter(|s| !s.is_empty())
        .collect();
    if path.is_empty() || path.len() > MAX_SD_DEPTH {
        return None;
    }
    let raw_value = obj.get("$value").or_else(|| obj.get("value"))?.clone();
    let type_hint = obj
        .get("$type")
        .or_else(|| obj.get("type"))
        .and_then(Value::as_str)
        .or_else(|| {
            obj.get("attributes")
                .and_then(|a| a.get("category"))
                .and_then(Value::as_str)
        })
        .map(ToOwned::to_owned);
    let description = obj
        .get("$description")
        .or_else(|| obj.get("comment"))
        .or_else(|| obj.get("description"))
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);
    let original_ref = obj
        .get("original")
        .and_then(|o| o.get("$value").or_else(|| o.get("value")))
        .and_then(Value::as_str)
        .and_then(normalize_sd_alias);
    let mut modes = BTreeMap::new();
    if let Some(m) = obj.get("$modes").and_then(Value::as_object) {
        for (k, v) in m {
            modes.insert(k.clone(), v.clone());
        }
    }
    Some(SdLeaf {
        path,
        raw_value,
        original_ref,
        type_hint,
        description,
        modes,
    })
}

fn collect_sd_tree(
    obj: &Map<String, Value>,
    prefix: &mut Vec<String>,
    inherited_type: Option<&str>,
    out: &mut Vec<SdLeaf>,
    depth: usize,
) {
    if depth >= MAX_SD_DEPTH {
        return;
    }
    let local_type = obj
        .get("$type")
        .or_else(|| obj.get("type"))
        .and_then(Value::as_str)
        .or(inherited_type);

    if (obj.contains_key("$value") || obj.contains_key("value")) && !prefix.is_empty() {
        let raw_value = obj
            .get("$value")
            .or_else(|| obj.get("value"))
            .cloned()
            .unwrap_or(Value::Null);
        let type_hint = local_type
            .or_else(|| {
                obj.get("attributes")
                    .and_then(|a| a.get("category"))
                    .and_then(Value::as_str)
            })
            .map(ToOwned::to_owned);
        let description = obj
            .get("$description")
            .or_else(|| obj.get("comment"))
            .or_else(|| obj.get("description"))
            .and_then(Value::as_str)
            .map(ToOwned::to_owned);
        let original_ref = obj
            .get("original")
            .and_then(|o| o.get("$value").or_else(|| o.get("value")))
            .and_then(Value::as_str)
            .and_then(normalize_sd_alias)
            .or_else(|| raw_value.as_str().and_then(normalize_sd_alias));
        let mut modes = BTreeMap::new();
        if let Some(m) = obj.get("$modes").and_then(Value::as_object) {
            for (k, v) in m {
                modes.insert(k.clone(), v.clone());
            }
        }
        out.push(SdLeaf {
            path: prefix.clone(),
            raw_value,
            original_ref,
            type_hint,
            description,
            modes,
        });
        return;
    }

    for (key, val) in obj {
        if key.starts_with('$') {
            continue;
        }
        let seg = sanitize_segment(key);
        if seg.is_empty() {
            continue;
        }
        if let Some(child_obj) = val.as_object() {
            prefix.push(seg);
            collect_sd_tree(child_obj, prefix, local_type, out, depth + 1);
            prefix.pop();
        }
    }
}

fn normalize_sd_alias(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let inner = trimmed.strip_prefix('{')?.strip_suffix('}')?.trim();
    if inner.is_empty() || inner.contains(['{', '}']) {
        return None;
    }
    let clean = inner.strip_suffix(".value").unwrap_or(inner);
    let segs: Vec<String> = clean
        .split('.')
        .map(sanitize_segment)
        .filter(|s| !s.is_empty())
        .collect();
    if segs.is_empty() {
        None
    } else {
        Some(segs.join("."))
    }
}

fn build_sd_token(
    dtcg_type: &str,
    converted_val: Value,
    original_ref: Option<&str>,
    self_path: &str,
    valid_paths: &BTreeSet<String>,
    description: Option<&str>,
) -> Value {
    let mut tok = Map::new();
    tok.insert("$type".to_owned(), Value::String(dtcg_type.to_owned()));
    if let Some(alias) = original_ref
        && alias != self_path
        && valid_paths.contains(alias)
    {
        tok.insert("$value".to_owned(), Value::String(format!("{{{alias}}}")));
    } else {
        tok.insert("$value".to_owned(), converted_val);
    }
    if let Some(desc) = description
        && !desc.trim().is_empty()
    {
        tok.insert(
            "$description".to_owned(),
            Value::String(desc.trim().to_owned()),
        );
    }
    Value::Object(tok)
}

fn convert_sd_value(
    path: &[String],
    raw: &Value,
    type_hint: Option<&str>,
) -> Option<(&'static str, Value)> {
    let name_hint = path.join("-");
    let hint = type_hint.map(str::to_ascii_lowercase);

    // Already a structured DTCG color or dimension object?
    if let Some(obj) = raw.as_object() {
        if obj.contains_key("colorSpace") && obj.contains_key("components") {
            return Some(("color", raw.clone()));
        }
        if obj.contains_key("value") && obj.contains_key("unit") {
            let unit = obj.get("unit").and_then(Value::as_str).unwrap_or("");
            if matches!(unit, "px" | "rem") {
                return Some(("dimension", raw.clone()));
            }
            if matches!(unit, "ms" | "s") {
                return Some(("duration", raw.clone()));
            }
        }
        return None;
    }

    if let Some(n) = raw.as_f64() {
        if !n.is_finite() {
            return None;
        }
        if matches!(hint.as_deref(), Some("fontweight" | "font-weight")) {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let w = n.round().clamp(1.0, 1000.0) as u16;
            return Some(("fontWeight", json!(w)));
        }
        if matches!(
            hint.as_deref(),
            Some("dimension" | "spacing" | "size" | "borderradius" | "borderwidth" | "fontsize")
        ) {
            return Some(("dimension", json!({ "value": n, "unit": "px" })));
        }
        return Some(("number", json!(n)));
    }

    if let Some(arr) = raw.as_array() {
        if arr.len() == 4 && arr.iter().all(Value::is_number) {
            let nums: Vec<f64> = arr.iter().filter_map(Value::as_f64).collect();
            if nums.len() == 4 && (0.0..=1.0).contains(&nums[0]) && (0.0..=1.0).contains(&nums[2]) {
                return Some(("cubicBezier", json!(nums)));
            }
        }
        if arr.iter().all(Value::is_string) {
            return Some(("fontFamily", raw.clone()));
        }
        return None;
    }

    let s = raw.as_str()?.trim();
    if s.is_empty() {
        return None;
    }

    match hint.as_deref() {
        Some("color") => parse_css_color(s).map(|v| ("color", v)),
        Some(
            "dimension" | "size" | "spacing" | "borderradius" | "border-radius" | "borderwidth"
            | "border-width" | "fontsize" | "font-size" | "letterspacing" | "letter-spacing",
        ) => parse_css_dimension(s)
            .or_else(|| {
                s.strip_suffix("em")
                    .and_then(|n| n.parse::<f64>().ok())
                    .map(|v| json!({ "value": v, "unit": "rem" }))
            })
            .map(|v| ("dimension", v)),
        Some("duration" | "time") => parse_css_duration(s).map(|v| ("duration", v)),
        Some("cubicbezier" | "cubic-bezier" | "easing") => {
            parse_css_cubic_bezier(s).map(|v| ("cubicBezier", v))
        }
        Some("fontfamily" | "font-family") => parse_css_font_family(s).map(|v| ("fontFamily", v)),
        Some("fontweight" | "font-weight") => parse_sd_font_weight(s).map(|v| ("fontWeight", v)),
        Some("shadow" | "boxshadow" | "box-shadow" | "elevation") => {
            parse_css_shadow(s).map(|v| ("shadow", v))
        }
        Some("number" | "opacity" | "lineheight" | "line-height") => {
            if let Ok(n) = s.parse::<f64>()
                && n.is_finite()
            {
                Some(("number", json!(n)))
            } else {
                parse_css_dimension(s).map(|v| ("dimension", v))
            }
        }
        _ => parse_typed_css_value(&name_hint, s, None, ImportOptions::default()),
    }
}

fn parse_sd_font_weight(s: &str) -> Option<Value> {
    if let Ok(w) = s.parse::<u16>()
        && (1..=1000).contains(&w)
    {
        return Some(json!(w));
    }
    let w = match s.to_ascii_lowercase().as_str() {
        "thin" | "hairline" => 100,
        "extra-light" | "ultra-light" => 200,
        "light" => 300,
        "normal" | "regular" => 400,
        "medium" => 500,
        "semi-bold" | "semibold" => 600,
        "bold" => 700,
        "extra-bold" | "ultra-bold" => 800,
        "black" | "heavy" => 900,
        _ => return None,
    };
    Some(json!(w))
}
