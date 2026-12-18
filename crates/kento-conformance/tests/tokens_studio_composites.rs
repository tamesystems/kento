//! Composite and typed values through Tokens Studio and back.
//!
//! Export writes Tokens Studio's own forms (a `typography` object of strings, a `boxShadow`
//! object or array with `x`/`y`/`type`, a `border` object), with a reference in each field
//! that is one; import reads them back into DTCG composites, and also reads the CSS text
//! earlier versions wrote. What comes back builds, and resolves to what the source resolves
//! to in every mode.

use kento_color::ColorValue;
use kento_compiler::{
    RootKey, build_targets, check_project, import_tokens_studio, import_tokens_studio_with,
};
use kento_core::{Config, FontWeightValue, TargetConfig};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

static DIR_ID: AtomicUsize = AtomicUsize::new(0);

/// A directory under the system temp dir, removed on drop.
struct Dir(PathBuf);

impl Dir {
    fn new(label: &str) -> Self {
        let id = DIR_ID.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "kento-composites-{label}-{}-{id}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn with_files(label: &str, files: &BTreeMap<PathBuf, String>) -> Self {
        let dir = Self::new(label);
        for (path, contents) in files {
            let dest = dir.0.join(path);
            std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
            std::fs::write(dest, contents).unwrap();
        }
        dir
    }

    /// `base` plus a `theme` axis of `light` (default, empty) and `dark`.
    fn themed(label: &str, base: &Value, dark: &Value) -> Self {
        let dir = Self::new(label);
        let resolver = json!({
            "version": "2025.10",
            "name": "composites",
            "sets": { "base": { "sources": [{ "$ref": "base.tokens.json" }] } },
            "modifiers": { "theme": { "default": "light", "contexts": {
                "light": [],
                "dark": [{ "$ref": "dark.tokens.json" }]
            } } },
            "resolutionOrder": [{ "$ref": "#/sets/base" }, { "$ref": "#/modifiers/theme" }]
        });
        std::fs::write(dir.0.join("system.resolver.json"), resolver.to_string()).unwrap();
        std::fs::write(dir.0.join("base.tokens.json"), base.to_string()).unwrap();
        std::fs::write(dir.0.join("dark.tokens.json"), dark.to_string()).unwrap();
        dir
    }
}

impl Dir {
    /// `base` plus a `theme` axis with these contexts, the first the default; `None` is a
    /// context with no sources of its own.
    fn contexts(label: &str, base: &Value, contexts: &[(&str, Option<Value>)]) -> Self {
        let dir = Self::new(label);
        let mut map = serde_json::Map::new();
        for (name, tokens) in contexts {
            let sources = tokens.as_ref().map_or_else(Vec::new, |tokens| {
                let file = format!("{name}.tokens.json");
                std::fs::write(dir.0.join(&file), tokens.to_string()).unwrap();
                vec![json!({ "$ref": file })]
            });
            map.insert((*name).to_owned(), Value::Array(sources));
        }
        let resolver = json!({
            "version": "2025.10",
            "name": "composites",
            "sets": { "base": { "sources": [{ "$ref": "base.tokens.json" }] } },
            "modifiers": { "theme": { "default": contexts[0].0, "contexts": map } },
            "resolutionOrder": [{ "$ref": "#/sets/base" }, { "$ref": "#/modifiers/theme" }]
        });
        std::fs::write(dir.0.join("system.resolver.json"), resolver.to_string()).unwrap();
        std::fs::write(dir.0.join("base.tokens.json"), base.to_string()).unwrap();
        dir
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn example(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples")
        .join(name)
}

/// The project at `at` as one Tokens Studio document, every mode, references kept.
fn export(at: &Path, root_key: Option<&str>) -> String {
    let (mut config, base_dir) = Config::load_or_discover(Some(at)).expect("load project");
    config.targets = BTreeMap::from([(
        "studio".to_owned(),
        TargetConfig {
            plugin: "tokens-studio".to_owned(),
            output: PathBuf::from("out/studio.json"),
            contexts: true,
            preserve_references: true,
            root_key: root_key.map(str::to_owned),
            ..TargetConfig::default()
        },
    )]);
    let check = check_project(&config, &base_dir, &BTreeMap::new()).expect("check project");
    assert_eq!(check.error_count(), 0, "{:?}", check.diagnostics);
    let build = build_targets(&config, &check, &base_dir).unwrap_or_else(|err| panic!("{err}"));
    assert_eq!(build.files.len(), 1);
    build.files[0].contents.clone()
}

/// Every token of one mode as it resolves: its typed value, defaults filled in.
fn resolved(at: &Path, theme: &str) -> BTreeMap<String, Value> {
    let (config, base_dir) = Config::load_or_discover(Some(at)).expect("load project");
    let contexts = BTreeMap::from([("theme".to_owned(), theme.to_owned())]);
    let check = check_project(&config, &base_dir, &contexts).expect("check project");
    assert_eq!(check.error_count(), 0, "{theme}: {:?}", check.diagnostics);
    check
        .resolved
        .iter()
        .map(|(path, token)| {
            let typed = token.typed.as_ref().map_or_else(
                || token.value.clone(),
                |typed| serde_json::to_value(typed).unwrap(),
            );
            (path.as_str().to_owned(), typed)
        })
        .collect()
}

/// The imported project builds with the targets it comes with.
fn builds(at: &Path) {
    let (config, base_dir) = Config::load_or_discover(Some(at)).expect("load project");
    assert!(!config.targets.is_empty());
    let check = check_project(&config, &base_dir, &BTreeMap::new()).expect("check project");
    assert_eq!(check.error_count(), 0, "{:?}", check.diagnostics);
    let build = build_targets(&config, &check, &base_dir).unwrap_or_else(|err| panic!("{err}"));
    assert_ne!(build.files.len(), 0);
}

fn as_color(value: &Value) -> Option<ColorValue> {
    value.get("colorSpace")?;
    serde_json::from_value(value.clone()).ok()
}

fn weight(value: &Value) -> Option<u16> {
    serde_json::from_value::<FontWeightValue>(value.clone())
        .ok()
        .map(FontWeightValue::to_numeric)
}

/// Whether two resolved values are one value. Three things the format does not keep apart
/// are taken as equal: a color and its nearest 8-bit sRGB color (a hex color is all the
/// format has), a named font weight and its number (`bold` is written as `700`), and a
/// font family that is one string with commas and the same names as a list.
fn same(a: &Value, b: &Value) -> bool {
    if let (Some(x), Some(y)) = (as_color(a), as_color(b)) {
        let (Ok(x_rgb), Ok(y_rgb)) = (x.to_srgb_gamut_mapped(), y.to_srgb_gamut_mapped()) else {
            return false;
        };
        let step = 0.5 / 255.0 + 1e-6;
        return x_rgb
            .iter()
            .zip(y_rgb)
            .all(|(p, q)| (p.clamp(0.0, 1.0) - q.clamp(0.0, 1.0)).abs() <= step)
            && (x.alpha - y.alpha).abs() <= step;
    }
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            (x.as_f64().unwrap() - y.as_f64().unwrap()).abs() <= 1e-12
        }
        (Value::String(_), Value::Number(_)) | (Value::Number(_), Value::String(_)) => {
            weight(a).is_some() && weight(a) == weight(b)
        }
        (Value::String(text), Value::Array(names)) | (Value::Array(names), Value::String(text)) => {
            let listed: Vec<&str> = text.split(',').map(str::trim).collect();
            names
                .iter()
                .map(Value::as_str)
                .eq(listed.into_iter().map(Some))
        }
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| same(p, q))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(key, p)| y.get(key).is_some_and(|q| same(p, q)))
        }
        _ => a == b,
    }
}

/// Every token of every mode of `back` is the token `source` has there.
fn assert_same_values(source: &Path, back: &Path, themes: &[&str]) -> usize {
    let mut compared = 0;
    for theme in themes {
        let (before, after) = (resolved(source, theme), resolved(back, theme));
        assert_eq!(
            before.keys().collect::<Vec<_>>(),
            after.keys().collect::<Vec<_>>(),
            "{theme}: token paths"
        );
        for (path, value) in &before {
            assert!(
                same(value, &after[path]),
                "{theme}: {path}\n source  {value}\n imported {}",
                after[path]
            );
            compared += 1;
        }
    }
    compared
}

/// Export, import, build, export again, and compare every mode with the source.
fn round_trip(
    label: &str,
    source: &Path,
    root_key: Option<&str>,
    themes: &[&str],
) -> (String, Dir) {
    let document = export(source, root_key);
    let key = root_key.map(|name| RootKey::new(name).unwrap());
    let imported = import_tokens_studio_with(&document, key.as_ref()).expect("import");
    let back = Dir::with_files(label, &imported.files);
    builds(&back.0);
    assert_same_values(source, &back.0, themes);
    assert_eq!(export(&back.0, root_key), document, "the second export");
    (document, back)
}

fn srgb(r: f64, g: f64, b: f64) -> Value {
    json!({ "colorSpace": "srgb", "components": [r, g, b] })
}

fn px(value: f64) -> Value {
    json!({ "value": value, "unit": "px" })
}

fn ms(value: f64) -> Value {
    json!({ "value": value, "unit": "ms" })
}

/// The primitives the composites below refer to.
fn primitives() -> Value {
    json!({
        "color": {
            "$type": "color",
            "ink": { "$value": srgb(0.0, 0.0, 0.0) },
            "brand": {
                "$root": { "$value": srgb(0.0, 0.2, 0.8) },
                "soft": { "$value": srgb(0.4, 0.6, 1.0) }
            },
            "shade": { "$value": { "colorSpace": "srgb", "components": [0, 0, 0], "alpha": 0.2 } }
        },
        "font": {
            "family": {
                "$type": "fontFamily",
                "sans": { "$value": ["Inter", "system-ui", "sans-serif"] },
                "mono": { "$value": "JetBrains Mono" }
            },
            "weight": {
                "$type": "fontWeight",
                "medium": { "$value": 500 },
                "strong": { "$value": "bold" }
            },
            "size": {
                "$type": "dimension",
                "md": { "$value": px(14.0) },
                "lg": { "$value": { "value": 1.5, "unit": "rem" } }
            }
        },
        "motion": {
            "fast": { "$type": "duration", "$value": ms(150.0) },
            "slow": { "$type": "duration", "$value": { "value": 0.5, "unit": "s" } },
            "ease": { "$type": "cubicBezier", "$value": [0.2, 0, 0, 1] },
            "spring": { "$type": "cubicBezier", "$value": [0.5, -0.5, 0.5, 1.5] }
        }
    })
}

fn merged(mut base: Value, more: Value) -> Value {
    let (Value::Object(base_map), Value::Object(more)) = (&mut base, more) else {
        panic!("objects");
    };
    base_map.extend(more);
    base
}

fn light_of(document: &str) -> Value {
    serde_json::from_str::<Value>(document).unwrap()["light"].clone()
}

fn imported_file(back: &Dir, set: &str) -> Value {
    let text = std::fs::read_to_string(back.0.join(format!("tokens/{set}.tokens.json"))).unwrap();
    serde_json::from_str(&text).unwrap()
}

#[test]
#[allow(clippy::too_many_lines)]
fn typography_round_trips_with_its_references_in_every_mode() {
    let base = merged(
        primitives(),
        json!({ "text": { "$type": "typography",
            "body": { "$value": {
                "fontFamily": "{font.family.sans}",
                "fontSize": "{font.size.md}",
                "fontWeight": "{font.weight.medium}",
                "lineHeight": 1.4,
                "letterSpacing": px(0.5)
            } },
            // No letter spacing, a named weight, a family that is one name.
            "code": { "$value": {
                "fontFamily": "JetBrains Mono",
                "fontSize": px(12.0),
                "fontWeight": "semi-bold",
                "lineHeight": 1.25
            } },
            "title": { "$value": {
                "fontFamily": ["Inter", "sans-serif"],
                "fontSize": { "value": 1.5, "unit": "rem" },
                "fontWeight": "{font.weight.strong}",
                "lineHeight": 1.1,
                "letterSpacing": px(-0.25)
            } },
            "same": { "$value": "{text.body}" }
        } }),
    );
    let dark = json!({
        // `body` follows this through its reference and is not restated.
        "font": { "size": { "md": { "$type": "dimension", "$value": px(16.0) } } },
        "text": { "$type": "typography",
            // A literal change: written whole.
            "code": { "$value": {
                "fontFamily": "{font.family.mono}",
                "fontSize": px(13.0),
                "fontWeight": 400,
                "lineHeight": 1.25
            } }
        }
    });
    let source = Dir::themed("typography", &base, &dark);
    let (document, back) = round_trip(
        "typography-back",
        &source.0,
        Some("DEFAULT"),
        &["light", "dark"],
    );
    let light = light_of(&document);
    assert_eq!(light["text"]["body"]["type"], "typography");
    assert_eq!(
        light["text"]["body"]["value"],
        json!({
            "fontFamily": "{font.family.sans}",
            "fontWeight": "{font.weight.medium}",
            "fontSize": "{font.size.md}",
            "lineHeight": "140%",
            "letterSpacing": "0.5px"
        })
    );
    assert_eq!(
        light["text"]["code"]["value"],
        json!({
            "fontFamily": "JetBrains Mono",
            "fontWeight": "600",
            "fontSize": "12px",
            "lineHeight": "125%",
            "letterSpacing": "0px"
        })
    );
    assert_eq!(
        light["text"]["title"]["value"]["fontFamily"],
        "Inter, sans-serif"
    );
    assert_eq!(light["text"]["title"]["value"]["fontSize"], "1.5rem");
    assert_eq!(light["text"]["title"]["value"]["lineHeight"], "110%");
    assert_eq!(light["text"]["title"]["value"]["letterSpacing"], "-0.25px");
    assert_eq!(light["text"]["same"]["value"], "{text.body}");
    assert_eq!(
        light["font"]["family"]["sans"]["value"],
        "Inter, system-ui, sans-serif"
    );
    assert_eq!(light["font"]["weight"]["strong"]["value"], "700");

    let doc: Value = serde_json::from_str(&document).unwrap();
    let dark_text = doc["dark"]["text"].as_object().unwrap();
    assert_eq!(dark_text.keys().collect::<Vec<_>>(), ["code"], "{document}");
    assert_eq!(
        dark_text["code"]["value"]["fontFamily"],
        "{font.family.mono}"
    );
    assert_eq!(dark_text["code"]["value"]["fontSize"], "13px");

    // What came back is DTCG, references and all.
    let tokens = imported_file(&back, "light");
    assert_eq!(
        tokens["text"]["body"]["$value"],
        json!({
            "fontFamily": "{font.family.sans}",
            "fontSize": "{font.size.md}",
            "fontWeight": "{font.weight.medium}",
            "lineHeight": 1.4,
            "letterSpacing": px(0.5)
        })
    );
    assert_eq!(tokens["text"]["code"]["$value"]["fontWeight"], json!(600));
    assert_eq!(
        tokens["text"]["title"]["$value"]["fontFamily"],
        json!(["Inter", "sans-serif"])
    );
    assert_eq!(
        tokens["font"]["family"]["sans"]["$value"],
        json!(["Inter", "system-ui", "sans-serif"])
    );
    assert_eq!(tokens["font"]["weight"]["medium"]["$value"], json!(500));
    // And the reference is live: dark's body has dark's size.
    assert_eq!(
        resolved(&back.0, "dark")["text.body"]["value"]["fontSize"],
        px(16.0)
    );
    assert_eq!(
        resolved(&back.0, "light")["text.body"]["value"]["fontSize"],
        px(14.0)
    );
}

#[test]
fn shadows_round_trip_as_objects_and_lists_with_their_references() {
    let base = merged(
        primitives(),
        json!({ "shadow": { "$type": "shadow",
            "card": { "$value": {
                "color": "{color.shade}", "offsetX": px(0.0), "offsetY": px(2.0), "blur": px(8.0), "spread": px(0.0)
            } },
            // No spread, no inset.
            "flat": { "$value": { "color": srgb(0.2, 0.2, 0.2), "offsetX": px(1.0), "offsetY": px(1.0), "blur": px(0.0) } },
            "deep": { "$value": [
                { "color": srgb(1.0, 1.0, 1.0), "offsetX": px(0.0), "offsetY": px(-1.0), "blur": px(0.0), "spread": px(0.0), "inset": true },
                { "color": "{color.brand.$root}", "offsetX": px(0.0), "offsetY": { "value": 0.5, "unit": "rem" }, "blur": px(24.0), "spread": px(-4.0) }
            ] }
        } }),
    );
    let dark = json!({
        // `card` follows the shade; `deep` follows the brand.
        "color": { "$type": "color",
            "shade": { "$value": { "colorSpace": "srgb", "components": [0, 0, 0], "alpha": 0.6 } },
            "brand": { "$root": { "$value": srgb(0.4, 0.6, 1.0) } }
        },
        "shadow": { "$type": "shadow",
            "flat": { "$value": { "color": "{color.brand.$root}", "offsetX": px(1.0), "offsetY": px(1.0), "blur": px(0.0), "inset": true } }
        }
    });
    let source = Dir::themed("shadow", &base, &dark);
    let (document, back) = round_trip(
        "shadow-back",
        &source.0,
        Some("DEFAULT"),
        &["light", "dark"],
    );
    let light = light_of(&document);
    assert_eq!(light["shadow"]["card"]["type"], "boxShadow");
    assert_eq!(
        light["shadow"]["card"]["value"],
        json!({ "x": "0px", "y": "2px", "blur": "8px", "spread": "0px", "color": "{color.shade}", "type": "dropShadow" })
    );
    assert_eq!(
        light["shadow"]["flat"]["value"],
        json!({ "x": "1px", "y": "1px", "blur": "0px", "spread": "0px", "color": "#333333", "type": "dropShadow" })
    );
    assert_eq!(
        light["shadow"]["deep"]["value"],
        json!([
            { "x": "0px", "y": "-1px", "blur": "0px", "spread": "0px", "color": "#ffffff", "type": "innerShadow" },
            { "x": "0px", "y": "0.5rem", "blur": "24px", "spread": "-4px", "color": "{color.brand.DEFAULT}", "type": "dropShadow" }
        ])
    );
    assert_eq!(light["color"]["shade"]["value"], "#00000033");

    let doc: Value = serde_json::from_str(&document).unwrap();
    let dark_shadows = doc["dark"]["shadow"].as_object().unwrap();
    assert_eq!(
        dark_shadows.keys().collect::<Vec<_>>(),
        ["flat"],
        "{document}"
    );
    assert_eq!(
        dark_shadows["flat"]["value"]["color"],
        "{color.brand.DEFAULT}"
    );
    assert_eq!(dark_shadows["flat"]["value"]["type"], "innerShadow");

    let tokens = imported_file(&back, "light");
    assert_eq!(tokens["shadow"]["card"]["$type"], "shadow");
    assert_eq!(
        tokens["shadow"]["card"]["$value"],
        json!({ "color": "{color.shade}", "offsetX": px(0.0), "offsetY": px(2.0), "blur": px(8.0), "spread": px(0.0) })
    );
    let deep = tokens["shadow"]["deep"]["$value"].as_array().unwrap();
    assert_eq!(deep[0]["inset"], true);
    assert!(deep[1].get("inset").is_none());
    assert_eq!(deep[1]["color"], "{color.brand.$root}");
    assert_eq!(deep[1]["offsetY"], json!({ "value": 0.5, "unit": "rem" }));
    let dark_tokens = imported_file(&back, "dark");
    assert_eq!(
        dark_tokens["shadow"]["flat"]["$value"]["color"],
        "{color.brand.$root}"
    );
    assert_eq!(dark_tokens["shadow"]["flat"]["$value"]["inset"], true);
}

