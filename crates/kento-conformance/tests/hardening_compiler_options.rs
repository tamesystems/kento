use kento_compiler::{
    FigmaGenerator, KotlinGenerator, ReactNativeGenerator, SwiftGenerator, check_project,
    format_dtcg_str, generate_targets, import_figma_variables, import_tokens_studio,
};
use kento_core::{Config, TargetConfig};
use kento_parser::parse_str;
use kento_plugin::{GenerateContext, Generator};
use kento_resolver::resolve_graph;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;
use tear_pbt::prelude::*;

fn assert_layered_stylesheet(css: &str, base_block: &str, contexts: bool) {
    let body = css
        .strip_prefix("@layer design.tokens {\n")
        .and_then(|css| css.strip_suffix("}\n"))
        .expect("the layer encloses the entire stylesheet");
    let mut depth = 0;
    let mut blocks = Vec::new();
    for line in body.lines().map(str::trim) {
        if let Some(selector) = line.strip_suffix(" {") {
            assert_eq!(depth, 0, "{line}");
            depth += 1;
            blocks.push(selector);
        } else if line == "}" {
            assert_eq!(depth, 1, "{line}");
            depth -= 1;
        } else if line.starts_with("--") {
            assert_eq!(depth, 1, "{line}");
        }
    }
    assert_eq!(depth, 0);
    let mut expected = vec![base_block];
    if contexts {
        expected.push(r#"[data-theme="dark"]"#);
    }
    assert_eq!(blocks, expected);
}

#[test]
fn native_css_and_tailwind_share_layer_across_resolver_contexts() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/basic");
    let mut config = Config::load(&dir.join("kento.toml")).unwrap();
    let check = check_project(&config, &dir, &BTreeMap::new()).unwrap();
    assert_eq!(check.error_count(), 0, "{:?}", check.diagnostics);

    let defaults = config.targets["css"].clone();
    assert_eq!(defaults.layer, None);
    assert_eq!(defaults.rem_base.to_bits(), 16.0_f64.to_bits());

    for (plugin, block) in [("css", ":root"), ("tailwind", "@theme")] {
        for contexts in [false, true] {
            config.targets = BTreeMap::from([(
                plugin.to_owned(),
                TargetConfig {
                    plugin: plugin.to_owned(),
                    layer: Some("design.tokens".to_owned()),
                    contexts,
                    ..defaults.clone()
                },
            )]);
            let files = generate_targets(&config, &check, &dir).unwrap();
            assert_layered_stylesheet(&files[0].contents, block, contexts);
        }
    }
}

#[test]
fn virtual_build_applies_layer_and_rem_base_to_resolver_contexts() {
    let manifest = r#"
[project]
name = "hardening"
resolver = "system.resolver.json"

[targets.css]
plugin = "css"
output = "tokens.css"
layer = "design.tokens"
contexts = true

[targets.tailwind]
plugin = "tailwind"
output = "tailwind.css"
layer = "design.tokens"
contexts = true

[targets.react_native]
plugin = "react-native"
output = "tokens.ts"
rem_base = 20.0
contexts = true

[targets.figma]
plugin = "figma"
output = "figma.json"
rem_base = 20.0
contexts = true
"#;
    let resolver = json!({
        "version": "2025.10",
        "modifiers": {
            "theme": {
                "contexts": {
                    "light": [{"$ref": "light.tokens.json"}],
                    "dark": [{"$ref": "dark.tokens.json"}]
                },
                "default": "light"
            }
        },
        "resolutionOrder": [{"$ref": "#/modifiers/theme"}]
    });
    let files = json!({
        "system.resolver.json": resolver.to_string(),
        "light.tokens.json": dimension_document(1.25).to_string(),
        "dark.tokens.json": dimension_document(2.5).to_string(),
    });

    let build: Value = serde_json::from_str(&kento_wasm::build_project_json(
        manifest,
        &files.to_string(),
        "{}",
    ))
    .unwrap();
    assert_eq!(build["ok"], true, "{build}");
    let files: BTreeMap<_, _> = build["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|file| {
            (
                file["path"].as_str().unwrap(),
                file["contents"].as_str().unwrap(),
            )
        })
        .collect();

    assert_layered_stylesheet(files["tokens.css"], ":root", true);
    assert_layered_stylesheet(files["tailwind.css"], "@theme", true);
    assert!(files["tokens.ts"].contains("\"dark\": {\n    \"fixed\": 3.5,\n    \"size\": 50,"));
    assert!(files["tokens.ts"].contains("\"light\": {\n    \"fixed\": 3.5,\n    \"size\": 25,"));

    let figma: Value = serde_json::from_str(files["figma.json"]).unwrap();
    let modes = &figma["meta"]["variables"]["VariableID:size"]["valuesByMode"];
    assert_eq!(modes, &json!({"mode:1": 50.0, "mode:2": 25.0}));
}

