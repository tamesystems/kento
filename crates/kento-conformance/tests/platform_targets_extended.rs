//! Conformance and Tear (`tear-pbt`) property tests for extended built-in targets:
//! - Flutter / Dart (`flutter`, including multi-context `ThemeExtension<KentoTheme>`)
//! - SCSS / Sass (`scss`, `!default` vars + `$kento-tokens` + `$kento-themes`)
//! - Android XML Resources (`android-xml`, `values/` + `values-night/`)
//! - iOS Asset Catalog (`xcassets`, native `display-p3` + `srgb` + `dark` appearances)
//! - Tailwind CSS v3 Preset (`tailwind-v3`, static + `preserve_references` CSS var mode)
//! - `StyleX` (`stylex`, `defineVars` + `createTheme`)
//! - vanilla-extract (`vanilla-extract`, `createThemeContract` + `createTheme`)
//! - Tokens Studio bidirectional export (`tokens-studio`, round-tripped back via `import_tokens_studio`)

use kento_compiler::{check_project, generate_targets, import_tokens_studio};
use kento_core::Config;
use kento_wasm::{
    build_project_wasm, compile_android_xml_json, compile_flutter_json, compile_scss_json,
    compile_stylex_json, compile_tailwind_v3_json, compile_vanilla_extract_json,
    export_tokens_studio_json,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use tear_pbt::prelude::*;

static TEMP_COUNTER: AtomicUsize = AtomicUsize::new(0);

fn temp_project_dir(label: &str) -> PathBuf {
    let id = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("kento-{label}-{}-{id}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[allow(clippy::too_many_lines)]
fn multi_platform_fixture() -> (String, BTreeMap<String, String>) {
    let manifest_toml = r#"[project]
name = "multi-platform"
spec = "2025.10"
resolver = "system.resolver.json"

[targets.flutter]
plugin = "flutter"
output = "dist/flutter/kento_tokens.dart"
contexts = true
rem_base = 16.0

[targets.scss]
plugin = "scss"
output = "dist/scss/_tokens.scss"
contexts = true
preserve_references = true

[targets.android_xml]
plugin = "android-xml"
output = "dist/android/res/values/tokens.xml"
contexts = true
rem_base = 16.0

[targets.xcassets]
plugin = "xcassets"
output = "dist/ios/Colors.xcassets"
contexts = true

[targets.tailwind_v3]
plugin = "tailwind-v3"
output = "dist/tw3/tailwind.preset.ts"

[targets.tailwind_v3_vars]
plugin = "tailwind-v3"
output = "dist/tw3/tailwind.vars.preset.ts"
preserve_references = true

[targets.stylex]
plugin = "stylex"
output = "dist/stylex/tokens.stylex.ts"
contexts = true

[targets.vanilla_extract]
plugin = "vanilla-extract"
output = "dist/ve/tokens.css.ts"
contexts = true

[targets.tokens_studio]
plugin = "tokens-studio"
output = "dist/tokens-studio/tokens.json"
contexts = true
preserve_references = true

[validation]
strict = true
"#
    .to_owned();

    let resolver = json!({
        "version": "2025.10",
        "sets": {
            "primitives": { "sources": [{ "$ref": "tokens/primitives.tokens.json" }] }
        },
        "modifiers": {
            "theme": {
                "default": "light",
                "contexts": {
                    "light": [{ "$ref": "tokens/light.tokens.json" }],
                    "dark": [{ "$ref": "tokens/dark.tokens.json" }]
                }
            }
        },
        "resolutionOrder": [
            { "$ref": "#/sets/primitives" },
            { "$ref": "#/modifiers/theme" }
        ]
    });

    let primitives = json!({
        "color": {
            "$type": "color",
            "brand": {
                "$value": {
                    "colorSpace": "oklch",
                    "components": [0.623, 0.214, 259.815]
                },
                "$description": "Primary brand accent in OKLCH"
            },
            "white": {
                "$value": { "colorSpace": "srgb", "components": [1.0, 1.0, 1.0], "hex": "#ffffff" }
            },
            "ink": {
                "$value": { "colorSpace": "srgb", "components": [0.067, 0.067, 0.067], "hex": "#111111" }
            }
        },
        "spacing": {
            "$type": "dimension",
            "md": { "$value": { "value": 1, "unit": "rem" } }
        },
        "radius": {
            "$type": "dimension",
            "md": { "$value": { "value": 6, "unit": "px" } }
        },
        "font": {
            "family": {
                "$type": "fontFamily",
                "sans": { "$value": ["Inter", "system-ui", "sans-serif"] }
            },
            "size": {
                "$type": "dimension",
                "body": { "$value": { "value": 1, "unit": "rem" } }
            },
            "weight": {
                "$type": "fontWeight",
                "bold": { "$value": "bold" }
            }
        },
        "motion": {
            "duration": {
                "$type": "duration",
                "fast": { "$value": { "value": 150, "unit": "ms" } }
            },
            "easing": {
                "$type": "cubicBezier",
                "standard": { "$value": [0.2, 0.0, 0.0, 1.0] }
            }
        }
    });

    let light = json!({
        "color": {
            "$type": "color",
            "surface": {
                "page": { "$value": "{color.white}" }
            },
            "text": {
                "primary": { "$value": "{color.ink}" }
            },
            "overlay": {
                "$value": { "colorSpace": "srgb", "components": [0.067, 0.067, 0.067], "alpha": 0.1 }
            }
        }
    });

    let dark = json!({
        "color": {
            "$type": "color",
            "surface": {
                "page": { "$value": "{color.ink}" }
            },
            "text": {
                "primary": { "$value": "{color.white}" }
            },
            "overlay": {
                "$value": { "colorSpace": "srgb", "components": [1.0, 1.0, 1.0], "alpha": 0.12 }
            }
        }
    });

    let mut files = BTreeMap::new();
    files.insert(
        "system.resolver.json".to_owned(),
        serde_json::to_string_pretty(&resolver).unwrap(),
    );
    files.insert(
        "tokens/primitives.tokens.json".to_owned(),
        serde_json::to_string_pretty(&primitives).unwrap(),
    );
    files.insert(
        "tokens/light.tokens.json".to_owned(),
        serde_json::to_string_pretty(&light).unwrap(),
    );
    files.insert(
        "tokens/dark.tokens.json".to_owned(),
        serde_json::to_string_pretty(&dark).unwrap(),
    );

    (manifest_toml, files)
}

#[test]
#[allow(clippy::too_many_lines)]
fn all_extended_targets_compile_multi_context_identically_in_cli_and_wasm() {
    let dir = temp_project_dir("extended-targets");
    let (manifest_toml, files) = multi_platform_fixture();
    std::fs::write(dir.join("kento.toml"), &manifest_toml).unwrap();
    for (rel, body) in &files {
        let p = dir.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, body).unwrap();
    }

    let config = Config::load(&dir.join("kento.toml")).unwrap();
    let check = check_project(&config, &dir, &BTreeMap::new()).unwrap();
    assert_eq!(check.error_count(), 0);
    let generated = generate_targets(&config, &check, &dir).unwrap();

    let find = |suffix: &str| {
        generated
            .iter()
            .find(|f| f.path.to_string_lossy().ends_with(suffix))
            .unwrap_or_else(|| panic!("expected generated file ending with '{suffix}'"))
    };

    // 1. Flutter / Dart (invariant KentoTokens + multi-theme ThemeExtension<KentoTheme>)
    let flutter = find("kento_tokens.dart");
    assert!(
        flutter
            .contents
            .contains("abstract final class KentoTokens")
    );
    assert!(
        flutter
            .contents
            .contains("class KentoTheme extends ThemeExtension<KentoTheme>")
    );
    assert!(
        flutter
            .contents
            .contains("static const KentoTheme light = KentoTheme(")
    );
    assert!(
        flutter
            .contents
            .contains("static const KentoTheme dark = KentoTheme(")
    );
    assert!(flutter.contents.contains("Color.lerp("));
    assert!(flutter.contents.contains("Duration(milliseconds: 150)"));
    assert!(flutter.contents.contains("Cubic(0.2, 0.0, 0.0, 1.0)"));
    assert!(flutter.contents.contains("FontWeight.w700"));

    // 2. SCSS (!default variables, alias preservation, $kento-tokens & $kento-themes maps)
    let scss = find("_tokens.scss");
    assert!(
        scss.contents
            .contains("$color-surface-page: $color-white !default;")
    );
    assert!(scss.contents.contains("$kento-tokens: ("));
    assert!(scss.contents.contains("$kento-themes: ("));
    assert!(scss.contents.contains("'dark': ("));

    // 3. Android XML (base values/tokens.xml + qualifier values-night/tokens.xml)
    let android_base = find("values/tokens.xml");
    assert!(
        android_base
            .contents
            .contains("<color name=\"color_surface_page\">#FFFFFF</color>")
    );
    assert!(
        android_base
            .contents
            .contains("<dimen name=\"spacing_md\">16dp</dimen>")
    );
    assert!(
        android_base
            .contents
            .contains("<dimen name=\"font_size_body\">16sp</dimen>")
    );
    assert!(
        android_base
            .contents
            .contains("<integer name=\"motion_duration_fast\">150</integer>")
    );
    assert!(
        android_base
            .contents
            .contains("<color name=\"color_overlay\">#1A111111</color>")
    );

    let android_night = find("values-night/tokens.xml");
    assert!(
        android_night
            .contents
            .contains("<color name=\"color_surface_page\">#111111</color>")
    );
    assert!(
        android_night
            .contents
            .contains("<color name=\"color_text_primary\">#FFFFFF</color>")
    );
    assert!(
        !android_night.contents.contains("spacing_md"),
        "values-night should only contain context overrides"
    );

    // 4. iOS XCAssets (root Contents.json + native display-p3 OKLCH + dark luminosity appearance)
    let xc_root = find("Colors.xcassets/Contents.json");
    let xc_root_json: Value = serde_json::from_str(&xc_root.contents).unwrap();
    assert_eq!(xc_root_json["info"]["author"], json!("kento"));

    let xc_brand = find("Colors.xcassets/Brand.colorset/Contents.json");
    let xc_brand_json: Value = serde_json::from_str(&xc_brand.contents).unwrap();
    assert_eq!(
        xc_brand_json["colors"][0]["color"]["color-space"],
        json!("display-p3")
    );

    let xc_page = find("Colors.xcassets/SurfacePage.colorset/Contents.json");
    let xc_page_json: Value = serde_json::from_str(&xc_page.contents).unwrap();
    let page_colors = xc_page_json["colors"].as_array().unwrap();
    assert_eq!(page_colors.len(), 2, "expected universal + dark appearance");
    assert_eq!(
        page_colors[1]["appearances"][0]["appearance"],
        json!("luminosity")
    );
    assert_eq!(page_colors[1]["appearances"][0]["value"], json!("dark"));

    // 5. Tailwind v3 Preset (literal & var() reference modes)
    let tw3 = find("tailwind.preset.ts");
    assert!(tw3.contents.contains("export const kentoPreset ="));
    assert!(tw3.contents.contains("\"colors\""));
    assert!(tw3.contents.contains("\"spacing\""));
    assert!(tw3.contents.contains("\"borderRadius\""));
    assert!(tw3.contents.contains("\"fontFamily\""));

    let tw3_vars = find("tailwind.vars.preset.ts");
    assert!(tw3_vars.contents.contains("var(--color-surface-page)"));

    // 6. StyleX (defineVars + createTheme for dark overrides)
    let stylex = find("tokens.stylex.ts");
    assert!(
        stylex
            .contents
            .contains("import * as stylex from '@stylexjs/stylex';")
    );
    assert!(
        stylex
            .contents
            .contains("export const tokens = stylex.defineVars(")
    );
    assert!(
        stylex
            .contents
            .contains("export const darkTheme = stylex.createTheme(tokens,")
    );

    // 7. vanilla-extract (createThemeContract + lightTheme + darkTheme)
    let ve = find("tokens.css.ts");
    assert!(ve.contents.contains("createThemeContract("));
    assert!(
        ve.contents
            .contains("export const lightTheme = createTheme(vars,")
    );
    assert!(
        ve.contents
            .contains("export const darkTheme = createTheme(vars,")
    );

    // 8. Tokens Studio bidirectional export -> re-import round-trip!
    let ts_export = find("tokens-studio/tokens.json");
    let ts_json: Value = serde_json::from_str(&ts_export.contents).unwrap();
    assert!(ts_json["light"].is_object());
    assert!(ts_json["dark"].is_object());
    assert!(ts_json["$themes"].is_array());
    assert_eq!(
        ts_json["light"]["color"]["surface"]["page"]["value"],
        json!("{color.white}")
    );

    let reimported = import_tokens_studio(&ts_export.contents).unwrap();
    assert!(reimported.token_count >= 10);
    assert!(reimported.sets_imported >= 2);

    // 9. WASM buildProject matches native CLI across all targets!
    let wasm_raw = build_project_wasm(
        &manifest_toml,
        &serde_json::to_string(&files).unwrap(),
        "{}",
    );
    let wasm_val: Value = serde_json::from_str(&wasm_raw).unwrap();
    assert_eq!(wasm_val["ok"], Value::Bool(true));
    let wasm_files = wasm_val["files"].as_array().unwrap();
    assert_eq!(wasm_files.len(), generated.len());

    for suffix in [
        "kento_tokens.dart",
        "_tokens.scss",
        "values/tokens.xml",
        "values-night/tokens.xml",
        "Colors.xcassets/SurfacePage.colorset/Contents.json",
        "tailwind.preset.ts",
        "tokens.stylex.ts",
        "tokens.css.ts",
        "tokens-studio/tokens.json",
    ] {
        let native_body = &find(suffix).contents;
        let wasm_body = wasm_files
            .iter()
            .find(|f| f["path"].as_str().unwrap().ends_with(suffix))
            .unwrap()["contents"]
            .as_str()
            .unwrap();
        assert_eq!(
            wasm_body, native_body,
            "CLI/WASM drift detected in {suffix}"
        );
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[tear_pbt::test(runs = 150)]
fn tear_single_doc_wasm_compilers_are_total_and_valid_for_random_tokens() {
    let gen_input = r#gen::tuple((
        r#gen::f64_range(0.0..=1.0),
        r#gen::f64_range(0.0..=1.0),
        r#gen::f64_range(0.0..=1.0),
        r#gen::f64_range(0.0..=1.0),
        r#gen::f64_range(0.0..=256.0),
    ));

    property(gen_input, |_, (r, g, b, alpha, px)| {
        let doc = json!({
            "color": {
                "$type": "color",
                "sample": {
                    "$value": {
                        "colorSpace": "srgb",
                        "components": [r, g, b],
                        "alpha": alpha
                    }
                }
            },
            "spacing": {
                "$type": "dimension",
                "gap": { "$value": { "value": px, "unit": "px" } }
            }
        })
        .to_string();

        for (label, raw) in [
            ("flutter", compile_flutter_json(&doc)),
            ("scss", compile_scss_json(&doc, false)),
            ("android-xml", compile_android_xml_json(&doc)),
            ("tailwind-v3", compile_tailwind_v3_json(&doc, false)),
            ("stylex", compile_stylex_json(&doc)),
            ("vanilla-extract", compile_vanilla_extract_json(&doc)),
            ("tokens-studio", export_tokens_studio_json(&doc, false)),
        ] {
            let v: Value = serde_json::from_str(&raw).unwrap();
            prop_assert_eq!(
                v["ok"].as_bool(),
                Some(true),
                "target {label} failed: {raw}"
            );
            let out = v["output"].as_str().unwrap_or("");
            prop_assert!(!out.is_empty(), "target {label} emitted empty output");
        }
    })
    .check();
}