#[test]
#[allow(clippy::too_many_lines)]
fn borders_transitions_curves_gradients_and_strokes_round_trip() {
    let base = merged(
        primitives(),
        json!({
            "border": { "$type": "border",
                "thin": { "$value": { "color": "{color.ink}", "width": px(1.0), "style": "solid" } },
                "dash": { "$value": {
                    "color": srgb(0.8, 0.0, 0.0),
                    "width": "{font.size.md}",
                    "style": { "dashArray": [px(2.0), { "value": 0.25, "unit": "rem" }], "lineCap": "round" }
                } }
            },
            "transition": { "$type": "transition",
                "quick": { "$value": { "duration": "{motion.fast}", "delay": ms(0.0), "timingFunction": "{motion.ease}" } },
                // No delay.
                "plain": { "$value": { "duration": { "value": 0.2, "unit": "s" }, "timingFunction": [0, 0, 1, 1] } },
                "pinned": { "$value": { "duration": "{motion.fast}", "delay": ms(50.0), "timingFunction": [0.4, 0, 0.2, 1] } }
            },
            "gradient": { "$type": "gradient",
                "fade": { "$value": [
                    { "color": srgb(0.0, 0.0, 1.0), "position": 0 },
                    { "color": srgb(1.0, 0.0, 0.0), "position": 0.3 },
                    { "color": { "colorSpace": "srgb", "components": [1, 1, 1], "alpha": 0.4 }, "position": 0.875 },
                    { "color": srgb(0.0, 0.0, 0.0), "position": 1 }
                ] }
            },
            "stroke": { "$type": "strokeStyle",
                "line": { "$value": "dotted" },
                "custom": { "$value": { "dashArray": [px(1.0), px(3.0)], "lineCap": "butt" } }
            }
        }),
    );
    let dark = json!({
        "motion": { "fast": { "$type": "duration", "$value": ms(300.0) } },
        "transition": { "$type": "transition",
            // The value its reference gave in light, as a literal: it must not follow.
            "pinned": { "$value": { "duration": ms(150.0), "delay": ms(50.0), "timingFunction": [0.4, 0, 0.2, 1] } }
        },
        "border": { "$type": "border",
            "thin": { "$value": { "color": "{color.brand.soft}", "width": px(2.0), "style": "dashed" } }
        }
    });
    let source = Dir::themed("others", &base, &dark);
    let (document, back) = round_trip(
        "others-back",
        &source.0,
        Some("DEFAULT"),
        &["light", "dark"],
    );
    let light = light_of(&document);
    assert_eq!(light["border"]["thin"]["type"], "border");
    assert_eq!(
        light["border"]["thin"]["value"],
        json!({ "color": "{color.ink}", "width": "1px", "style": "solid" })
    );
    assert_eq!(
        light["border"]["dash"]["value"],
        json!({
            "color": "#cc0000",
            "width": "{font.size.md}",
            "style": { "dashArray": ["2px", "0.25rem"], "lineCap": "round" }
        })
    );
    assert_eq!(light["transition"]["quick"]["type"], "transition");
    assert_eq!(
        light["transition"]["quick"]["value"],
        json!({ "duration": "{motion.fast}", "delay": "0ms", "timingFunction": "{motion.ease}" })
    );
    assert_eq!(
        light["transition"]["plain"]["value"],
        json!({ "duration": "0.2s", "delay": "0ms", "timingFunction": [0.0, 0.0, 1.0, 1.0] })
    );
    assert_eq!(light["motion"]["ease"]["type"], "cubicBezier");
    assert_eq!(
        light["motion"]["ease"]["value"],
        json!([0.2, 0.0, 0.0, 1.0])
    );
    assert_eq!(
        light["motion"]["spring"]["value"],
        json!([0.5, -0.5, 0.5, 1.5])
    );
    assert_eq!(light["motion"]["slow"]["value"], "0.5s");
    assert_eq!(
        light["gradient"]["fade"]["value"],
        "linear-gradient(#0000ff 0%, #ff0000 30%, #ffffff66 87.5%, #000000 100%)"
    );
    assert_eq!(light["stroke"]["line"]["value"], "dotted");
    assert_eq!(
        light["stroke"]["custom"]["value"],
        json!({ "dashArray": ["1px", "3px"], "lineCap": "butt" })
    );

    let doc: Value = serde_json::from_str(&document).unwrap();
    assert_eq!(
        doc["dark"]["transition"]
            .as_object()
            .unwrap()
            .keys()
            .collect::<Vec<_>>(),
        ["pinned"],
        "{document}"
    );
    assert_eq!(
        doc["dark"]["transition"]["pinned"]["value"]["duration"],
        "150ms"
    );
    assert_eq!(
        doc["dark"]["border"]["thin"]["value"],
        json!({ "color": "{color.brand.soft}", "width": "2px", "style": "dashed" })
    );

    let tokens = imported_file(&back, "light");
    assert_eq!(
        tokens["transition"]["quick"]["$value"],
        json!({ "duration": "{motion.fast}", "delay": ms(0.0), "timingFunction": "{motion.ease}" })
    );
    assert_eq!(
        tokens["motion"]["ease"]["$value"],
        json!([0.2, 0.0, 0.0, 1.0])
    );
    assert_eq!(
        tokens["border"]["dash"]["$value"]["width"],
        "{font.size.md}"
    );
    assert_eq!(
        tokens["border"]["dash"]["$value"]["style"],
        json!({ "dashArray": [px(2.0), { "value": 0.25, "unit": "rem" }], "lineCap": "round" })
    );
    let stops = tokens["gradient"]["fade"]["$value"].as_array().unwrap();
    assert_eq!(stops.len(), 4);
    assert_eq!(stops[1]["position"], json!(0.3));
    assert_eq!(stops[2]["position"], json!(0.875));
    // Dark's quick transition follows dark's duration; the pinned one stays.
    let in_dark = resolved(&back.0, "dark");
    assert_eq!(in_dark["transition.quick"]["value"]["duration"], ms(300.0));
    assert_eq!(in_dark["transition.pinned"]["value"]["duration"], ms(150.0));
}

/// Without a root key and without kept references the values are the same forms, resolved.
#[test]
fn composites_are_written_resolved_when_references_are_not_kept() {
    let tokens = json!({
        "ink": { "$type": "color", "$value": srgb(0.0, 0.0, 0.0) },
        "size": { "$type": "dimension", "$value": px(14.0) },
        "text": { "$type": "typography", "$value": {
            "fontFamily": ["Inter", "sans-serif"], "fontSize": "{size}", "fontWeight": 500, "lineHeight": 1.5
        } },
        "ring": { "$type": "shadow", "$value": {
            "color": "{ink}", "offsetX": px(0.0), "offsetY": px(0.0), "blur": px(0.0), "spread": px(2.0)
        } }
    })
    .to_string();
    let run = |keep: bool| -> Value {
        let out: Value =
            serde_json::from_str(&kento_wasm::export_tokens_studio_json(&tokens, keep)).unwrap();
        assert_eq!(out["ok"], true, "{out}");
        serde_json::from_str::<Value>(out["output"].as_str().unwrap()).unwrap()["global"].clone()
    };
    let plain = run(false);
    assert_eq!(
        plain["text"]["value"],
        json!({ "fontFamily": "Inter, sans-serif", "fontWeight": "500", "fontSize": "14px", "lineHeight": "150%", "letterSpacing": "0px" })
    );
    assert_eq!(plain["ring"]["value"]["color"], "#000000");
    let kept = run(true);
    assert_eq!(kept["text"]["value"]["fontSize"], "{size}");
    assert_eq!(kept["ring"]["value"]["color"], "{ink}");
}

/// The CSS text versions up to 0.4 wrote for these tokens still imports, into the same
/// project (letter spacing, which that text never held, apart).
#[test]
fn css_text_from_earlier_exports_still_imports() {
    let legacy = include_str!("fixtures/tokens_studio_legacy/basic-css-text.json");
    assert!(legacy.contains("\"500 14px/1.4 Inter, system-ui, sans-serif\""));
    assert!(legacy.contains("\"0px 2px 8px 0px color(srgb 0 0 0 / 0.12)\""));
    assert!(legacy.contains("\"150ms cubic-bezier(0.2, 0, 0, 1) 0ms\""));
    let key = RootKey::new("DEFAULT").unwrap();
    let imported = import_tokens_studio_with(legacy, Some(&key)).expect("import");
    let back = Dir::with_files("legacy", &imported.files);
    builds(&back.0);
    let compared = assert_same_values(&example("basic"), &back.0, &["light", "dark"]);
    assert_eq!(compared, 38);
    let tokens = imported_file(&back, "light");
    assert_eq!(
        tokens["typography"]["label"]["$value"],
        json!({
            "fontFamily": ["Inter", "system-ui", "sans-serif"],
            "fontSize": px(14.0),
            "fontWeight": 500,
            "lineHeight": 1.4
        })
    );
    assert_eq!(
        tokens["motion"]["easing"]["standard"]["$value"],
        json!([0.2, 0.0, 0.0, 1.0])
    );
    assert_eq!(tokens["font"]["weight"]["medium"]["$value"], json!(500));

    // Each form on its own, with what the text does not say left to the defaults.
    let document = json!({ "global": {
        "shadow": {
            "one": { "value": "inset 1px 2px 3px 4px #ff0000", "type": "boxShadow" },
            "two": { "value": "0px 1px 2px 0px rgb(0 0 0 / 0.5), 0px 4px 8px -2px #00000080", "type": "boxShadow" }
        },
        "border": { "value": "2px dashed #00ff00", "type": "border" },
        "curve": { "value": "cubic-bezier(0.5, -0.5, 0.5, 1.5)", "type": "cubicBezier" },
        "move": { "value": "0.2s cubic-bezier(0, 0, 1, 1) 50ms", "type": "transition" },
        "fade": { "value": "linear-gradient(#ff0000 0%, rgb(0 0 255) 62.5%, #000000 100%)", "type": "gradient" },
        "text": { "value": "700 1.5rem/1.2 \"Segoe UI\", sans-serif", "type": "typography" },
        // Not one of the forms: kept as written, for the check to report.
        "turn": { "value": "linear-gradient(90deg, #ff0000 0%, #0000ff 100%)", "type": "gradient" },
        "odd": { "value": "bold 14px Inter", "type": "typography" }
    } })
    .to_string();
    let imported = import_tokens_studio(&document).expect("import");
    let tokens: Value =
        serde_json::from_str(&imported.files[Path::new("tokens/global.tokens.json")]).unwrap();
    assert_eq!(tokens["shadow"]["one"]["$value"]["inset"], true);
    assert_eq!(tokens["shadow"]["one"]["$value"]["spread"], px(4.0));
    assert_eq!(
        tokens["shadow"]["two"]["$value"].as_array().unwrap().len(),
        2
    );
    assert_eq!(tokens["border"]["$value"]["width"], px(2.0));
    assert_eq!(tokens["border"]["$value"]["style"], "dashed");
    assert_eq!(tokens["curve"]["$value"], json!([0.5, -0.5, 0.5, 1.5]));
    assert_eq!(
        tokens["move"]["$value"]["duration"],
        json!({ "value": 0.2, "unit": "s" })
    );
    assert_eq!(tokens["move"]["$value"]["delay"], ms(50.0));
    assert_eq!(tokens["fade"]["$value"][1]["position"], json!(0.625));
    assert_eq!(
        tokens["text"]["$value"]["fontFamily"],
        json!(["Segoe UI", "sans-serif"])
    );
    assert_eq!(
        tokens["text"]["$value"]["fontSize"],
        json!({ "value": 1.5, "unit": "rem" })
    );
    assert_eq!(tokens["text"]["$value"]["fontWeight"], json!(700));
    assert_eq!(
        tokens["turn"]["$value"],
        "linear-gradient(90deg, #ff0000 0%, #0000ff 100%)"
    );
    assert_eq!(tokens["odd"]["$value"], "bold 14px Inter");
}

/// A document as Tokens Studio itself writes one: style names for weights, a percentage
/// or pixels for line height, `x`/`y` and `innerShadow` for shadows.
#[test]
fn a_document_written_by_tokens_studio_imports_to_a_project_that_builds() {
    let document = json!({ "global": {
        "fontFamilies": { "body": { "value": "Inter", "type": "fontFamilies" } },
        "fontWeights": {
            "regular": { "value": "Regular", "type": "fontWeights" },
            "semi": { "value": "Semi Bold", "type": "fontWeights" },
            "number": { "value": 300, "type": "fontWeights" }
        },
        "brand": { "value": "#3366ff", "type": "color" },
        "heading": { "type": "typography", "value": {
            "fontFamily": "{fontFamilies.body}",
            "fontWeight": "{fontWeights.semi}",
            "fontSize": "24",
            "lineHeight": "150%",
            "letterSpacing": "0"
        } },
        "caption": { "type": "typography", "value": {
            "fontFamily": "Inter, Arial",
            "fontWeight": "Bold",
            "fontSize": "12px",
            "lineHeight": "18px"
        } },
        "elevation": { "type": "boxShadow", "value": [
            { "x": "0", "y": "1", "blur": "2", "spread": "0", "color": "#0000001a", "type": "dropShadow" },
            { "x": 0, "y": 0, "blur": 0, "spread": 1, "color": "{brand}", "type": "innerShadow" }
        ] },
        "outline": { "type": "border", "value": { "color": "{brand}", "width": "2", "style": "solid" } }
    },
    "$themes": [{ "id": "light", "name": "light", "selectedTokenSets": { "global": "enabled" } }],
    "$metadata": { "tokenSetOrder": ["global"] } })
    .to_string();
    let imported = import_tokens_studio(&document).expect("import");
    let back = Dir::with_files("native", &imported.files);
    builds(&back.0);
    let tokens = imported_file(&back, "global");
    assert_eq!(tokens["fontWeights"]["regular"]["$value"], "regular");
    assert_eq!(tokens["fontWeights"]["semi"]["$value"], "semi-bold");
    assert_eq!(tokens["fontWeights"]["number"]["$value"], json!(300));
    assert_eq!(
        tokens["heading"]["$value"],
        json!({
            "fontFamily": "{fontFamilies.body}",
            "fontWeight": "{fontWeights.semi}",
            "fontSize": px(24.0),
            "lineHeight": 1.5,
            "letterSpacing": px(0.0)
        })
    );
    assert_eq!(
        tokens["caption"]["$value"]["fontFamily"],
        json!(["Inter", "Arial"])
    );
    assert_eq!(tokens["caption"]["$value"]["fontWeight"], "bold");
    assert_eq!(tokens["caption"]["$value"]["lineHeight"], json!(1.5));
    let layers = tokens["elevation"]["$value"].as_array().unwrap();
    assert_eq!(layers[0]["offsetY"], px(1.0));
    assert!(layers[0].get("type").is_none() && layers[0].get("inset").is_none());
    assert_eq!(layers[1]["inset"], true);
    assert_eq!(layers[1]["color"], "{brand}");
    assert_eq!(layers[1]["spread"], px(1.0));
    assert_eq!(tokens["outline"]["$value"]["width"], px(2.0));
    let values = resolved(&back.0, "light");
    assert_eq!(values["heading"]["value"]["fontWeight"], "semi-bold");
}

/// The two vendored examples that the default export fails on, end to end.
#[test]
fn basic_and_visa_nova_export_import_build_and_resolve_to_the_same_values() {
    let basic = example("basic");
    let (document, _back) = round_trip("basic-back", &basic, Some("DEFAULT"), &["light", "dark"]);
    let light = light_of(&document);
    assert_eq!(
        light["typography"]["label"]["value"]["fontFamily"],
        "{font.family.sans}"
    );
    assert_eq!(
        light["elevation"]["card"]["value"]["color"],
        "{color.shadow.ambient}"
    );
    assert_eq!(
        light["transition"]["interactive"]["value"]["duration"],
        "{motion.duration.fast}"
    );

    let nova = example("real-world/visa-nova/visa-nova.resolver.json");
    let (document, _back) = round_trip(
        "nova-back",
        &nova,
        Some("DEFAULT"),
        &["light", "dark", "hybrid"],
    );
    assert!(document.contains("\"boxShadow\"") && document.contains("\"fontWeights\""));
}

// ---------------------------------------------------------------------------------------------
// Review of the composite work: one test for each reproduction
// ---------------------------------------------------------------------------------------------

fn import_plain(document: &str, label: &str) -> Dir {
    let imported = import_tokens_studio(document).expect("import");
    Dir::with_files(label, &imported.files)
}