fn dimension_document(rem: f64) -> Value {
    json!({
        "size": {"$type": "dimension", "$value": {"value": rem, "unit": "rem"}},
        "fixed": {"$type": "dimension", "$value": {"value": 3.5, "unit": "px"}}
    })
}

fn generate_dimensions(document: &Value, configured_base: f64) -> [String; 4] {
    let parsed = parse_str(&document.to_string(), None);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let resolved = resolve_graph(&parsed.graph, true);
    assert!(
        resolved.diagnostics.is_empty(),
        "{:?}",
        resolved.diagnostics
    );
    let generators: [&dyn Generator; 4] = [
        &ReactNativeGenerator,
        &SwiftGenerator,
        &KotlinGenerator,
        &FigmaGenerator,
    ];
    generators.map(|generator| {
        let target = TargetConfig {
            plugin: generator.name().to_owned(),
            output: "tokens.out".into(),
            preserve_references: false,
            contexts: false,
            sha256: None,
            layer: None,
            rem_base: configured_base,
        };
        generator
            .generate(&GenerateContext {
                graph: &parsed.graph,
                resolved: &resolved.tokens,
                target: &target,
            })
            .unwrap()
            .remove(0)
            .contents
    })
}

fn exported_dimensions(outputs: &[String; 4], name: &str) -> [f64; 4] {
    let [rn, swift, kotlin, figma] = outputs;
    let from_line = |output: &str, start: &str, end: &str| {
        output
            .lines()
            .find_map(|line| line.trim().strip_prefix(start))
            .and_then(|value| value.strip_suffix(end))
            .unwrap_or_else(|| panic!("missing {start}…{end} in {output}"))
            .parse::<f64>()
            .unwrap()
    };
    let figma: Value = serde_json::from_str(figma).unwrap();
    [
        from_line(rn, &format!("\"{name}\": "), ","),
        from_line(swift, &format!("public static let {name}: CGFloat = "), ""),
        from_line(kotlin, &format!("val {name}: Dp = "), ".dp"),
        figma["meta"]["variables"][format!("VariableID:{name}")]["valuesByMode"]["mode:1"]
            .as_f64()
            .unwrap(),
    ]
}

#[test]
fn invalid_rem_base_falls_back_across_targets() {
    let doc = dimension_document(1.25);
    let baseline = generate_dimensions(&doc, 16.0);
    assert_eq!(
        exported_dimensions(&baseline, "size").map(f64::to_bits),
        [20.0_f64.to_bits(); 4]
    );
    for invalid in [0.0, -13.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(generate_dimensions(&doc, invalid), baseline);
    }
}

#[test]
fn rem_scaling_preserves_small_fractional_values() {
    let base = 1.0 / 4_294_967_296.0;
    let outputs = generate_dimensions(&dimension_document(1.0), base);
    assert_eq!(
        exported_dimensions(&outputs, "size").map(f64::to_bits),
        [base.to_bits(); 4],
    );
}