/// The error diagnostics of the default context, as text.
fn check_errors(at: &Path) -> Vec<String> {
    let (config, base_dir) = Config::load_or_discover(Some(at)).expect("load project");
    let check = check_project(&config, &base_dir, &BTreeMap::new()).expect("check project");
    check
        .diagnostics
        .iter()
        .filter(|d| d.severity == kento_core::Severity::Error)
        .map(ToString::to_string)
        .collect()
}

fn num(value: f64) -> Value {
    json!({ "$type": "number", "$value": value })
}

/// R1 (`themeonly`, Primer's split border-width file). A mode whose every token is the
/// default set's has no set to write, and is still there to select after import.
#[test]
fn a_mode_that_inherits_every_token_is_still_a_mode_after_import() {
    let base = json!({ "borderWidth": { "$type": "dimension",
        "thin": { "$value": px(1.0) },
        "default": { "$value": "{borderWidth.thin}" }
    } });
    let source = Dir::contexts(
        "theme-only",
        &base,
        &[
            ("light", None),
            ("dark", Some(json!({}))),
            ("dark-hc", None),
            ("light-hc", None),
        ],
    );
    let themes = ["light", "dark", "dark-hc", "light-hc"];
    let document = export(&source.0, None);
    let doc: Value = serde_json::from_str(&document).unwrap();
    assert_eq!(
        doc["$metadata"]["tokenSetOrder"],
        json!(["light"]),
        "{document}"
    );
    assert!(doc.get("dark").is_none(), "{document}");
    let listed: Vec<&str> = doc["$themes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|theme| {
            assert_eq!(theme["selectedTokenSets"], json!({ "light": "enabled" }));
            theme["name"].as_str().unwrap()
        })
        .collect();
    assert_eq!(listed, ["light", "dark", "dark-hc", "light-hc"]);

    let imported = import_tokens_studio(&document).expect("import");
    assert_eq!(imported.modes_imported, 4);
    assert_eq!(imported.sets_imported, 1);
    let resolver: Value =
        serde_json::from_str(&imported.files[Path::new("system.resolver.json")]).unwrap();
    let mut contexts: Vec<&String> = resolver["modifiers"]["theme"]["contexts"]
        .as_object()
        .unwrap()
        .keys()
        .collect();
    contexts.sort();
    assert_eq!(contexts, ["dark", "dark-hc", "light", "light-hc"]);
    let back = Dir::with_files("theme-only-back", &imported.files);
    builds(&back.0);
    assert_eq!(assert_same_values(&source.0, &back.0, &themes), 8);
    assert_eq!(export(&back.0, None), document);

    // One mode with something of its own does not cost the others their place.
    let source = Dir::contexts(
        "theme-some",
        &base,
        &[
            ("light", None),
            ("dark", None),
            (
                "wide",
                Some(
                    json!({ "borderWidth": { "thin": { "$type": "dimension", "$value": px(2.0) } } }),
                ),
            ),
        ],
    );
    let document = export(&source.0, None);
    let imported = import_tokens_studio(&document).expect("import");
    assert_eq!(imported.modes_imported, 3);
    let back = Dir::with_files("theme-some-back", &imported.files);
    assert_same_values(&source.0, &back.0, &["light", "dark", "wide"]);
    assert_eq!(
        resolved(&back.0, "wide")["borderWidth.default"]["value"],
        px(2.0)
    );
}

/// C1 (`pin`, `typechange`, Geist's teal). What a mode's own sources set is the mode's,
/// whatever it is written as; what they do not set is inherited.
#[test]
fn a_mode_keeps_what_its_sources_set_and_inherits_what_they_do_not() {
    let oklch = |chroma: f64| {
        json!({ "$type": "color", "$value": {
        "colorSpace": "oklch", "components": [0.6492, chroma, 181.95]
    } })
    };
    let base = json!({
        // Two chromas, one hex.
        "teal": oklch(0.1572),
        // Dark restates this very value.
        "same": num(1.0),
        // Dark gives it another type, written with the same text.
        "x": { "$type": "dimension", "$value": px(2.0) },
        // Dark changes only the description.
        "noted": { "$type": "number", "$value": 3, "$description": "light" },
        // Dark restates the reference: the same either way.
        "ref": { "$type": "number", "$value": "{same}" },
        // Dark says nothing about these.
        "free": num(5.0),
        "follows": { "$type": "number", "$value": "{free}" }
    });
    let dark = json!({
        "teal": oklch(0.1403),
        "same": num(1.0),
        "x": { "$type": "fontFamily", "$value": "2px" },
        "noted": { "$type": "number", "$value": 3, "$description": "dark" },
        "ref": { "$type": "number", "$value": "{same}" }
    });
    let source = Dir::themed("provenance", &base, &dark);
    let document = export(&source.0, None);
    let doc: Value = serde_json::from_str(&document).unwrap();
    assert_eq!(
        doc["light"]["teal"]["value"], doc["dark"]["teal"]["value"],
        "{document}"
    );
    assert_eq!(doc["light"]["teal"]["value"], "#00a995");
    assert_eq!(
        doc["dark"].as_object().unwrap().keys().collect::<Vec<_>>(),
        ["noted", "same", "teal", "x"],
        "{document}"
    );
    assert_eq!(doc["dark"]["same"]["value"], json!(1.0));
    assert_eq!(
        doc["dark"]["x"],
        json!({ "value": "2px", "type": "fontFamilies" })
    );
    assert_eq!(
        doc["light"]["x"],
        json!({ "value": "2px", "type": "dimension" })
    );
    assert_eq!(doc["dark"]["noted"]["description"], "dark");

    let back = import_plain(&document, "provenance-back");
    builds(&back.0);
    let before = resolved(&back.0, "dark");
    assert_eq!(before["x"], json!({ "kind": "fontFamily", "value": "2px" }));
    assert_eq!(resolved(&back.0, "light")["x"]["kind"], "dimension");

    // Change the default set's values after import: dark keeps every one it set itself,
    // and follows the ones it did not.
    let file = back.0.join("tokens/light.tokens.json");
    let mut tokens: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    tokens["teal"]["$value"] = srgb(1.0, 0.0, 0.0);
    tokens["same"]["$value"] = json!(10);
    tokens["noted"]["$value"] = json!(30);
    tokens["free"]["$value"] = json!(50);
    std::fs::write(&file, tokens.to_string()).unwrap();
    let (light, dark) = (resolved(&back.0, "light"), resolved(&back.0, "dark"));
    assert_eq!(light["same"]["value"], json!(10.0));
    assert_eq!(light["ref"]["value"], json!(10.0));
    for path in ["teal", "same", "noted", "x"] {
        assert_eq!(dark[path], before[path], "{path} followed the default set");
    }
    assert_eq!(dark["ref"]["value"], json!(1.0));
    assert_eq!(dark["free"]["value"], json!(50.0));
    assert_eq!(dark["follows"]["value"], json!(50.0));

    // Geist's dark theme sets a teal that has the default's hex.
    let geist = export(
        &example("real-world/vercel-geist/vercel-geist.resolver.json"),
        None,
    );
    let doc: Value = serde_json::from_str(&geist).unwrap();
    let (light, dark) = (
        &doc["light"]["color"]["teal"]["700"],
        &doc["dark"]["color"]["teal"]["700"],
    );
    assert!(light["value"].is_string(), "{light}");
    assert_eq!(light, dark);
}

/// C2 (`height`, `refs`, `foreign`). Tokens Studio's line height is pixels unless it says
/// percent; DTCG's is a multiple.
#[test]
fn a_line_height_keeps_its_scale_both_ways() {
    let native = |font_size: Value, line_height: Value| {
        json!({ "type": "typography", "value": {
            "fontFamily": "Inter", "fontWeight": "400", "fontSize": font_size, "lineHeight": line_height
        } })
    };
    let document = json!({ "global": {
        "size": { "type": "fontSizes", "value": "1rem" },
        "sixteen": { "type": "fontSizes", "value": "16px" },
        "viaSize": { "type": "fontSizes", "value": "{sixteen}" },
        // A font size that is a reference is the size it comes to.
        "sized": native(json!("{viaSize}"), json!("24")),
        "bare": native(json!("16px"), json!("24")),
        "number": native(json!("16"), json!(24)),
        "pixels": native(json!(16), json!("24px")),
        "percent": native(json!("16px"), json!("150%")),
        // Pixels with nothing to divide by: not a multiple, and not guessed to be one.
        "unknown": native(json!("{size}"), json!("24")),
        "unknownNumber": native(json!("{size}"), json!(24)),
        "rem": native(json!("1rem"), json!("24")),
        // DTCG's own form: a multiple.
        "dtcg": { "$type": "typography", "$value": {
            "fontFamily": "Inter", "fontWeight": 400, "fontSize": px(16.0), "lineHeight": 1.5
        } }
    } })
    .to_string();
    let back = import_plain(&document, "height");
    let tokens = imported_file(&back, "global");
    for name in ["bare", "number", "pixels", "percent", "dtcg", "sized"] {
        assert_eq!(tokens[name]["$value"]["lineHeight"], json!(1.5), "{name}");
    }
    assert_eq!(tokens["sized"]["$value"]["fontSize"], "{viaSize}");
    assert_eq!(tokens["unknown"]["$value"]["lineHeight"], "24");
    assert_eq!(tokens["unknownNumber"]["$value"]["lineHeight"], "24px");
    assert_eq!(tokens["rem"]["$value"]["lineHeight"], "24");
    let errors = check_errors(&back.0);
    assert_eq!(errors.len(), 3, "{errors:?}");
    for name in ["unknown", "unknownNumber", "rem"] {
        assert!(
            errors
                .iter()
                .any(|e| e.contains(&format!("token: {name})"))),
            "{name}: {errors:?}"
        );
    }

    // The probe itself: 24px on 16px type stays 24px, as 150%.
    let probe = r#"{"global":{"bare":{"type":"typography","value":{"fontFamily":"Inter","fontWeight":"400","fontSize":"16px","lineHeight":"24"}}}}"#;
    let back = import_plain(probe, "height-probe");
    builds(&back.0);
    let again: Value = serde_json::from_str(&export(&back.0, None)).unwrap();
    assert_eq!(again["global"]["bare"]["value"]["lineHeight"], "150%");
    assert_eq!(again["global"]["bare"]["value"]["fontSize"], "16px");
}

/// C2 and C3 (`refs.tokens.json`). A line height that refers to a number token is written
/// as its percentage (the reference would be read as pixels); gradient colors and dash
/// lengths keep their references.
#[test]
fn references_in_gradients_and_dashes_are_kept_and_a_line_height_is_a_percentage() {
    let tokens = json!({
        "lh": { "$type": "number", "$value": 1.5 },
        "c": { "$type": "color", "$value": srgb(1.0, 0.0, 0.0) },
        "g": { "$type": "gradient", "$value": [
            { "position": 0, "color": "{c}" },
            { "position": 0.5, "color": srgb(0.0, 0.0, 1.0) },
            { "position": 1, "color": "{c}" }
        ] },
        "t": { "$type": "typography", "$value": {
            "fontSize": px(16.0), "fontFamily": "Inter", "fontWeight": 400, "lineHeight": "{lh}"
        } },
        "d": { "$type": "dimension", "$value": px(2.0) },
        "s": { "$type": "strokeStyle", "$value": { "dashArray": ["{d}", px(4.0), "{d}"], "lineCap": "round" } },
        "b": { "$type": "border", "$value": {
            "color": "{c}", "width": "{d}", "style": { "dashArray": ["{d}", "{d}"], "lineCap": "butt" }
        } }
    });
    let source = Dir::themed(
        "refs",
        &tokens,
        &json!({ "d": { "$type": "dimension", "$value": px(3.0) } }),
    );
    let (document, back) = round_trip("refs-back", &source.0, None, &["light", "dark"]);
    let light = light_of(&document);
    assert_eq!(light["t"]["value"]["lineHeight"], "150%");
    assert_eq!(
        light["g"]["value"],
        "linear-gradient({c} 0%, #0000ff 50%, {c} 100%)"
    );
    assert_eq!(
        light["s"]["value"],
        json!({ "dashArray": ["{d}", "4px", "{d}"], "lineCap": "round" })
    );
    assert_eq!(
        light["b"]["value"],
        json!({ "color": "{c}", "width": "{d}", "style": { "dashArray": ["{d}", "{d}"], "lineCap": "butt" } })
    );
    let doc: Value = serde_json::from_str(&document).unwrap();
    assert_eq!(
        doc["dark"].as_object().unwrap().keys().collect::<Vec<_>>(),
        ["d"]
    );

    let read = imported_file(&back, "light");
    assert_eq!(read["g"]["$value"][0]["color"], "{c}");
    assert_eq!(read["g"]["$value"][2]["color"], "{c}");
    assert_eq!(
        read["s"]["$value"]["dashArray"],
        json!(["{d}", px(4.0), "{d}"])
    );
    assert_eq!(
        read["b"]["$value"]["style"]["dashArray"],
        json!(["{d}", "{d}"])
    );
    // The one reference that is not kept.
    assert_eq!(read["t"]["$value"]["lineHeight"], json!(1.5));
    // Dark's dashes follow dark's length.
    let dark = resolved(&back.0, "dark");
    assert_eq!(
        dark["s"]["value"]["dashArray"],
        json!([px(3.0), px(4.0), px(3.0)])
    );
    assert_eq!(dark["b"]["value"]["width"], px(3.0));
}

/// C3 (`shadow.tokens.json`). A layer that is a reference is written as the layer it names,
/// with that layer's own field references; the layers beside it keep theirs.
#[test]
fn a_shadow_list_keeps_field_references_beside_a_layer_that_is_a_reference() {
    let layer = |color: Value, y: f64| json!({ "color": color, "offsetX": px(1.0), "offsetY": px(y), "blur": px(2.0), "spread": px(0.0) });
    let tokens = json!({
        "c": { "$type": "color", "$value": srgb(1.0, 0.0, 0.0) },
        "y": { "$type": "dimension", "$value": px(3.0) },
        "layer": { "$type": "shadow", "$value": layer(json!("{c}"), 1.0) },
        "pair": { "$type": "shadow", "$value": [layer(srgb(0.0, 0.0, 0.0), 5.0), layer(json!("{c}"), 6.0)] },
        "stack": { "$type": "shadow", "$value": ["{layer}", layer(json!("{c}"), 1.0)] },
        "tall": { "$type": "shadow", "$value": [
            layer(json!("{c}"), 7.0),
            "{layer}",
            { "color": srgb(0.0, 0.0, 1.0), "offsetX": px(0.0), "offsetY": "{y}", "blur": px(0.0), "spread": px(0.0) }
        ] }
    });
    let source = Dir::themed(
        "stack",
        &tokens,
        &json!({ "c": { "$type": "color", "$value": srgb(0.0, 1.0, 0.0) } }),
    );
    let (document, back) = round_trip("stack-back", &source.0, None, &["light", "dark"]);
    let light = light_of(&document);
    let stack = light["stack"]["value"].as_array().unwrap();
    assert_eq!(stack.len(), 2);
    assert_eq!(stack[0]["color"], "{c}");
    assert_eq!(stack[1]["color"], "{c}");
    let tall = light["tall"]["value"].as_array().unwrap();
    assert_eq!(tall.len(), 3);
    assert_eq!(tall[0]["color"], "{c}");
    assert_eq!(tall[1]["color"], "{c}");
    assert_eq!(tall[1]["y"], "1px");
    assert_eq!(tall[2]["y"], "{y}");
    // Dark changes the color alone, and every shadow follows it there.
    let doc: Value = serde_json::from_str(&document).unwrap();
    assert_eq!(
        doc["dark"].as_object().unwrap().keys().collect::<Vec<_>>(),
        ["c"],
        "{document}"
    );
    let dark = resolved(&back.0, "dark");
    assert_eq!(dark["stack"]["value"][0]["color"]["hex"], "#00ff00");
    assert_eq!(dark["tall"]["value"][1]["color"]["hex"], "#00ff00");
    let read = imported_file(&back, "light");
    assert_eq!(read["stack"]["$value"][1]["color"], "{c}");
    assert_eq!(read["tall"]["$value"][2]["offsetY"], "{y}");
}

/// C4 (`foreign`, `shape`). The plugin writes a curve as `a, b, c, d`, alone and inside a
/// transition, and accepts four numeric strings.
#[test]
fn curves_are_read_in_the_forms_the_plugin_writes() {
    let document = json!({ "global": {
        "ease": { "type": "cubicBezier", "value": "0.4, 0, 0.2, 1" },
        "function": { "type": "cubicBezier", "value": "cubic-bezier(0.4, 0, 0.2, 1)" },
        "bracket": { "type": "cubicBezier", "value": "[0.4,0,0.2,1]" },
        "strings": { "type": "cubicBezier", "value": ["0.4", "0", "0.2", "1"] },
        "mixed": { "type": "cubicBezier", "value": [0.4, "0", 0.2, 1] },
        "move": { "type": "transition", "value": { "duration": "200ms", "timingFunction": "0.4, 0, 0.2, 1", "delay": "0ms" } },
        "list": { "type": "transition", "value": { "duration": "200ms", "timingFunction": [0.4, 0, 0.2, 1], "delay": "0ms" } },
        "texts": { "type": "transition", "value": { "duration": "0.2s", "timingFunction": ["0.4", "0", "0.2", "1"] } },
        "alias": { "type": "transition", "value": { "duration": "200ms", "timingFunction": "{ease}", "delay": "0ms" } }
    } })
    .to_string();
    let back = import_plain(&document, "curves");
    builds(&back.0);
    let tokens = imported_file(&back, "global");
    let curve = json!([0.4, 0.0, 0.2, 1.0]);
    for name in ["ease", "function", "bracket", "strings", "mixed"] {
        assert_eq!(tokens[name]["$value"], curve, "{name}");
    }
    for name in ["move", "texts"] {
        assert_eq!(tokens[name]["$value"]["timingFunction"], curve, "{name}");
    }
    assert_eq!(
        tokens["list"]["$value"]["timingFunction"],
        json!([0.4, 0, 0.2, 1])
    );
    assert_eq!(tokens["alias"]["$value"]["timingFunction"], "{ease}");
    assert_eq!(tokens["move"]["$value"]["duration"], ms(200.0));

    // Not four numbers: left as written. The plugin's `property` has no DTCG field: kept,
    // and reported.
    let document = json!({ "global": {
        "three": { "type": "cubicBezier", "value": "0.4, 0, 0.2" },
        "words": { "type": "cubicBezier", "value": ["a", "0", "0.2", "1"] },
        "all": { "type": "transition", "value": {
            "property": "all", "duration": "200ms", "timingFunction": "0.4, 0, 0.2, 1", "delay": "0ms"
        } }
    } })
    .to_string();
    let back = import_plain(&document, "curves-bad");
    let tokens = imported_file(&back, "global");
    assert_eq!(tokens["three"]["$value"], "0.4, 0, 0.2");
    assert_eq!(tokens["words"]["$value"], json!(["a", "0", "0.2", "1"]));
    assert_eq!(tokens["all"]["$value"]["property"], "all");
    assert_eq!(tokens["all"]["$value"]["timingFunction"], curve);
    let errors = check_errors(&back.0);
    assert_eq!(errors.len(), 3, "{errors:?}");
    assert!(
        errors
            .iter()
            .any(|e| e.contains("property") && e.contains("token: all)")),
        "{errors:?}"
    );
}

/// C5 and the rest of `foreign` and `extra`: text that is not one of the forms read here
/// is left as written, and the check reports it.
#[test]
fn text_that_cannot_be_read_for_certain_is_left_for_the_check_to_report() {
    let document = json!({ "global": {
        "quoted": { "type": "typography", "value": "500 14px/1.4 \"ACME, Inc\", sans-serif" },
        "single": { "type": "typography", "value": "500 14px/1.4 'Open Sans'" },
        "unclosed": { "type": "typography", "value": "500 14px/1.4 \"Open Sans" },
        "emptyName": { "type": "typography", "value": "500 14px/1.4 Inter, , serif" },
        "twice": { "type": "boxShadow", "value": "inset 1px 2px #000 inset" },
        "emptyLayer": { "type": "boxShadow", "value": "1px 2px #000, " },
        "once": { "type": "boxShadow", "value": "1px 2px #000 inset" },
        "turned": { "type": "gradient", "value": "linear-gradient(90deg, #ffffff 0%, #000000 100%)" },
        "families": { "type": "fontFamilies", "value": "\"ACME, Inc\", Arial" },
        "unclosedFamily": { "type": "fontFamilies", "value": "\"ACME, Inc" },
        "spaced": { "type": "typography", "value": {
            "fontSize": "16px", "fontWeight": "Regular", "fontFamily": "Inter", "lineHeight": "150%", "letterSpacing": "2%"
        } },
        "cased": { "type": "typography", "value": {
            "fontSize": "16px", "fontWeight": "Regular", "fontFamily": "Inter", "lineHeight": "150%",
            "textCase": "uppercase", "paragraphIndent": "4px", "textDecoration": "underline", "paragraphSpacing": "5px"
        } }
    } })
    .to_string();
    let back = import_plain(&document, "text");
    let tokens = imported_file(&back, "global");
    assert_eq!(
        tokens["quoted"]["$value"]["fontFamily"],
        json!(["ACME, Inc", "sans-serif"])
    );
    assert_eq!(tokens["single"]["$value"]["fontFamily"], "Open Sans");
    assert_eq!(tokens["once"]["$value"]["inset"], true);
    assert_eq!(
        tokens["families"]["$value"],
        json!(["\"ACME, Inc\"", "Arial"])
    );
    assert_eq!(tokens["unclosedFamily"]["$value"], "\"ACME, Inc");
    let untouched = [
        ("unclosed", json!("500 14px/1.4 \"Open Sans")),
        ("emptyName", json!("500 14px/1.4 Inter, , serif")),
        ("twice", json!("inset 1px 2px #000 inset")),
        ("emptyLayer", json!("1px 2px #000, ")),
        (
            "turned",
            json!("linear-gradient(90deg, #ffffff 0%, #000000 100%)"),
        ),
    ];
    for (name, value) in &untouched {
        assert_eq!(&tokens[*name]["$value"], value, "{name}");
    }
    assert_eq!(tokens["spaced"]["$value"]["letterSpacing"], "2%");
    assert_eq!(tokens["spaced"]["$value"]["lineHeight"], json!(1.5));
    assert_eq!(tokens["cased"]["$value"]["textCase"], "uppercase");
    assert_eq!(tokens["cased"]["$value"]["paragraphSpacing"], "5px");
    let errors = check_errors(&back.0);
    for name in [
        "unclosed",
        "emptyName",
        "twice",
        "emptyLayer",
        "turned",
        "spaced",
        "cased",
    ] {
        assert!(
            errors
                .iter()
                .any(|e| e.contains(&format!("token: {name})"))),
            "{name}: {errors:?}"
        );
    }
    assert_eq!(errors.len(), 7, "{errors:?}");
}

// ---------------------------------------------------------------------------------------------
// Second review of the fixes: one test for each reproduction
// ---------------------------------------------------------------------------------------------

/// A project whose `theme` contexts are these source lists, over an empty base.
fn sourced(label: &str, light: &Value, dark: &Value, shared: Option<&Value>) -> Dir {
    let resolver = json!({
        "version": "2025.10",
        "name": "m",
        "modifiers": { "theme": { "default": "light", "contexts": { "light": light, "dark": dark } } },
        "resolutionOrder": [{ "$ref": "#/modifiers/theme" }]
    });
    let mut files = BTreeMap::from([
        (PathBuf::from("system.resolver.json"), resolver.to_string()),
        (
            PathBuf::from("kento.toml"),
            "[project]\nname = \"m\"\nspec = \"2025.10\"\nresolver = \"system.resolver.json\"\n"
                .to_owned(),
        ),
    ]);
    if let Some(shared) = shared {
        files.insert(PathBuf::from("shared.tokens.json"), shared.to_string());
    }
    Dir::with_files(label, &files)
}

/// Sets the default set's `a` to 9 in an imported project and gives `a` in each theme.
fn after_editing_light(back: &Dir) -> (Value, Value) {
    let file = back.0.join("tokens/light.tokens.json");
    let mut tokens: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    tokens["a"]["$value"] = json!(9);
    std::fs::write(&file, tokens.to_string()).unwrap();
    (
        resolved(&back.0, "light")["a"]["value"].clone(),
        resolved(&back.0, "dark")["a"]["value"].clone(),
    )
}

/// C1 (`inline.resolver.json`). Two contexts that each write the same token inline have
/// two declarations, however alike; two that name one file have one.
#[test]
fn identical_inline_sources_are_two_declarations_and_a_shared_file_is_one() {
    let a = json!({ "a": { "$type": "number", "$value": 1 } });
    let inline = sourced("inline", &json!([a]), &json!([a]), None);
    let document = export(&inline.0, None);
    let doc: Value = serde_json::from_str(&document).unwrap();
    assert_eq!(doc["dark"]["a"]["value"], json!(1.0), "{document}");
    assert_eq!(doc["light"]["a"]["value"], json!(1.0));
    let back = import_plain(&document, "inline-back");
    assert_eq!(after_editing_light(&back), (json!(9.0), json!(1.0)));

    // The control: one file, named by both.
    let file = json!([{ "$ref": "shared.tokens.json" }]);
    let shared = sourced("shared", &file, &file, Some(&a));
    let document = export(&shared.0, None);
    let doc: Value = serde_json::from_str(&document).unwrap();
    assert!(doc.get("dark").is_none(), "{document}");
    assert_eq!(doc["$themes"].as_array().unwrap().len(), 2);
    let back = import_plain(&document, "shared-back");
    assert_eq!(after_editing_light(&back), (json!(9.0), json!(9.0)));

    // A file both name, and after it an inline source of dark's own that says the same.
    let mixed = sourced(
        "mixed",
        &file,
        &json!([{ "$ref": "shared.tokens.json" }, a]),
        Some(&a),
    );
    let doc: Value = serde_json::from_str(&export(&mixed.0, None)).unwrap();
    assert_eq!(doc["dark"]["a"]["value"], json!(1.0));

    // The identity is short, whatever the size of the inline source.
    let run = kento_resolver::resolve_document_file(
        &inline.0.join("system.resolver.json"),
        &BTreeMap::new(),
        true,
    );
    let origin = &run.context_origins["theme"][&kento_core::TokenPath::parse("a").unwrap()];
    assert_eq!(origin, "theme/light#0");
    let run = kento_resolver::resolve_document_file(
        &shared.0.join("system.resolver.json"),
        &BTreeMap::from([("theme".to_owned(), "dark".to_owned())]),
        true,
    );
    let origin = &run.context_origins["theme"][&kento_core::TokenPath::parse("a").unwrap()];
    assert_eq!(origin, "$ref shared.tokens.json");
}

/// C2 (`heightref.json`). A typography that takes its line height from a `lineHeights`
/// token takes pixels, as the plugin reads them: a multiple of its own font size.
#[test]
fn a_line_height_reference_to_a_native_token_is_converted_at_each_use() {
    let text = |font_size: &str, line_height: &str| {
        json!({ "type": "typography", "value": {
            "fontFamily": "Inter", "fontWeight": "400", "fontSize": font_size, "lineHeight": line_height
        } })
    };
    let document = json!({ "global": {
        "lh": { "type": "lineHeights", "value": 24 },
        "viaLh": { "type": "lineHeights", "value": "{lh}" },
        "untyped": { "value": "{lh}" },
        "percent": { "type": "lineHeights", "value": "150%" },
        "size": { "type": "fontSizes", "value": "20px" },
        "remSize": { "type": "fontSizes", "value": "1rem" },
        // What Kento writes for a multiple: a `number`, which stays a reference.
        "multiple": { "type": "number", "value": 1.5 },
        "body": text("16px", "{lh}"),
        "title": text("20px", "{lh}"),
        "chained": text("16px", "{viaLh}"),
        "loose": text("16px", "{untyped}"),
        "sized": text("{size}", "{lh}"),
        "share": text("16px", "{percent}"),
        "kept": text("16px", "{multiple}"),
        "rem": text("{remSize}", "{lh}")
    } })
    .to_string();
    let back = import_plain(&document, "heightref");
    let tokens = imported_file(&back, "global");
    let height = |name: &str| tokens[name]["$value"]["lineHeight"].clone();
    assert_eq!(height("body"), json!(1.5));
    assert_eq!(height("title"), json!(1.2));
    assert_eq!(height("chained"), json!(1.5));
    assert_eq!(height("loose"), json!(1.5));
    assert_eq!(height("sized"), json!(1.2));
    assert_eq!(tokens["sized"]["$value"]["fontSize"], "{size}");
    // Standalone percentage `lineHeights` converts to a DTCG number, keeping its live alias!
    assert_eq!(
        tokens["percent"],
        json!({ "$type": "number", "$value": 1.5 })
    );
    assert_eq!(height("share"), "{percent}");
    assert_eq!(height("kept"), "{multiple}");
    // No matching unit to divide by: live alias is kept, and strict `kento check` reports K202.
    assert_eq!(height("rem"), "{lh}");
    let errors = check_errors(&back.0);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(
        errors
            .iter()
            .any(|e| e.contains("K202") && e.contains("token: rem)")),
        "{errors:?}"
    );

    // The probe itself, out again: 24px on 16px type is 150%, not 2400%.
    let probe = r#"{"global":{"lh":{"type":"lineHeights","value":24},"body":{"type":"typography","value":{"fontFamily":"Inter","fontSize":"16px","fontWeight":"400","lineHeight":"{lh}"}}}}"#;
    let back = import_plain(probe, "heightref-probe");
    builds(&back.0);
    let again: Value = serde_json::from_str(&export(&back.0, None)).unwrap();
    assert_eq!(again["global"]["body"]["value"]["lineHeight"], "150%");

    // Two sets in order, no themes: the later one's pixels are the ones in force.
    let layered = json!({
        "core": { "lh": { "type": "lineHeights", "value": 24 }, "body": text("16px", "{lh}") },
        "dense": { "lh": { "type": "lineHeights", "value": 20 } }
    })
    .to_string();
    let back = import_plain(&layered, "heightref-layered");
    assert_eq!(
        imported_file(&back, "core")["body"]["$value"]["lineHeight"],
        json!(1.25)
    );
    assert_eq!(check_errors(&back.0), Vec::<String>::new());
}

/// C3 (`chain.tokens.json`). A layer reached through a long chain of references is still
/// that layer, and the layers beside it keep their references.
#[test]
fn a_shadow_layer_behind_a_long_chain_of_references_keeps_its_fields() {
    let layer = json!({ "color": "{c}", "offsetX": px(1.0), "offsetY": px(1.0), "blur": px(2.0), "spread": px(0.0) });
    let mut tokens = json!({
        "c": { "$type": "color", "$value": srgb(1.0, 0.0, 0.0) },
        "layer": { "$type": "shadow", "$value": layer },
        "alias0": { "$type": "shadow", "$value": "{layer}" },
        "stack": { "$type": "shadow", "$value": ["{alias200}", layer] }
    });
    for step in 1..=200 {
        tokens[format!("alias{step}")] =
            json!({ "$type": "shadow", "$value": format!("{{alias{}}}", step - 1) });
    }
    let source = Dir::themed("chain", &tokens, &json!({}));
    let document = export(&source.0, None);
    let stack = light_of(&document)["stack"]["value"].clone();
    assert_eq!(stack[0]["color"], "{c}", "{stack}");
    assert_eq!(stack[1]["color"], "{c}");
    assert_eq!(light_of(&document)["alias200"]["value"], "{alias199}");
}

// ---------------------------------------------------------------------------------------------
// Third review: line heights that depend on which sets a theme enables
// ---------------------------------------------------------------------------------------------

#[allow(clippy::needless_pass_by_value)]
fn native_text(font_size: Value, line_height: &str) -> Value {
    json!({ "type": "typography", "value": {
        "fontFamily": "Inter", "fontSize": font_size, "fontWeight": "400", "lineHeight": line_height
    } })
}

fn themes(selected: &[(&str, &[&str])]) -> Value {
    selected
        .iter()
        .map(|(name, sets)| {
            let sets: serde_json::Map<String, Value> = sets
                .iter()
                .map(|set| ((*set).to_owned(), json!("enabled")))
                .collect();
            json!({ "name": name, "selectedTokenSets": sets })
        })
        .collect()
}

/// What a theme of an imported project exports for `body`'s line height, with the errors
/// its check reports.
fn body_height(back: &Dir, theme: Option<&str>) -> (Value, Vec<String>) {
    let (config, base_dir) = Config::load_or_discover(Some(&back.0)).expect("load project");
    let contexts: BTreeMap<String, String> = theme
        .map(|theme| ("theme".to_owned(), theme.to_owned()))
        .into_iter()
        .collect();
    let check = check_project(&config, &base_dir, &contexts).expect("check project");
    let errors: Vec<String> = check
        .diagnostics
        .iter()
        .filter(|d| d.severity == kento_core::Severity::Error)
        .map(ToString::to_string)
        .collect();
    let body = &check
        .resolved
        .get(&kento_core::TokenPath::parse("body").unwrap());
    let height = body.map_or(Value::Null, |body| body.value["lineHeight"].clone());
    (height, errors)
}

/// `object.json`, `objref.json`, `remobj.json`. Pixels from a `lineHeights` token are
/// divided by a pixel font size however it is written, and are not a multiple beside one
/// that is not pixels.
#[test]
fn native_pixels_beside_a_dtcg_font_size_are_still_pixels() {
    let lh = json!({ "type": "lineHeights", "value": 24 });
    let object = json!({ "global": {
        "lh": lh, "body": native_text(json!({ "unit": "px", "value": 16 }), "{lh}")
    } });
    let back = import_plain(&object.to_string(), "h3-object");
    assert_eq!(body_height(&back, None), (json!(1.5), vec![]));
    let again: Value = serde_json::from_str(&export(&back.0, None)).unwrap();
    assert_eq!(again["global"]["body"]["value"]["lineHeight"], "150%");

    let objref = json!({ "global": {
        "lh": lh, "body": native_text(json!("{size}"), "{lh}"),
        "size": { "type": "dimension", "value": { "unit": "px", "value": 16 } }
    } });
    let back = import_plain(&objref.to_string(), "h3-objref");
    assert_eq!(body_height(&back, None), (json!(1.5), vec![]));
    assert_eq!(
        imported_file(&back, "global")["body"]["$value"]["fontSize"],
        "{size}"
    );
    let again: Value = serde_json::from_str(&export(&back.0, None)).unwrap();
    assert_eq!(again["global"]["body"]["value"]["lineHeight"], "150%");

    // 1rem is not pixels: the alias stays untouched and strict `kento check` reports K202.
    let remobj = json!({ "global": {
        "lh": lh, "body": native_text(json!({ "unit": "rem", "value": 1 }), "{lh}")
    } });
    let back = import_plain(&remobj.to_string(), "h3-remobj");
    assert_eq!(
        imported_file(&back, "global")["body"]["$value"]["lineHeight"],
        "{lh}"
    );
    let (_, errors) = body_height(&back, None);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(
        errors[0].contains("K202") && errors[0].contains("token: body)"),
        "{errors:?}"
    );

    // Written in place, the rules are the ones for a value written in place: text is
    // pixels beside either kind of pixel font size, and a number beside a DTCG font size
    // is DTCG's multiple, as is a reference to a `number` token.
    let direct = json!({ "global": {
        "multiple": { "type": "number", "value": 1.5 },
        "text": native_text(json!({ "unit": "px", "value": 16 }), "24px"),
        "number": { "type": "typography", "value": {
            "fontFamily": "Inter", "fontSize": { "unit": "px", "value": 16 }, "fontWeight": "400", "lineHeight": 1.5
        } },
        "alias": native_text(json!({ "unit": "px", "value": 16 }), "{multiple}")
    } });
    let back = import_plain(&direct.to_string(), "h3-direct");
    let tokens = imported_file(&back, "global");
    assert_eq!(tokens["text"]["$value"]["lineHeight"], json!(1.5));
    assert_eq!(tokens["number"]["$value"]["lineHeight"], json!(1.5));
    assert_eq!(tokens["alias"]["$value"]["lineHeight"], "{multiple}");
    assert_eq!(check_errors(&back.0), Vec::<String>::new());
    // Nothing of the import's bookkeeping is left in the files.
    let text = std::fs::read_to_string(back.0.join("tokens/global.tokens.json")).unwrap();
    assert!(
        !text.contains("org.kento.import") && !text.contains("$extensions"),
        "{text}"
    );
}