#[tear_pbt::test(runs = 200)]
fn rem_base_scales_linearly_while_px_stays_fixed() {
    let cases = (r#gen::i16_range(-1000..=1000), r#gen::u16_range(1..=1024));
    property(cases, |_cx, (quarter_rem, quarter_base)| {
        let rem = f64::from(quarter_rem) / 4.0;
        let base = f64::from(quarter_base) / 4.0;
        let doc = dimension_document(rem);
        let normal = generate_dimensions(&doc, base);
        let doubled = generate_dimensions(&doc, base * 2.0);

        for (outputs, factor) in [(&normal, 1.0), (&doubled, 2.0)] {
            let expected = rem * base * factor;
            prop_assert_eq!(
                exported_dimensions(outputs, "size").map(f64::to_bits),
                [expected.to_bits(); 4]
            );
            prop_assert_eq!(
                exported_dimensions(outputs, "fixed").map(f64::to_bits),
                [3.5_f64.to_bits(); 4]
            );
        }
    })
    .check();
}

fn figma_document(name: &str, raw_value: &Value) -> Value {
    json!({
        "meta": {
            "variableCollections": {"collection": {"name": "Collection"}},
            "variables": {"variable": {
                "name": name,
                "variableCollectionId": "collection",
                "resolvedType": "FLOAT",
                "valuesByMode": {"mode:1": raw_value}
            }}
        }
    })
}

#[test]
fn importers_handle_unicode_hex_and_excessive_nesting() {
    let tokens_studio = json!({"base": {"accent": {"type": "color", "value": "#é0"}}});
    assert!(import_tokens_studio(&tokens_studio.to_string()).is_ok());

    let long_path = "folder/".repeat(16_384) + "value";
    let figma = figma_document(&long_path, &json!(1));
    assert!(import_figma_variables(&figma.to_string()).is_err());

    let nested = "[".repeat(512) + "0" + &"]".repeat(512);
    assert!(format_dtcg_str(&nested).is_err());
    assert!(import_tokens_studio(&nested).is_err());
    assert!(import_figma_variables(&nested).is_err());
}

fn arbitrary_json() -> Gen<Value> {
    let scalar = r#gen::one_of([
        r#gen::constant(Value::Null),
        r#gen::bool().map(Value::Bool),
        r#gen::i64_range(i64::MIN..=i64::MAX).map(|n| json!(n)),
        r#gen::string_of(r#gen::char(), 0..=12).map(Value::String),
    ]);
    r#gen::recursive_with_depth(scalar, 4, |inner| {
        r#gen::one_of([
            r#gen::vec(inner.clone(), 0..=4).map(Value::Array),
            r#gen::vec(
                r#gen::tuple((r#gen::string_of(r#gen::char(), 0..=12), inner)),
                0..=4,
            )
            .map(|entries| Value::Object(entries.into_iter().collect())),
        ])
    })
}

#[tear_pbt::test(runs = 200)]
fn importers_and_formatter_tolerate_arbitrary_and_malformed_json() {
    let bytes = r#gen::vec(r#gen::u8_range(0..=255), 0..=256);
    let text = r#gen::string_of(r#gen::char(), 0..=24);
    property(
        (bytes, text, arbitrary_json()),
        |_cx, (bytes, text, value)| {
            let arbitrary = value.to_string();
            let raw = String::from_utf8_lossy(&bytes);
            let malformed = format!("{arbitrary}\0{raw}");
            let figma = figma_document(&text, &value).to_string();
            let studio = json!({
                "base": {
                    "space": {"type": "dimension", "value": value},
                    "paint": {"type": "color", "value": format!("#{text}")}
                },
                "$themes": [value],
                "$metadata": {"tokenSetOrder": [value, "base"]}
            })
            .to_string();

            for input in [raw.as_ref(), &arbitrary, &malformed, &figma, &studio] {
                for project in [import_figma_variables(input), import_tokens_studio(input)]
                    .into_iter()
                    .flatten()
                {
                    for (path, contents) in project.files {
                        if path.extension().is_some_and(|ext| ext == "json") {
                            prop_assert!(serde_json::from_str::<Value>(&contents).is_ok());
                        }
                    }
                }
                if let Ok(formatted) = format_dtcg_str(input) {
                    prop_assert_eq!(format_dtcg_str(&formatted).unwrap(), formatted);
                }
            }
            prop_assert!(import_figma_variables(&malformed).is_err());
            prop_assert!(import_tokens_studio(&malformed).is_err());
            prop_assert!(format_dtcg_str(&malformed).is_err());
        },
    )
    .check();
}