/// The document of `via.json`: one typography in `common`, shared by two themes whose
/// sets give its reference different pixels. `common` is the `common` set.
#[allow(clippy::needless_pass_by_value)]
fn shared_by_two(common: Value) -> Value {
    json!({
        "$themes": themes(&[("light", &["light", "common"]), ("dark", &["dark", "common"])]),
        "common": common,
        "light": {
            "lh": { "value": "{lightHeight}" },
            "lightHeight": { "type": "lineHeights", "value": 24 }
        },
        "dark": {
            "lh": { "value": "{darkHeight}" },
            "darkHeight": { "type": "lineHeights", "value": 20 }
        }
    })
}

/// `via.json`. One declaration, shared by two themes that give its reference different
/// pixels, cannot hold both multiples: it is not converted, the check reports it in every
/// theme, and the import says which token, which themes and what each would need.
#[test]
fn a_shared_typography_whose_themes_disagree_is_reported_and_not_converted() {
    let document = shared_by_two(json!({ "body": native_text(json!("16px"), "{lh}") })).to_string();
    let imported = import_tokens_studio(&document).expect("import");
    assert_eq!(imported.warnings.len(), 1, "{:?}", imported.warnings);
    let warning = &imported.warnings[0];
    for part in [
        "typography 'body' (tokens/common.tokens.json)",
        "line height {lh} was not converted",
        "1.5 in light; 1.25 in dark",
        "K202",
    ] {
        assert!(warning.contains(part), "{part}: {warning}");
    }
    let back = Dir::with_files("h5-via", &imported.files);
    // The declaration keeps its live `{lh}` alias (a pixel dimension in both themes): strict
    // `kento check` reports K202, while lenient mode resolves each theme's ratio dynamically.
    assert_eq!(
        imported_file(&back, "common"),
        json!({ "body": { "$type": "typography", "$value": {
            "fontFamily": "Inter", "fontSize": { "unit": "px", "value": 16.0 },
            "fontWeight": 400, "lineHeight": "{lh}"
        } } })
    );
    let resolver: Value = serde_json::from_str(
        &std::fs::read_to_string(back.0.join("system.resolver.json")).unwrap(),
    )
    .unwrap();
    for theme in ["light", "dark"] {
        let sources = resolver["modifiers"]["theme"]["contexts"][theme]
            .as_array()
            .unwrap();
        assert_eq!(sources.len(), 2, "{theme}");
        assert!(
            sources
                .iter()
                .all(|source| source.as_object().is_some_and(|o| o.len() == 1)
                    && source["$ref"].is_string())
        );
        let errors = check_theme_errors(&back.0, theme);
        assert!(
            errors
                .iter()
                .any(|e| e.contains("K202") && e.contains("token: body)")),
            "{theme}: {errors:?}"
        );
    }

    // Different spellings of one height are one multiple: converted, and no warning.
    let same = document.replace("\"value\":20", "\"value\":\"24px\"");
    assert_ne!(same, document);
    let imported = import_tokens_studio(&same).expect("import");
    assert_eq!(imported.warnings.len(), 0, "{:?}", imported.warnings);
    let back = Dir::with_files("h5-via-same", &imported.files);
    assert_eq!(body_height(&back, Some("light")), (json!(1.5), vec![]));
    // (`24px` is not a number token, which is the check's to say, as it was.)
    assert_eq!(body_height(&back, Some("dark")).0, json!(1.5));
    let text = std::fs::read_to_string(back.0.join("system.resolver.json")).unwrap();
    assert!(!text.contains("lineHeight"), "{text}");

    // The command line and the JavaScript API pass the warning on.
    let response: Value =
        serde_json::from_str(&kento_wasm::import_tokens_studio_json(&document, None)).unwrap();
    assert_eq!(response["ok"], true);
    assert_eq!(response["warnings"], json!([warning]));
    let clean: Value =
        serde_json::from_str(&kento_wasm::import_tokens_studio_json(&same, None)).unwrap();
    assert_eq!(clean["warnings"], json!([]));
}

/// `disabled.json`, `separate.json`. A set a theme does not enable gives it nothing, and
/// two themes with a set each are two projects side by side.
#[test]
fn line_heights_follow_the_sets_each_theme_enables() {
    let disabled = json!({
        "base": { "body": native_text(json!("16px"), "{lh}") },
        "off": { "lh": { "type": "lineHeights", "value": 24 } },
        "$themes": [{ "name": "only", "selectedTokenSets": { "base": "enabled", "off": "disabled" } }]
    });
    let back = import_plain(&disabled.to_string(), "h3-disabled");
    assert_eq!(
        imported_file(&back, "base")["body"]["$value"]["lineHeight"],
        "{lh}"
    );
    let (_, errors) = body_height(&back, Some("only"));
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(
        errors[0].contains("K101") && errors[0].contains("lh"),
        "{errors:?}"
    );

    let set = |pixels: u32| {
        json!({
            "lh": { "type": "lineHeights", "value": pixels },
            "body": native_text(json!("16px"), "{lh}")
        })
    };
    let separate = json!({
        "$themes": themes(&[("light", &["light"]), ("dark", &["dark"])]),
        "light": set(24),
        "dark": set(20)
    });
    let back = import_plain(&separate.to_string(), "h3-separate");
    assert_eq!(body_height(&back, Some("light")), (json!(1.5), vec![]));
    assert_eq!(body_height(&back, Some("dark")), (json!(1.25), vec![]));
    assert_eq!(
        imported_file(&back, "light")["body"]["$value"]["lineHeight"],
        json!(1.5)
    );
    assert_eq!(
        imported_file(&back, "dark")["body"]["$value"]["lineHeight"],
        json!(1.25)
    );
    let text = std::fs::read_to_string(back.0.join("system.resolver.json")).unwrap();
    assert!(!text.contains("lineHeight"), "{text}");
}

/// A shared declaration whose themes do not all come to a multiple is not converted for
/// any of them: none is given another's height, and the warning says what each has.
#[test]
fn a_shared_typography_that_one_theme_cannot_convert_is_reported() {
    let document = json!({
        "$themes": themes(&[
            ("light", &["common", "light"]),
            ("fluid", &["common", "fluid"]),
            ("bare", &["common"]),
            ("loop", &["common", "loop"])
        ]),
        "common": { "body": native_text(json!("{size}"), "{lh}") },
        "light": {
            "size": { "type": "fontSizes", "value": "16px" },
            "lh": { "type": "lineHeights", "value": 24 }
        },
        // A font size that is not pixels.
        "fluid": {
            "size": { "type": "fontSizes", "value": "1rem" },
            "lh": { "type": "lineHeights", "value": 24 }
        },
        // A line height that refers to itself by way of another token.
        "loop": {
            "size": { "type": "fontSizes", "value": "16px" },
            "lh": { "type": "lineHeights", "value": "{again}" },
            "again": { "type": "lineHeights", "value": "{lh}" }
        }
    })
    .to_string();
    let imported = import_tokens_studio(&document).expect("import");
    assert_eq!(imported.warnings.len(), 1, "{:?}", imported.warnings);
    let warning = &imported.warnings[0];
    assert!(
        warning.contains(
            "1.5 in light; multiple cannot be determined (24px, and font size 1rem is not a \
             positive px size) in fluid; multiple cannot be determined (the line height reference does \
             not resolve) in bare, loop"
        ),
        "{warning}"
    );
    let back = Dir::with_files("h5-conflict", &imported.files);
    assert_eq!(
        imported_file(&back, "common")["body"]["$value"],
        json!({ "fontFamily": "Inter", "fontSize": "{size}", "fontWeight": 400,
                "lineHeight": "{lh}" })
    );
    // No theme passes: K202 where the rest of the typography resolves, and where it does
    // not, what was wrong with it before.
    for (theme, code) in [
        ("light", "K202"),
        ("fluid", "K202"),
        ("bare", "K101"),
        ("loop", "K102"),
    ] {
        let errors = check_theme_errors(&back.0, theme);
        assert!(
            errors.iter().any(|e| e.contains(code)),
            "{theme}: {errors:?}"
        );
        assert!(
            errors.iter().any(|e| e.contains("token: body)")) || theme == "loop",
            "{theme}: {errors:?}"
        );
    }

    // Where no theme can convert it, and all for the same reason, it is as it was: the
    // reference, unresolved, with nothing to warn of that the check does not say.
    let nowhere = json!({
        "$themes": themes(&[("one", &["common"]), ("two", &["common", "other"])]),
        "common": {
            "body": native_text(json!("16px"), "{lh}"),
            "unused": { "type": "lineHeights", "value": "{lh}" }
        },
        "other": { "n": { "type": "number", "value": 1 } }
    })
    .to_string();
    let imported = import_tokens_studio(&nowhere).expect("import");
    assert_eq!(imported.warnings.len(), 0, "{:?}", imported.warnings);
    let back = Dir::with_files("h5-nowhere", &imported.files);
    assert_eq!(
        imported_file(&back, "common")["body"]["$value"]["lineHeight"],
        "{lh}"
    );
    let errors = check_theme_errors(&back.0, "one");
    assert!(
        errors
            .iter()
            .any(|e| e.contains("K101") && e.contains("token: body)")),
        "{errors:?}"
    );
}

// ---------------------------------------------------------------------------------------------
// Fourth review: the input's own metadata, shared declarations
// ---------------------------------------------------------------------------------------------

/// `collision.json`, `bad.json`. What the import keeps track of is kept beside the
/// documents, never in them: an extension of the input under any name is the input's.
#[test]
fn extensions_of_the_input_are_neither_read_nor_removed() {
    let body = native_text(json!({ "unit": "px", "value": 16 }), "{lh}");
    for (label, payload) in [
        ("unrelated", json!({ "lineHeights": false })),
        ("shaped", json!({ "lineHeights": true })),
        ("index", json!(0)),
        ("use", json!({ "use": "tokens/global.tokens.json#body" })),
    ] {
        let extensions = json!({ "org.kento.import": payload, "example.org": { "ok": true } });
        let document = json!({ "global": {
            // An ordinary number: a multiple, whatever it says of itself.
            "lh": { "type": "number", "value": 1.5, "$extensions": extensions },
            "body": body,
            "noted": { "type": "typography", "value": body["value"], "$extensions": extensions },
            "direct": { "type": "typography", "value": {
                "fontFamily": "Inter", "fontSize": { "unit": "px", "value": 16 }, "fontWeight": "400", "lineHeight": 1.5
            } }
        } });
        let back = import_plain(&document.to_string(), &format!("h4-{label}"));
        let tokens = imported_file(&back, "global");
        assert_eq!(tokens["lh"]["$extensions"], extensions, "{label}");
        assert_eq!(tokens["noted"]["$extensions"], extensions, "{label}");
        assert_eq!(tokens["lh"]["$value"], json!(1.5), "{label}");
        assert_eq!(tokens["body"]["$value"]["lineHeight"], "{lh}", "{label}");
        assert_eq!(tokens["noted"]["$value"]["lineHeight"], "{lh}", "{label}");
        assert!(tokens["body"].get("$extensions").is_none(), "{label}");
        assert_eq!(body_height(&back, None), (json!(1.5), vec![]), "{label}");
        let again: Value = serde_json::from_str(&export(&back.0, None)).unwrap();
        assert_eq!(again["global"]["direct"]["value"]["lineHeight"], "150%");
    }

    // A native token under a `$` key, where no walk of the tokens goes: nothing of the
    // import's is written for it, and the typography beside it is converted as ever.
    let bad = json!({ "global": {
        "lh": { "type": "lineHeights", "value": 24 },
        "body": body,
        "$bad": { "type": "lineHeights", "value": 24 }
    } });
    let back = import_plain(&bad.to_string(), "h4-bad");
    let text = std::fs::read_to_string(back.0.join("tokens/global.tokens.json")).unwrap();
    assert!(
        !text.contains("org.kento") && !text.contains("$extensions"),
        "{text}"
    );
    assert_eq!(body_height(&back, None), (json!(1.5), vec![]));
    // An extension on the native token itself stays where it is.
    let kept = json!({ "global": {
        "lh": { "type": "lineHeights", "value": 24, "$extensions": { "org.kento.import": { "mine": 1 } } },
        "body": body
    } });
    let back = import_plain(&kept.to_string(), "h4-kept");
    assert_eq!(
        imported_file(&back, "global")["lh"]["$extensions"],
        json!({ "org.kento.import": { "mine": 1 } })
    );
    assert_eq!(body_height(&back, None), (json!(1.5), vec![]));
}

/// `dim.json`. Three themes share three typographies and disagree on each; tokens named
/// like a number generated for a line height might be are the input's, and stay as they
/// are. Nothing is added to the documents or the resolver.
#[test]
fn themes_that_disagree_leave_the_shared_typography_and_every_other_token_alone() {
    let common = json!({
        "body": native_text(json!("16px"), "{lh}"),
        "body-line-height": { "type": "number", "value": 7 },
        "text": {
            "$root": native_text(json!("16px"), "{lh}"),
            "line-height": { "type": "number", "value": 8 },
            "same": native_text(json!("{size}"), "{lh}")
        },
        "size": { "type": "fontSizes", "value": "16px" }
    });
    let mut document = shared_by_two(common);
    document["$themes"] = themes(&[
        ("light", &["light", "common"]),
        ("dark", &["dark", "common"]),
        ("dim", &["dark", "common"]),
    ]);
    let imported = assert_nothing_generated("h5-dim", &document, None);
    assert_eq!(imported.warnings.len(), 3, "{:?}", imported.warnings);
    for (warning, token) in imported
        .warnings
        .iter()
        .zip(["body", "text.$root", "text.same"])
    {
        assert!(
            warning.contains(&format!("typography '{token}' (tokens/common.tokens.json)")),
            "{warning}"
        );
        assert!(
            warning.contains("1.5 in light; 1.25 in dark, dim"),
            "{warning}"
        );
    }
    let back = Dir::with_files("h5-dim", &imported.files);
    let common = imported_file(&back, "common");
    assert_eq!(common["body-line-height"]["$value"], json!(7));
    assert_eq!(common["text"]["line-height"]["$value"], json!(8));
    assert_eq!(common["text"]["same"]["$value"]["fontSize"], "{size}");
    for theme in ["light", "dark", "dim"] {
        let errors = check_theme_errors(&back.0, theme);
        for token in ["body", "text.$root", "text.same"] {
            assert!(
                errors
                    .iter()
                    .any(|e| e.contains("K202") && e.contains(&format!("token: {token})"))),
                "{theme} {token}: {errors:?}"
            );
        }
    }
}

fn check_theme_errors(at: &Path, theme: &str) -> Vec<String> {
    let (config, base_dir) = Config::load_or_discover(Some(at)).expect("load project");
    let contexts = BTreeMap::from([("theme".to_owned(), theme.to_owned())]);
    let check = check_project(&config, &base_dir, &contexts).expect("check project");
    check
        .diagnostics
        .iter()
        .filter(|d| d.severity == kento_core::Severity::Error)
        .map(ToString::to_string)
        .collect()
}

/// Many themes with the same sets are resolved once, and a long chain is followed once.
#[test]
fn many_themes_over_the_same_sets_import_alike() {
    let names: Vec<String> = (0..30).map(|n| format!("t{n}")).collect();
    let selected: Vec<(&str, &[&str])> = names
        .iter()
        .map(|name| (name.as_str(), &["global"][..]))
        .collect();
    let mut global = json!({
        "lh": { "type": "lineHeights", "value": 24 },
        "hop0": { "value": "{lh}" }
    });
    for hop in 1..=50 {
        global[format!("hop{hop}")] = json!({ "value": format!("{{hop{}}}", hop - 1) });
    }
    for use_ in 0..50 {
        global[format!("b{use_}")] = native_text(json!("16px"), &format!("{{hop{}}}", use_ + 1));
    }
    let document = json!({ "$themes": themes(&selected), "global": global }).to_string();
    let imported = import_tokens_studio(&document).expect("import");
    assert_eq!(imported.modes_imported, 30);
    let back = Dir::with_files("h4-many", &imported.files);
    let tokens = imported_file(&back, "global");
    for use_ in 0..50 {
        assert_eq!(
            tokens[format!("b{use_}")]["$value"]["lineHeight"],
            json!(1.5)
        );
    }
    let text = std::fs::read_to_string(back.0.join("system.resolver.json")).unwrap();
    assert!(!text.contains("line-height"), "{text}");
}

// ---------------------------------------------------------------------------------------------
// Fifth review: contexts as the parser reads them, and nothing generated
// ---------------------------------------------------------------------------------------------

/// Imports `document`, which has typographies that take `{lh}` for their line height and
/// are shared by themes that disagree on it, and verifies nothing extra is generated in
/// any token file or resolver entry, and `{lh}` stays intact.
fn assert_nothing_generated(
    label: &str,
    document: &Value,
    root_key: Option<&str>,
) -> kento_compiler::ImportedProject {
    let key = root_key.map(|key| RootKey::new(key).unwrap());
    let text = document.to_string();
    let imported = import_tokens_studio_with(&text, key.as_ref()).expect("import");
    assert!(!imported.warnings.is_empty(), "{label}: no warning");
    // No extra files, tokens, or resolver entries are generated: compare against a version
    // where `{lh}` is written as `{lh}px` (which never triggers settling), differing only in
    // that `{lh}` stays untouched.
    let written = text.replace(r#""lineHeight":"{lh}""#, r#""lineHeight":"{lh}px""#);
    assert_ne!(written, text, "{label}");
    let plain = import_tokens_studio_with(&written, key.as_ref()).expect("import");
    assert_eq!(plain.warnings.len(), 0, "{label}: {:?}", plain.warnings);
    let expected: BTreeMap<PathBuf, String> = plain
        .files
        .into_iter()
        .map(|(path, content)| {
            (
                path,
                content.replace(r#""lineHeight": "{lh}px""#, r#""lineHeight": "{lh}""#),
            )
        })
        .collect();
    assert_eq!(imported.files, expected, "{label}");
    // Said outright: no source of the resolver is anything but a file.
    let resolver: Value =
        serde_json::from_str(&imported.files[Path::new("system.resolver.json")]).unwrap();
    let contexts = resolver["modifiers"]["theme"]["contexts"]
        .as_object()
        .unwrap();
    for sources in contexts.values() {
        for source in sources.as_array().unwrap() {
            let source = source.as_object().unwrap();
            assert!(source.len() == 1 && source["$ref"].is_string(), "{label}");
        }
    }
    imported
}

/// `shadow.json`, `capture.json`, `flat.json`, `rootonly.json`, and `via.json` with the root
/// key `body-line-height`: the ways a number generated beside a shared typography went
/// wrong. None is generated, so the tokens of the input are what they were.
#[test]
fn nothing_is_generated_beside_a_shared_typography() {
    let dtcg_size = || json!({ "unit": "px", "value": 16 });

    // A group that inherits a token named as the number would have been.
    let shadow = shared_by_two(json!({
        "base": { "body-line-height": { "type": "number", "value": 8 } },
        "text": { "$extends": "{base}", "body": native_text(dtcg_size(), "{lh}") }
    }));
    let imported = assert_nothing_generated("h5-shadow", &shadow, None);
    assert!(imported.warnings[0].contains("typography 'text.body'"));
    let back = Dir::with_files("h5-shadow", &imported.files);
    let common = imported_file(&back, "common");
    assert_eq!(common["base"]["body-line-height"]["$value"], json!(8));
    let text: Vec<&String> = common["text"].as_object().unwrap().keys().collect();
    assert_eq!(text, ["$extends", "body"]);

    // A reference to that name, which leads nowhere and goes on leading nowhere.
    let capture = shared_by_two(json!({
        "body": native_text(json!("16px"), "{lh}"),
        "copy": { "type": "number", "value": "{body-line-height}" }
    }));
    let imported = assert_nothing_generated("h5-capture", &capture, None);
    let back = Dir::with_files("h5-capture", &imported.files);
    for theme in ["light", "dark"] {
        let errors = check_theme_errors(&back.0, theme);
        assert!(
            errors
                .iter()
                .any(|e| e.contains("K101") && e.contains("token: copy)")),
            "{theme}: {errors:?}"
        );
    }

    // A token whose CSS name is the one the number would have had.
    let flat = shared_by_two(json!({
        "body": native_text(json!("16px"), "{lh}"),
        "body-line": { "height": { "type": "number", "value": 7 } }
    }));
    let imported = assert_nothing_generated("h5-flat", &flat, None);
    let back = Dir::with_files("h5-flat", &imported.files);
    let common = imported_file(&back, "common");
    let names: Vec<&String> = common.as_object().unwrap().keys().collect();
    assert_eq!(names, ["body", "body-line"]);

    // A group that has a `$root` and nothing else keeps having nothing else.
    let rootonly = shared_by_two(json!({
        "text": { "$root": native_text(json!("16px"), "{lh}") }
    }));
    let imported = assert_nothing_generated("h5-rootonly", &rootonly, None);
    assert!(imported.warnings[0].contains("typography 'text.$root'"));
    let back = Dir::with_files("h5-rootonly", &imported.files);
    let common = imported_file(&back, "common");
    let text: Vec<&String> = common["text"].as_object().unwrap().keys().collect();
    assert_eq!(text, ["$root"]);

    // A root key that is the name the number would have had.
    let via = shared_by_two(json!({ "body": native_text(json!("16px"), "{lh}") }));
    let imported = assert_nothing_generated("h5-key", &via, Some("body-line-height"));
    for contents in imported.files.values() {
        assert!(!contents.contains("line-height"), "{contents}");
    }
}

/// `extends.json`, `cross.json`, `inherit.json`. What a group inherits from the group it
/// extends, and the type a group of another set gives a token, are there once the sets of a
/// context are merged; the line height is read from that.
#[test]
fn line_heights_are_read_from_the_merged_context() {
    let size = || json!({ "unit": "px", "value": 16 });

    let extends = json!({ "global": {
        "base": { "lh": { "type": "lineHeights", "value": 24 } },
        "alt": { "$extends": "{base}" },
        "body": native_text(size(), "{alt.lh}")
    } });
    let imported = import_tokens_studio(&extends.to_string()).expect("import");
    assert_eq!(imported.warnings.len(), 0, "{:?}", imported.warnings);
    let back = Dir::with_files("h5-extends", &imported.files);
    assert_eq!(body_height(&back, None), (json!(1.5), vec![]));
    let doc: Value = serde_json::from_str(&export(&back.0, None)).unwrap();
    assert_eq!(doc["global"]["body"]["value"]["lineHeight"], "150%");

    // The typography itself inherited: one declaration at two paths, the same height.
    let both = json!({ "global": {
        "lh": { "type": "lineHeights", "value": 24 },
        "base": { "body": native_text(size(), "{lh}") },
        "alt": { "$extends": "{base}" }
    } });
    let back = import_plain(&both.to_string(), "h5-extends-both");
    assert_eq!(check_errors(&back.0), Vec::<String>::new());
    assert_eq!(
        imported_file(&back, "global")["base"]["body"]["$value"]["lineHeight"],
        json!(1.5)
    );

    // `text` is a typography group in `a`; its token is in `z`, with no type of its own.
    let cross = json!({
        "a": { "text": { "$type": "typography" }, "lh": { "type": "lineHeights", "value": 24 } },
        "z": { "text": { "body": { "$value": {
            "fontFamily": "Inter", "fontSize": size(), "fontWeight": 400,
            "lineHeight": "{lh}", "letterSpacing": { "value": 0, "unit": "px" }
        } } } }
    });
    let back = import_plain(&cross.to_string(), "h5-cross");
    assert_eq!(check_errors(&back.0), Vec::<String>::new());
    assert_eq!(
        imported_file(&back, "z")["text"]["body"]["$value"]["lineHeight"],
        json!(1.5)
    );
    let doc: Value = serde_json::from_str(&export(&back.0, None)).unwrap();
    assert_eq!(doc["global"]["text"]["body"]["value"]["lineHeight"], "150%");

    // The same token under a group of another type is not a typography, and is left.
    let other = cross.to_string().replace("typography", "number");
    let back = import_plain(&other, "h5-cross-other");
    assert_eq!(
        imported_file(&back, "z")["text"]["body"]["$value"]["lineHeight"],
        "{lh}"
    );

    // A group type in the same set.
    let inherit = json!({ "global": {
        "alt": { "$type": "lineHeights", "lh": { "value": 24 } },
        "body": native_text(size(), "{alt.lh}")
    } });
    let back = import_plain(&inherit.to_string(), "h5-inherit");
    assert_eq!(body_height(&back, None), (json!(1.5), vec![]));
}

/// `reserved.json`. A key that starts with `$` is not a token to the parser, so a reference
/// to it is an invalid reference, and stays one.
#[test]
fn a_reference_to_a_reserved_key_is_still_invalid() {
    let document = json!({ "global": {
        "$bad": { "type": "lineHeights", "value": 24 },
        "body": native_text(json!({ "unit": "px", "value": 16 }), "{$bad}")
    } });
    let imported = import_tokens_studio(&document.to_string()).expect("import");
    assert_eq!(imported.warnings.len(), 0, "{:?}", imported.warnings);
    let back = Dir::with_files("h5-reserved", &imported.files);
    assert_eq!(
        imported_file(&back, "global")["body"]["$value"]["lineHeight"],
        "{$bad}"
    );
    let errors = check_errors(&back.0);
    assert!(
        errors
            .iter()
            .any(|e| e.contains("K002") && e.contains("$bad") && e.contains("token: body)")),
        "{errors:?}"
    );
}

// ---------------------------------------------------------------------------------------------
// Sixth review: a type from a group, `$ref` pointers, what a warning says
// ---------------------------------------------------------------------------------------------

/// The line height every set of `document`'s export has for the typography at `pointer`.
fn exported_heights(back: &Dir, pointer: &str) -> Vec<Value> {
    let doc: Value = serde_json::from_str(&export(&back.0, None)).unwrap();
    doc.as_object()
        .unwrap()
        .iter()
        .filter(|(set, _)| !set.starts_with('$'))
        .filter_map(|(_, set)| set.pointer(pointer))
        .map(|token| token["value"]["lineHeight"].clone())
        .collect()
}

/// `nativecross.json`, `sibling.json`, `extendedtype.json`, `themedtype.json`. A token is a
/// `lineHeights` token by the type it has in the theme: its own, or its group's, in the
/// same set, in another, or by way of the group its group extends.
#[test]
#[allow(clippy::too_many_lines)]
fn a_line_heights_type_from_a_group_is_read_in_each_context() {
    let size = || json!({ "unit": "px", "value": 16 });
    let body = || native_text(size(), "{heights.tight}");

    // The group type in one set and the untyped token in another.
    let nativecross = json!({
        "a": { "heights": { "$type": "lineHeights" }, "body": body() },
        "z": { "heights": { "tight": { "value": 24 } } },
        "$metadata": { "tokenSetOrder": ["a", "z"] }
    });
    // The same with a typed sibling beside the type.
    let mut sibling = nativecross.clone();
    sibling["a"]["heights"]["loose"] = json!({ "value": 32 });
    // The type by way of `$extends`.
    let extendedtype = json!({ "global": {
        "base": { "$type": "lineHeights", "loose": { "value": 32 } },
        "heights": { "$extends": "{base}", "tight": { "value": 24 } },
        "body": body()
    } });
    // A `lineHeights` group inside a set typed otherwise.
    let nested = json!({ "global": {
        "$type": "fontSizes",
        "heights": { "$type": "lineHeights", "tight": { "value": 24 } },
        "body": body()
    } });
    for (label, document, strict_clean) in [
        ("nativecross", &nativecross, false),
        ("sibling", &sibling, false),
        ("extendedtype", &extendedtype, false),
        ("nested", &nested, true),
    ] {
        let imported = import_tokens_studio(&document.to_string()).expect("import");
        assert_eq!(
            imported.warnings.len(),
            0,
            "{label}: {:?}",
            imported.warnings
        );
        let back = Dir::with_files(&format!("h6-{label}"), &imported.files);
        let (height, errors) = body_height(&back, None);
        assert_eq!(height, json!(1.5), "{label}");
        if strict_clean {
            assert_eq!(errors, Vec::<String>::new(), "{label}");
            assert_eq!(exported_heights(&back, "/body"), ["150%"], "{label}");
        } else {
            // Untyped bare integer `24` declared outside a `lineHeights` group now honestly
            // reports K202 when inheriting `$type: "dimension"` from another set.
            assert!(
                errors
                    .iter()
                    .all(|e| e.contains("K202") && e.contains("heights.tight")),
                "{label}: {errors:?}"
            );
        }
    }

    // A token that says `number` under a `lineHeights` group is a multiple, as is every
    // token of a group that says `number`.
    for (label, heights) in [
        (
            "own",
            json!({ "$type": "lineHeights", "tight": { "type": "number", "value": 1.5 } }),
        ),
        (
            "group",
            json!({ "$type": "number", "tight": { "value": 1.5 } }),
        ),
    ] {
        let document = json!({ "global": { "heights": heights, "body": body(),
            "other": { "type": "lineHeights", "value": 24 } } });
        let back = import_plain(&document.to_string(), &format!("h6-number-{label}"));
        assert_eq!(
            imported_file(&back, "global")["body"]["$value"]["lineHeight"],
            "{heights.tight}",
            "{label}"
        );
        assert_eq!(body_height(&back, None), (json!(1.5), vec![]), "{label}");
    }

    // One theme's set says `lineHeights` of the group and the other's says `number`: 24
    // pixels in light and the multiple 24 in dark. They do not fold into one.
    let themedtype = json!({
        "$themes": themes(&[("light", &["light", "common"]), ("dark", &["dark", "common"])]),
        "common": {
            "body": native_text(json!("16px"), "{heights.tight}"),
            "heights": { "tight": { "value": 24 } }
        },
        "light": { "heights": { "$type": "lineHeights" } },
        "dark": { "heights": { "$type": "number" } }
    });
    let imported = import_tokens_studio(&themedtype.to_string()).expect("import");
    assert_eq!(imported.warnings.len(), 1, "{:?}", imported.warnings);
    assert!(
        imported.warnings[0]
            .contains("1.5 in light; 24 (a number that is a multiple already) in dark"),
        "{}",
        imported.warnings[0]
    );
    let back = Dir::with_files("h6-themedtype", &imported.files);
    for theme in ["light", "dark"] {
        let errors = check_theme_errors(&back.0, theme);
        assert!(
            errors
                .iter()
                .any(|e| e.contains("K202") && e.contains("{heights.tight}px")),
            "{theme}: {errors:?}"
        );
    }
    // With the same type in both it is one multiple (the untyped integer `24` in `common`
    // inherits `$type: "dimension"` from `dark` and honestly reports K202 on `heights.tight`).
    let mut agreed = themedtype;
    agreed["dark"]["heights"]["$type"] = json!("lineHeights");
    let imported = import_tokens_studio(&agreed.to_string()).expect("import");
    assert_eq!(imported.warnings.len(), 0, "{:?}", imported.warnings);
    let back = Dir::with_files("h6-themedtype-agreed", &imported.files);
    let (height, errors) = body_height(&back, Some("dark"));
    assert_eq!(height, json!(1.5));
    assert!(
        errors
            .iter()
            .all(|e| e.contains("K202") && e.contains("heights.tight")),
        "{errors:?}"
    );
}

/// `pointer.json`, `ptrsize.json`, `ptrchain.json`, `ptrvia.json`. A `$ref` pointer to a
/// token is a reference to it wherever `{token}` is: in the line height, in the font size,
/// on the way, and in a declaration that themes share.
#[test]
#[allow(clippy::too_many_lines)]
fn a_json_pointer_to_a_token_is_a_reference_like_any_other() {
    let size = || json!({ "unit": "px", "value": 16 });
    let lh = || json!({ "type": "lineHeights", "value": 24 });
    let typography = |font_size: Value, line_height: Value| {
        json!({ "type": "typography", "value": {
            "fontFamily": "Inter", "fontSize": font_size, "fontWeight": "400",
            "lineHeight": line_height
        } })
    };
    let pointer = json!({ "global": {
        "lh": lh(), "body": typography(size(), json!({ "$ref": "#/lh/$value" }))
    } });
    let whole = json!({ "global": {
        "lh": lh(), "body": typography(size(), json!({ "$ref": "#/lh" }))
    } });
    let ptrsize = json!({ "global": {
        "lh": lh(), "size": { "type": "dimension", "value": "16px" },
        "body": typography(json!({ "$ref": "#/size/$value" }), json!("{lh}"))
    } });
    let both = json!({ "global": {
        "lh": lh(), "size": { "type": "dimension", "value": "16px" },
        "body": typography(json!({ "$ref": "#/size" }), json!({ "$ref": "#/lh/$value" }))
    } });
    // Pixels written in place beside a pointer for the font size.
    let literal = json!({ "global": {
        "size": { "type": "dimension", "value": "16px" },
        "body": typography(json!({ "$ref": "#/size/$value" }), json!("24px"))
    } });
    let ptrchain = json!({ "global": {
        "lh": lh(), "mid": { "value": { "$ref": "#/lh/$value" } },
        "body": typography(size(), json!("{mid}"))
    } });
    for (label, document) in [
        ("pointer", &pointer),
        ("whole", &whole),
        ("ptrsize", &ptrsize),
        ("both", &both),
        ("literal", &literal),
        ("ptrchain", &ptrchain),
    ] {
        let imported = import_tokens_studio(&document.to_string()).expect("import");
        assert_eq!(
            imported.warnings.len(),
            0,
            "{label}: {:?}",
            imported.warnings
        );
        let back = Dir::with_files(&format!("h6-{label}"), &imported.files);
        assert_eq!(
            imported_file(&back, "global")["body"]["$value"]["lineHeight"],
            json!(1.5),
            "{label}"
        );
        assert_eq!(body_height(&back, None), (json!(1.5), vec![]), "{label}");
        assert_eq!(exported_heights(&back, "/body"), ["150%"], "{label}");
    }

    // A pointer to a number token is a multiple already, and stays the pointer.
    let number = json!({ "global": {
        "n": { "type": "number", "value": 1.5 }, "other": lh(),
        "body": typography(size(), json!({ "$ref": "#/n/$value" }))
    } });
    let back = import_plain(&number.to_string(), "h6-ptr-number");
    assert_eq!(
        imported_file(&back, "global")["body"]["$value"]["lineHeight"],
        json!({ "$ref": "#/n/$value" })
    );
    assert_eq!(body_height(&back, None), (json!(1.5), vec![]));

    // A pointer into another typography's value is that typography's line height, once
    // it is converted: left as it is, and right.
    let property = json!({ "global": {
        "lh": lh(), "base": typography(size(), json!("{lh}")),
        "body": typography(size(), json!({ "$ref": "#/base/$value/lineHeight" }))
    } });
    let back = import_plain(&property.to_string(), "h6-ptr-property");
    let tokens = imported_file(&back, "global");
    assert_eq!(tokens["base"]["$value"]["lineHeight"], json!(1.5));
    assert_eq!(
        tokens["body"]["$value"]["lineHeight"],
        json!({ "$ref": "#/base/$value/lineHeight" })
    );
    assert_eq!(body_height(&back, None), (json!(1.5), vec![]));

    // Shared by themes that disagree: reported like `{lh}`, and nothing generated.
    let ptrvia = shared_by_two(json!({
        "body": typography(json!("16px"), json!({ "$ref": "#/lh/$value" }))
    }));
    let imported = import_tokens_studio(&ptrvia.to_string()).expect("import");
    assert_eq!(imported.warnings.len(), 1, "{:?}", imported.warnings);
    let warning = &imported.warnings[0];
    for part in [
        r##"line height {"$ref":"#/lh/$value"} was not converted"##,
        "1.5 in light; 1.25 in dark",
        r##"It is left as written ({"$ref":"#/lh/$value"})"##,
    ] {
        assert!(warning.contains(part), "{part}: {warning}");
    }
    let back = Dir::with_files("h6-ptrvia", &imported.files);
    assert_eq!(
        imported_file(&back, "common")["body"]["$value"]["lineHeight"],
        json!({ "$ref": "#/lh/$value" })
    );
    for theme in ["light", "dark"] {
        let errors = check_theme_errors(&back.0, theme);
        assert!(
            errors
                .iter()
                .any(|e| e.contains("K202") && e.contains("token: body)")),
            "{theme}: {errors:?}"
        );
    }
}

/// `mixedsize.json`, `missingsize.json`, `mixednumber.json`, `allmissing.json`. The warning
/// says what each theme comes to and, where that is nothing, which field is why.
#[test]
fn the_warning_names_the_field_that_keeps_a_theme_from_a_multiple() {
    let sized = |dark: Value| {
        json!({
            "$themes": themes(&[("light", &["light", "common"]), ("dark", &["dark", "common"])]),
            "common": { "body": native_text(json!("{size}"), "24px") },
            "light": { "size": { "type": "dimension", "value": "16px" } },
            "dark": dark
        })
    };
    // Literal pixels in both themes; the font size is pixels in one and `rem` in the other.
    let mixedsize = sized(json!({ "size": { "type": "dimension", "value": "1rem" } }));
    let imported = import_tokens_studio(&mixedsize.to_string()).expect("import");
    assert_eq!(imported.warnings.len(), 1, "{:?}", imported.warnings);
    let warning = &imported.warnings[0];
    for part in [
        "line height 24px was not converted",
        "1.5 in light; multiple cannot be determined (24px, and font size 1rem is not a positive px size) in dark",
        "It is left as written (24px)",
    ] {
        assert!(warning.contains(part), "{part}: {warning}");
    }
    let back = Dir::with_files("h6-mixedsize", &imported.files);
    assert_eq!(
        imported_file(&back, "common")["body"]["$value"]["lineHeight"],
        "24px"
    );
    for theme in ["light", "dark"] {
        let errors = check_theme_errors(&back.0, theme);
        assert!(
            errors.iter().any(|e| e.contains("K202")),
            "{theme}: {errors:?}"
        );
    }

    // The font size is not there at all in dark: the warning says so, and does not
    // promise K202 where the check stops at the reference.
    let missingsize = sized(json!({}));
    let imported = import_tokens_studio(&missingsize.to_string()).expect("import");
    let warning = &imported.warnings[0];
    for part in [
        "multiple cannot be determined (24px, and font size {size} does not resolve) in dark",
        "(K202, or first an unresolved reference)",
    ] {
        assert!(warning.contains(part), "{part}: {warning}");
    }
    let back = Dir::with_files("h6-missingsize", &imported.files);
    let light = check_theme_errors(&back.0, "light");
    assert!(light.iter().any(|e| e.contains("K202")), "{light:?}");
    let dark = check_theme_errors(&back.0, "dark");
    assert!(
        dark.iter()
            .any(|e| e.contains("K101") && e.contains("token: body)")),
        "{dark:?}"
    );

    // Pixels in light and an ordinary multiple in dark.
    let mixed = |dark: f64| {
        json!({
            "$themes": themes(&[("light", &["light", "common"]), ("dark", &["dark", "common"])]),
            "common": { "body": native_text(json!("16px"), "{lh}") },
            "light": {
                "lh": { "value": "{lightHeight}" },
                "lightHeight": { "type": "lineHeights", "value": 24 }
            },
            "dark": { "lh": { "type": "number", "value": dark } }
        })
    };
    let imported = import_tokens_studio(&mixed(1.25).to_string()).expect("import");
    assert_eq!(imported.warnings.len(), 1, "{:?}", imported.warnings);
    assert!(
        imported.warnings[0]
            .contains("1.5 in light; 1.25 (a number that is a multiple already) in dark"),
        "{}",
        imported.warnings[0]
    );
    // The same multiple by both ways is one multiple.
    let imported = import_tokens_studio(&mixed(1.5).to_string()).expect("import");
    assert_eq!(imported.warnings.len(), 0, "{:?}", imported.warnings);
    let back = Dir::with_files("h6-mixednumber-same", &imported.files);
    assert_eq!(body_height(&back, Some("light")), (json!(1.5), vec![]));
    assert_eq!(body_height(&back, Some("dark")), (json!(1.5), vec![]));

    // No theme has the token: as written, K101 in each, and nothing to warn of.
    let allmissing = json!({
        "$themes": themes(&[("light", &["light", "common"]), ("dark", &["dark", "common"])]),
        "common": { "body": native_text(json!("16px"), "{lh}"),
                    "other": { "type": "lineHeights", "value": "{lh}" } },
        "light": {}, "dark": {}
    });
    let imported = import_tokens_studio(&allmissing.to_string()).expect("import");
    assert_eq!(imported.warnings.len(), 0, "{:?}", imported.warnings);
    let back = Dir::with_files("h6-allmissing", &imported.files);
    assert_eq!(
        imported_file(&back, "common")["body"]["$value"]["lineHeight"],
        "{lh}"
    );
}

/// `multihop.json`. A chain through three sets and a `$root`.
#[test]
fn a_chain_of_references_through_three_sets_ends_at_the_native_height() {
    let document = json!({
        "a": {
            "body": native_text(json!({ "unit": "px", "value": 16 }), "{heights.tight}"),
            "heights": { "tight": { "value": "{mid.$root}" } }
        },
        "b": { "mid": { "$root": { "value": "{end}" } } },
        "c": { "end": { "type": "lineHeights", "value": 24 } }
    });
    let imported = import_tokens_studio(&document.to_string()).expect("import");
    assert_eq!(imported.warnings.len(), 0, "{:?}", imported.warnings);
    let back = Dir::with_files("h6-multihop", &imported.files);
    assert_eq!(body_height(&back, None), (json!(1.5), vec![]));
}

// ---------------------------------------------------------------------------------------------
// Seventh review: sets no theme enables, numbers beside pointers, types a set hands down
// ---------------------------------------------------------------------------------------------

/// The tokens of every set and the resolver document of an import, without the set named
/// `without`.
fn files_without(
    imported: &kento_compiler::ImportedProject,
    without: &str,
) -> BTreeMap<PathBuf, String> {
    let dropped = PathBuf::from(format!("tokens/{without}.tokens.json"));
    imported
        .files
        .iter()
        .filter(|(path, _)| **path != dropped)
        .map(|(path, contents)| (path.clone(), contents.clone()))
        .collect()
}

/// `numbers.json`, `numbersdisabled.json`, `offonly.json`, `numbersgroup.json`,
/// `numbersext.json`, `numbersmissing.json`. A typography shared by themes that give its
/// reference ordinary numbers is two multiples by one reference, and nothing to convert:
/// a `lineHeights` token that no theme has behind that reference changes nothing.
#[test]
fn a_native_height_no_theme_uses_leaves_references_to_numbers_alone() {
    let number =
        |value: f64| json!({ "heights": { "tight": { "type": "number", "value": value } } });
    let document = |common_more: Value, dark: Value, disabled: Option<Value>| {
        let mut common = json!({ "body": native_text(json!("16px"), "{heights.tight}") });
        for (key, value) in common_more.as_object().unwrap() {
            common[key] = value.clone();
        }
        let mut document = json!({
            "$themes": themes(&[("light", &["light", "common"]), ("dark", &["dark", "common"])]),
            "common": common, "light": number(1.5), "dark": dark
        });
        if let Some(disabled) = disabled {
            document["disabled"] = disabled;
        }
        document
    };
    let native = || json!({ "heights": { "tight": { "type": "lineHeights", "value": 24 } } });
    // The control: no `lineHeights` token anywhere.
    let control =
        import_tokens_studio(&document(json!({}), number(1.25), None).to_string()).expect("import");
    assert_eq!(control.warnings.len(), 0);

    // A set no theme enables has a `lineHeights` token at the very path.
    let offonly = document(json!({}), number(1.25), Some(native()));
    let imported = import_tokens_studio(&offonly.to_string()).expect("import");
    assert_eq!(imported.warnings.len(), 0, "{:?}", imported.warnings);
    assert_eq!(files_without(&imported, "disabled"), control.files);

    // Explicit numbers under a group typed `lineHeights`; an unrelated native token beside
    // an unrelated group that extends another.
    let group = json!({ "heights": { "$type": "lineHeights", "loose": { "value": 32 } } });
    let extended = json!({
        "unused": { "type": "lineHeights", "value": 32 },
        "a": { "x": { "type": "number", "value": 1 } }, "b": { "$extends": "{a}" }
    });
    for (label, more) in [("group", &group), ("ext", &extended)] {
        let imported =
            import_tokens_studio(&document(more.clone(), number(1.25), None).to_string())
                .expect("import");
        assert_eq!(
            imported.warnings.len(),
            0,
            "{label}: {:?}",
            imported.warnings
        );
        let back = Dir::with_files(&format!("h7-numbers-{label}"), &imported.files);
        assert_eq!(
            imported_file(&back, "common")["body"]["$value"]["lineHeight"],
            "{heights.tight}",
            "{label}"
        );
        assert_eq!(
            body_height(&back, Some("light")),
            (json!(1.5), vec![]),
            "{label}"
        );
        assert_eq!(
            body_height(&back, Some("dark")),
            (json!(1.25), vec![]),
            "{label}"
        );
        let doc: Value = serde_json::from_str(&export(&back.0, None)).unwrap();
        assert_eq!(
            doc["light"]["body"]["value"]["lineHeight"], "150%",
            "{label}"
        );
        assert_eq!(
            doc["dark"]["body"]["value"]["lineHeight"], "125%",
            "{label}"
        );
    }

    // A number in light and no token in dark: light passes and dark is K101, as before.
    let missing = document(group.clone(), json!({ "heights": {} }), None);
    let imported = import_tokens_studio(&missing.to_string()).expect("import");
    assert_eq!(imported.warnings.len(), 0, "{:?}", imported.warnings);
    let back = Dir::with_files("h7-numbers-missing", &imported.files);
    assert_eq!(body_height(&back, Some("light")), (json!(1.5), vec![]));
    let dark = check_theme_errors(&back.0, "dark");
    assert!(
        dark.len() == 1 && dark[0].contains("K101") && dark[0].contains("token: body)"),
        "{dark:?}"
    );

    // Where a theme does enable the native token, it takes part: one multiple where the
    // themes agree, and a warning where they do not.
    for (dark, warnings) in [(1.5, 0), (1.25, 1)] {
        let mixed = json!({
            "$themes": themes(&[("light", &["light", "common"]), ("dark", &["dark", "common"])]),
            "common": { "body": native_text(json!("16px"), "{heights.tight}") },
            "light": native(), "dark": number(dark)
        });
        let imported = import_tokens_studio(&mixed.to_string()).expect("import");
        assert_eq!(
            imported.warnings.len(),
            warnings,
            "{dark}: {:?}",
            imported.warnings
        );
    }
}

/// `ptrnum.json`, `curlynum.json`, `ptr24.json`, `ptr24px.json`, `dtcg.json`. A bare number
/// is pixels beside a font size that is a reference, however the reference is written; it
/// is DTCG's multiple only beside a dimension written in place.
#[test]
fn a_bare_number_beside_a_referenced_font_size_is_pixels() {
    let document = |font_size: Value, line_height: Value| {
        json!({ "global": {
            "size": { "type": "dimension", "value": "16px" },
            "body": { "type": "typography", "value": {
                "fontFamily": "Inter", "fontSize": font_size, "fontWeight": "400",
                "lineHeight": line_height
            } }
        } })
    };
    let sizes = [
        ("curly", json!("{size}")),
        ("pointer", json!({ "$ref": "#/size/$value" })),
        ("whole", json!({ "$ref": "#/size" })),
    ];
    for (label, font_size) in &sizes {
        for line_height in [json!(24), json!("24"), json!("24px")] {
            let imported =
                import_tokens_studio(&document(font_size.clone(), line_height.clone()).to_string())
                    .expect("import");
            assert_eq!(imported.warnings.len(), 0, "{label} {line_height}");
            let back = Dir::with_files(&format!("h7-num-{label}"), &imported.files);
            assert_eq!(
                body_height(&back, None),
                (json!(1.5), vec![]),
                "{label} {line_height}"
            );
            assert_eq!(
                exported_heights(&back, "/body"),
                ["150%"],
                "{label} {line_height}"
            );
        }
    }
    // A dimension written in place is a DTCG document's: the number is its multiple.
    let dtcg = document(json!({ "unit": "px", "value": 16 }), json!(1.5));
    let back = import_plain(&dtcg.to_string(), "h7-num-dtcg");
    assert_eq!(body_height(&back, None), (json!(1.5), vec![]));
    // A pointer into a dimension's value is not a reference to a token, and is as it was.
    let property = document(json!({ "$ref": "#/size/$value/value" }), json!(1.5));
    let back = import_plain(&property.to_string(), "h7-num-property");
    assert_eq!(
        imported_file(&back, "global")["body"]["$value"]["lineHeight"],
        json!(1.5)
    );
}

/// `localnumber.json`, `localtype.json`, `overridenumber.json`, `overridelineHeights.json`,
/// `ordinary.json`. A token that says no type has its group's, and a later set that types
/// the group again types the token again; a token that says its type keeps it.
#[test]
fn a_type_handed_down_in_a_set_is_the_groups_to_replace() {
    let size = || json!({ "unit": "px", "value": 16 });
    let two = |first: &str, second: &str, child: Value| {
        json!({
            "a": {
                "heights": { "$type": first, "tight": child },
                "body": native_text(size(), "{heights.tight}")
            },
            "z": { "heights": { "$type": second } },
            "$metadata": { "tokenSetOrder": ["a", "z"] }
        })
    };
    let untyped = || json!({ "value": 24 });
    for (first, second, child, expected, strict_clean) in [
        // The later group type is the token's; flipping between number and dimension produces
        // a strict K202 on the mismatched leaf while still settling `body`.
        ("number", "lineHeights", untyped(), json!(1.5), false),
        ("lineHeights", "number", untyped(), json!(1.5), false),
        ("lineHeights", "lineHeights", untyped(), json!(1.5), true),
        (
            "number",
            "number",
            untyped(),
            json!("{heights.tight}"),
            true,
        ),
        // What the token says itself is not the group's to replace.
        (
            "lineHeights",
            "lineHeights",
            json!({ "type": "number", "value": 24 }),
            json!("{heights.tight}"),
            true,
        ),
        (
            "number",
            "number",
            json!({ "type": "lineHeights", "value": 24 }),
            json!(1.5),
            true,
        ),
    ] {
        let label = format!("{first}-{second}-{}", child.get("type").is_some());
        let imported =
            import_tokens_studio(&two(first, second, child).to_string()).expect("import");
        assert_eq!(
            imported.warnings.len(),
            0,
            "{label}: {:?}",
            imported.warnings
        );
        let back = Dir::with_files(&format!("h7-{label}"), &imported.files);
        assert_eq!(
            imported_file(&back, "a")["body"]["$value"]["lineHeight"],
            expected,
            "{label}"
        );
        if strict_clean {
            assert_eq!(check_errors(&back.0), Vec::<String>::new(), "{label}");
        } else {
            assert!(
                check_errors(&back.0)
                    .iter()
                    .all(|e| e.contains("K202") && e.contains("heights.tight")),
                "{label}"
            );
        }
    }

    // Per-theme group type override: untyped child inherits `$type` from its group without
    // repeating `$type` on the leaf, so each theme's group type takes effect naturally.
    let document = json!({
        "$themes": themes(&[("light", &["light", "common"]), ("dark", &["dark", "common"])]),
        "common": {
            "body": native_text(json!("16px"), "{heights.tight}"),
            "heights": { "$type": "number", "tight": { "value": 24 } }
        },
        "light": { "heights": { "$type": "lineHeights" } },
        "dark": { "heights": { "$type": "number" } },
        "$metadata": { "tokenSetOrder": ["common", "light", "dark"] }
    });
    let imported = import_tokens_studio(&document.to_string()).expect("import");
    assert_eq!(imported.warnings.len(), 1, "{:?}", imported.warnings);
    assert!(
        imported.warnings[0]
            .contains("1.5 in light; 24 (a number that is a multiple already) in dark"),
        "{}",
        imported.warnings[0]
    );
    let back = Dir::with_files("h7-local-number", &imported.files);
    // Group-level `$type` stays on the group; the untyped child has no redundant `$type`.
    assert_eq!(
        imported_file(&back, "common")["heights"]["tight"],
        json!({ "$value": 24 })
    );
    for theme in ["light", "dark"] {
        let errors = check_theme_errors(&back.0, theme);
        assert!(
            errors.iter().any(|e| e.contains("K202")),
            "{theme}: {errors:?}"
        );
    }
}

/// `keycurly.json`, `keywhole.json`, `keypointer.json`. With a root key, a `$ref` pointer
/// to the token at that key is restored to the group's `$root` like `{a.DEFAULT}`.
#[test]
fn a_root_key_is_restored_in_json_pointers() {
    let key = RootKey::new("DEFAULT").unwrap();
    let document = |line_height: Value| {
        json!({ "global": {
            "alt": { "lh": { "DEFAULT": { "type": "lineHeights", "value": 24 } } },
            "body": { "type": "typography", "value": {
                "fontFamily": "Inter", "fontSize": { "unit": "px", "value": 16 },
                "fontWeight": "400", "lineHeight": line_height
            } },
            // Text that only looks like one, and a pointer to something else.
            "note": { "type": "other", "value": "#/alt/lh/DEFAULT" },
            "other": { "type": "number", "value": { "$ref": "#/alt/lh/DEFAULTS" } }
        } })
    };
    for (label, line_height) in [
        ("curly", json!("{alt.lh.DEFAULT}")),
        ("whole", json!({ "$ref": "#/alt/lh/DEFAULT" })),
        ("pointer", json!({ "$ref": "#/alt/lh/DEFAULT/$value" })),
    ] {
        let imported = import_tokens_studio_with(&document(line_height).to_string(), Some(&key))
            .expect("import");
        let back = Dir::with_files(&format!("h7-key-{label}"), &imported.files);
        let tokens = imported_file(&back, "global");
        assert_eq!(
            tokens["alt"]["lh"]["$root"]["$value"],
            json!({ "unit": "px", "value": 24.0 }),
            "{label}"
        );
        assert_eq!(
            tokens["body"]["$value"]["lineHeight"],
            json!(1.5),
            "{label}"
        );
        assert_eq!(tokens["note"]["$value"], "#/alt/lh/DEFAULT", "{label}");
        assert_eq!(
            tokens["other"]["$value"],
            json!({ "$ref": "#/alt/lh/DEFAULTS" }),
            "{label}"
        );
    }
    // A pointer that is not converted keeps its form, with the key restored.
    let kept = json!({ "global": {
        "n": { "DEFAULT": { "type": "number", "value": 1.5 } },
        "a": { "type": "number", "value": { "$ref": "#/n/DEFAULT/$value" } },
        "b": { "type": "number", "value": { "$ref": "#/n/DEFAULT" } }
    } });
    let imported = import_tokens_studio_with(&kept.to_string(), Some(&key)).expect("import");
    let back = Dir::with_files("h7-key-kept", &imported.files);
    let tokens = imported_file(&back, "global");
    assert_eq!(tokens["a"]["$value"], json!({ "$ref": "#/n/$root/$value" }));
    assert_eq!(tokens["b"]["$value"], json!({ "$ref": "#/n/$root" }));
    assert_eq!(check_errors(&back.0), Vec::<String>::new());
    // Without a root key nothing is restored.
    let imported = import_tokens_studio(&kept.to_string()).expect("import");
    assert!(imported.files[Path::new("tokens/global.tokens.json")].contains("#/n/DEFAULT/$value"));
}

/// `zerosize.json`. A font size of no pixels is pixels, and nothing to divide by.
#[test]
fn a_font_size_of_zero_is_told_as_not_a_positive_size() {
    let document = json!({
        "$themes": themes(&[("light", &["light", "common"]), ("dark", &["dark", "common"])]),
        "common": { "body": native_text(json!("{size}"), "24px") },
        "light": { "size": { "type": "dimension", "value": "16px" } },
        "dark": { "size": { "type": "dimension", "value": "0px" } }
    });
    let imported = import_tokens_studio(&document.to_string()).expect("import");
    assert_eq!(imported.warnings.len(), 1, "{:?}", imported.warnings);
    assert!(
        imported.warnings[0].contains("font size 0px is not a positive px size"),
        "{}",
        imported.warnings[0]
    );
}

// ---------------------------------------------------------------------------------------------
// Eighth review: nested group $extends, property-pointer font sizes, RFC 6901 root keys
// ---------------------------------------------------------------------------------------------

/// `ad-extends-nested-direct-control.json`, `ad-extends-shared-themes.json`. Extending an
/// untyped subgroup of a `lineHeights` group preserves the inherited `lineHeights` type
/// unless the destination group overrides it.
#[test]
fn extending_an_untyped_nested_line_heights_group_preserves_native_heights() {
    let document = json!({
        "global": {
            "heights": {
                "$type": "lineHeights",
                "sub": {
                    "loose": { "value": 24 },
                    "inner": { "loose": { "value": 24 } }
                }
            },
            "copy": { "$extends": "{heights.sub}" },
            "deep": { "$extends": "{heights.sub.inner}" },
            "body": native_text(json!("16px"), "{copy.loose}"),
            "bodyDeep": native_text(json!("16px"), "{deep.loose}"),
            "bodyInner": native_text(json!("16px"), "{copy.inner.loose}"),
            "direct": native_text(json!("16px"), "{heights.sub.loose}")
        }
    });
    let imported = import_tokens_studio(&document.to_string()).expect("import");
    assert_eq!(imported.warnings.len(), 0, "{:?}", imported.warnings);
    let back = Dir::with_files("h8-extends-nested", &imported.files);
    assert_eq!(check_errors(&back.0), Vec::<String>::new());
    let exported: Value = serde_json::from_str(&export(&back.0, None)).unwrap();
    for name in ["body", "bodyDeep", "bodyInner", "direct"] {
        assert_eq!(
            exported["global"][name]["value"]["lineHeight"], "150%",
            "{name}"
        );
    }

    // Two themes where dark explicitly types the destination as `lineHeights`: both agree.
    let shared = json!({
        "common": {
            "heights": {
                "$type": "lineHeights",
                "sub": { "loose": { "value": 24 } }
            },
            "copy": { "$extends": "{heights.sub}" },
            "body": native_text(json!("16px"), "{copy.loose}")
        },
        "light": {},
        "dark": { "copy": { "$type": "lineHeights" } },
        "$metadata": { "tokenSetOrder": ["common", "light", "dark"] },
        "$themes": themes(&[("light", &["common", "light"]), ("dark", &["common", "dark"])])
    });
    let imported = import_tokens_studio(&shared.to_string()).expect("import");
    assert_eq!(imported.warnings.len(), 0, "{:?}", imported.warnings);
    let back = Dir::with_files("h8-extends-shared", &imported.files);
    assert_eq!(body_height(&back, Some("light")), (json!(1.5), vec![]));
    assert_eq!(body_height(&back, Some("dark")), (json!(1.5), vec![]));

    // Cross-set override on the ancestor group still takes effect per theme: untyped `24`
    // inherits `dimension` in light (1.5) and `number` in dark (24).
    let overridden = json!({
        "common": {
            "heights": {
                "$type": "number",
                "sub": { "loose": { "value": 24 } }
            },
            "copy": { "$extends": "{heights.sub}" },
            "body": native_text(json!("16px"), "{copy.loose}")
        },
        "light": { "heights": { "$type": "lineHeights" } },
        "dark": { "heights": { "$type": "number" } },
        "$metadata": { "tokenSetOrder": ["common", "light", "dark"] },
        "$themes": themes(&[("light", &["common", "light"]), ("dark", &["common", "dark"])])
    });
    let imported = import_tokens_studio(&overridden.to_string()).expect("import");
    assert_eq!(imported.warnings.len(), 1, "{:?}", imported.warnings);
    assert!(
        imported.warnings[0]
            .contains("1.5 in light; 24 (a number that is a multiple already) in dark"),
        "{}",
        imported.warnings[0]
    );
}

/// `ad-dtcg-property-alias.json`, `ad-pointer-through-property-alias.json`,
/// `ad-pointer-through-property-curly.json`, `ad-property-native-height.json`,
/// `ad-property-alias-shared-themes.json`. A DTCG `$value` typography keeps its numeric
/// multiple beside a font-size alias, while Tokens Studio pixel heights resolve font-size
/// alias chains that end in a property pointer (`#/base/$value/fontSize`).
#[test]
fn font_size_aliases_ending_in_property_pointers_preserve_dtcg_and_convert_pixels() {
    // DTCG `$value` typography with numeric multiple `1.5` beside a whole-token pointer to
    // a property-pointer dimension stays `1.5` (`150%`).
    let dtcg = json!({
        "global": {
            "base": {
                "$type": "typography",
                "$value": {
                    "fontFamily": "Inter", "fontWeight": 400,
                    "fontSize": { "value": 16, "unit": "px" }, "lineHeight": 1.5
                }
            },
            "size": { "$type": "dimension", "$value": { "$ref": "#/base/$value/fontSize" } },
            "body": {
                "$type": "typography",
                "$value": {
                    "fontFamily": "Inter", "fontWeight": 400,
                    "fontSize": { "$ref": "#/size/$value" }, "lineHeight": 1.5
                }
            }
        }
    });
    let imported = import_tokens_studio(&dtcg.to_string()).expect("import");
    assert_eq!(imported.warnings.len(), 0, "{:?}", imported.warnings);
    let back = Dir::with_files("h8-dtcg-prop-alias", &imported.files);
    assert_eq!(body_height(&back, None), (json!(1.5), vec![]));
    let exported: Value = serde_json::from_str(&export(&back.0, None)).unwrap();
    assert_eq!(exported["global"]["body"]["value"]["lineHeight"], "150%");

    // Tokens Studio bare `24` (pointer and curly) and `{lh}` through a property-pointer size.
    for (label, font_size, line_height) in [
        ("ptr", json!({ "$ref": "#/size/$value" }), json!(24)),
        ("curly", json!("{size}"), json!(24)),
        ("native", json!({ "$ref": "#/size/$value" }), json!("{lh}")),
    ] {
        let doc = json!({
            "global": {
                "base": {
                    "type": "typography",
                    "value": {
                        "fontFamily": "Inter", "fontWeight": "400",
                        "fontSize": "16px", "lineHeight": "150%"
                    }
                },
                "size": { "type": "dimension", "value": { "$ref": "#/base/$value/fontSize" } },
                "lh": { "type": "lineHeights", "value": 24 },
                "body": {
                    "type": "typography",
                    "value": {
                        "fontFamily": "Inter", "fontWeight": "400",
                        "fontSize": font_size, "lineHeight": line_height
                    }
                }
            }
        });
        let imported = import_tokens_studio(&doc.to_string()).expect("import");
        assert_eq!(
            imported.warnings.len(),
            0,
            "{label}: {:?}",
            imported.warnings
        );
        let back = Dir::with_files(&format!("h8-prop-{label}"), &imported.files);
        assert_eq!(body_height(&back, None), (json!(1.5), vec![]), "{label}");
        let exported: Value = serde_json::from_str(&export(&back.0, None)).unwrap();
        assert_eq!(
            exported["global"]["body"]["value"]["lineHeight"], "150%",
            "{label}"
        );
    }

    // Two themes: literal 16px in light and property-pointer 16px in dark agree on 1.5.
    let shared = json!({
        "common": {
            "base": {
                "type": "typography",
                "value": {
                    "fontFamily": "Inter", "fontWeight": "400",
                    "fontSize": "16px", "lineHeight": "150%"
                }
            },
            "body": {
                "type": "typography",
                "value": {
                    "fontFamily": "Inter", "fontWeight": "400",
                    "fontSize": { "$ref": "#/size/$value" }, "lineHeight": 24
                }
            }
        },
        "light": { "size": { "type": "dimension", "value": "16px" } },
        "dark": { "size": { "type": "dimension", "value": { "$ref": "#/base/$value/fontSize" } } },
        "$metadata": { "tokenSetOrder": ["common", "light", "dark"] },
        "$themes": themes(&[("light", &["common", "light"]), ("dark", &["common", "dark"])])
    });
    let imported = import_tokens_studio(&shared.to_string()).expect("import");
    assert_eq!(imported.warnings.len(), 0, "{:?}", imported.warnings);
    let back = Dir::with_files("h8-prop-shared", &imported.files);
    assert_eq!(body_height(&back, Some("light")), (json!(1.5), vec![]));
    assert_eq!(body_height(&back, Some("dark")), (json!(1.5), vec![]));
}

/// `clean-ad-key-a-b.json`, `clean-ad-key-a~b.json`, `clean-ad-key-~1.json`. Root keys
/// containing `/` or `~` are restored in RFC 6901-escaped JSON Pointers while preserving
/// the encoded parent path and arbitrary strings.
#[test]
fn root_keys_with_slashes_and_tildes_are_restored_in_json_pointers() {
    for (raw_key, encoded_key) in [("a/b", "a~1b"), ("a~b", "a~0b"), ("~1", "~01")] {
        let key = RootKey::new(raw_key).unwrap();
        let document = json!({
            "global": {
                "g/h~q": {
                    raw_key: { "type": "lineHeights", "value": 24 }
                },
                "body": {
                    "type": "typography",
                    "value": {
                        "fontFamily": "Inter", "fontWeight": "400", "fontSize": "16px",
                        "lineHeight": { "$ref": format!("#/g~1h~0q/{encoded_key}/$value") }
                    }
                },
                "rhythm": {
                    "type": "dimension",
                    "value": { "$ref": format!("#/g~1h~0q/{encoded_key}") }
                },
                "plain": {
                    "type": "fontFamily",
                    "value": format!("#/g~1h~0q/{encoded_key}")
                }
            }
        });
        let imported =
            import_tokens_studio_with(&document.to_string(), Some(&key)).expect("import");
        assert_eq!(
            imported.warnings.len(),
            0,
            "{raw_key}: {:?}",
            imported.warnings
        );
        let back = Dir::with_files(
            &format!("h8-key-{}", raw_key.replace(['/', '~'], "_")),
            &imported.files,
        );
        let tokens = imported_file(&back, "global");
        assert_eq!(
            tokens["g/h~q"]["$root"]["$value"],
            json!({ "unit": "px", "value": 24.0 }),
            "{raw_key}"
        );
        assert_eq!(
            tokens["body"]["$value"]["lineHeight"],
            json!(1.5),
            "{raw_key}"
        );
        assert_eq!(
            tokens["rhythm"]["$value"],
            json!({ "$ref": "#/g~1h~0q/$root" }),
            "{raw_key}"
        );
        assert_eq!(
            tokens["plain"]["$value"],
            format!("#/g~1h~0q/{encoded_key}"),
            "{raw_key}"
        );
        assert_eq!(check_errors(&back.0), Vec::<String>::new(), "{raw_key}");
    }
}

/// Standalone percentage `lineHeights` (`"150%"`) and `opacity` (`"50%"`) tokens convert
/// directly to DTCG `number` ratios, preserving live aliases across themes, and group-level
/// `$type` placement is kept DRY instead of stamped onto every untyped child.
#[test]
fn standalone_percentage_line_heights_and_opacity_preserve_aliases_and_group_types() {
    let document = json!({
        "$themes": themes(&[("light", &["common", "light"]), ("dark", &["common", "dark"])]),
        "common": {
            "color": {
                "type": "color",
                "brand": { "value": "#0055ff" }
            },
            "lineHeights": {
                "type": "lineHeights",
                "tight": { "value": "120%" },
                "body": { "value": "150%" }
            },
            "opacity": {
                "type": "opacity",
                "muted": { "value": "50%" },
                "full": { "value": "100%" }
            },
            "body": {
                "type": "typography",
                "value": {
                    "fontFamily": "Inter",
                    "fontWeight": "400",
                    "fontSize": "16px",
                    "lineHeight": "{lineHeights.body}"
                }
            }
        },
        "light": {
            "lineHeights": {
                "body": { "type": "lineHeights", "value": "150%" }
            }
        },
        "dark": {
            "lineHeights": {
                "body": { "type": "lineHeights", "value": "125%" }
            }
        }
    });
    let imported = import_tokens_studio(&document.to_string()).expect("import");
    assert_eq!(imported.warnings, Vec::<String>::new());

    let back = Dir::with_files("ts-pct-and-groups", &imported.files);
    let common = imported_file(&back, "common");

    // Author's group `$type` stays on the group; untyped children omit redundant `$type`.
    assert_eq!(common["color"]["$type"], "color");
    assert!(common["color"]["brand"].get("$type").is_none());
    assert_eq!(common["lineHeights"]["$type"], "number");
    assert_eq!(common["lineHeights"]["tight"], json!({ "$value": 1.2 }));
    assert_eq!(common["lineHeights"]["body"], json!({ "$value": 1.5 }));
    assert_eq!(common["opacity"]["$type"], "number");
    assert_eq!(common["opacity"]["muted"], json!({ "$value": 0.5 }));
    assert_eq!(common["opacity"]["full"], json!({ "$value": 1.0 }));
    // Live alias stays intact across themes with different percentage ratios!
    assert_eq!(
        common["body"]["$value"]["lineHeight"],
        json!("{lineHeights.body}")
    );

    for (theme, expected) in [("light", 1.5), ("dark", 1.25)] {
        assert_eq!(check_theme_errors(&back.0, theme), Vec::<String>::new());
        let cfg = Config::load(&back.0.join("kento.toml")).unwrap();
        let out = check_project(
            &cfg,
            &back.0,
            &BTreeMap::from([("theme".to_owned(), theme.to_owned())]),
        )
        .unwrap();
        let body = &out.resolved[&kento_core::TokenPath::parse("body").unwrap()];
        match &body.typed {
            Some(kento_core::TypedValue::Typography(t)) => {
                assert!((t.line_height - expected).abs() < 1e-9, "{theme}");
            }
            other => panic!("expected typography, got {other:?}"),
        }
    }
}

/// Multi-theme pixel `lineHeights` that disagree keep their live `{lh}` alias: strict
/// validation reports K202 (never silently 2400%), while lenient mode (`strict = false`)
/// resolves each theme's ratio dynamically from its pixel dimension.
#[test]
fn disagreeing_pixel_line_heights_resolve_dynamically_in_lenient_mode() {
    let document = shared_by_two(json!({
        "body": native_text(json!("16px"), "{lh}")
    }));
    let imported = import_tokens_studio(&document.to_string()).expect("import");
    assert_eq!(imported.warnings.len(), 1);
    assert!(imported.warnings[0].contains("strict = false"));

    let back = Dir::with_files("ts-pixel-lenient", &imported.files);
    // Strict mode fails K202 in both themes.
    for theme in ["light", "dark"] {
        let errors = check_theme_errors(&back.0, theme);
        assert!(
            errors
                .iter()
                .any(|e| e.contains("K202") && e.contains("token: body)")),
            "{theme}: {errors:?}"
        );
    }

    // Lenient mode resolves the live `{lh}` dimension alias dynamically per theme!
    let mut cfg = Config::load(&back.0.join("kento.toml")).unwrap();
    cfg.validation.strict = false;
    for (theme, expected) in [("light", 1.5), ("dark", 1.25)] {
        let out = check_project(
            &cfg,
            &back.0,
            &BTreeMap::from([("theme".to_owned(), theme.to_owned())]),
        )
        .unwrap();
        assert_eq!(out.error_count(), 0, "{theme}: {:?}", out.diagnostics);
        let body = &out.resolved[&kento_core::TokenPath::parse("body").unwrap()];
        match &body.typed {
            Some(kento_core::TypedValue::Typography(t)) => {
                assert!((t.line_height - expected).abs() < 1e-9, "{theme}");
            }
            other => panic!("expected typography in lenient mode, got {other:?}"),
        }
    }
}
