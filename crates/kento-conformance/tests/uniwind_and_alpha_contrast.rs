//! Tests and Tear (`tear-pbt`) properties for:
//! 1. Uniwind Tailwind v4 `@layer theme { :root { @variant <ctx> { ... } } }` generation
//! 2. Alpha-composited WCAG 2.1 contrast (`composite_over`, `contrast_ratio_over`, `[[tests.contrast]] over`)

use kento_color::{ColorComponent, ColorSpace, ColorValue};
use kento_compiler::{check_project, generate_targets, run_project_tests};
use kento_core::Config;
use kento_mcp::McpServer;
use kento_wasm::{
    build_project_wasm, check_color_contrast_json, check_color_contrast_over_json,
    composite_color_json, test_project_wasm,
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

fn srgb(r: f64, g: f64, b: f64, alpha: f64) -> ColorValue {
    ColorValue {
        color_space: ColorSpace::Srgb,
        components: [
            ColorComponent::Number(r),
            ColorComponent::Number(g),
            ColorComponent::Number(b),
        ],
        alpha,
        hex: None,
    }
}

#[allow(clippy::too_many_lines)]
fn fixture_project_files() -> (String, BTreeMap<String, String>) {
    let manifest_toml = r#"[project]
name = "wex-demo"
spec = "2025.10"
resolver = "system.resolver.json"

[targets.uniwind]
plugin = "tailwind"
output = "dist/theme.css"
contexts = true
uniwind = true

[targets.uniwind_custom]
plugin = "tailwind"
output = "dist/theme-custom.css"
contexts = true
uniwind = true
mode_selectors = { "theme=dark" = "@variant dark-hc" }

[targets.uniwind_gamut]
plugin = "tailwind"
output = "dist/theme-gamut.css"
contexts = true
uniwind = true
gamut_fallbacks = true

[targets.manual_variant]
plugin = "tailwind"
output = "dist/theme-manual.css"
contexts = true
mode_selectors = { "theme=dark" = "@variant dark" }

[validation]
strict = true

[tests]
all_contexts = true

[[tests.contrast]]
name = "primary text on page"
foreground = "color.text.primary"
background = "color.surface.page"
min_ratio = 4.5

[[tests.contrast]]
name = "primary text on tonal fill over page"
foreground = "color.text.primary"
background = "color.action.tonal"
over = "color.surface.page"
min_ratio = 4.5

[[tests.contrast]]
name = "translucent ink on page"
foreground = "color.text.translucent"
background = "color.surface.page"
min_ratio = 4.5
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
            "blue600": {
                "$value": {
                    "colorSpace": "srgb",
                    "components": [0.0, 0.447, 0.808],
                    "hex": "#0072ce"
                }
            },
            "vivid": {
                "$value": {
                    "colorSpace": "oklch",
                    "components": [0.65, 0.25, 250.0]
                }
            }
        },
        "spacing": {
            "$type": "dimension",
            "4": { "$value": { "value": 1, "unit": "rem" } }
        }
    });

    // #1111111a => rgb(17,17,17) alpha=26/255 (~0.10196) over #ffffff => #e7e7e7
    let light = json!({
        "color": {
            "$type": "color",
            "surface": {
                "page": {
                    "$value": {
                        "colorSpace": "srgb",
                        "components": [1.0, 1.0, 1.0],
                        "hex": "#ffffff"
                    }
                }
            },
            "text": {
                "primary": {
                    "$value": {
                        "colorSpace": "srgb",
                        "components": [17.0 / 255.0, 17.0 / 255.0, 17.0 / 255.0],
                        "hex": "#111111"
                    }
                },
                "translucent": {
                    "$value": {
                        "colorSpace": "srgb",
                        "components": [17.0 / 255.0, 17.0 / 255.0, 17.0 / 255.0],
                        "alpha": 0.75
                    }
                }
            },
            "action": {
                "tonal": {
                    "$value": {
                        "colorSpace": "srgb",
                        "components": [17.0 / 255.0, 17.0 / 255.0, 17.0 / 255.0],
                        "alpha": 26.0 / 255.0
                    }
                },
                "brand": {
                    "$value": {
                        "colorSpace": "oklch",
                        "components": [0.55, 0.22, 250.0]
                    }
                }
            }
        }
    });

    // #ffffff1f => rgb(255,255,255) alpha=31/255 (~0.12157) over #111111 => #2e2e2e
    let dark = json!({
        "color": {
            "$type": "color",
            "surface": {
                "page": {
                    "$value": {
                        "colorSpace": "srgb",
                        "components": [17.0 / 255.0, 17.0 / 255.0, 17.0 / 255.0],
                        "hex": "#111111"
                    }
                }
            },
            "text": {
                "primary": {
                    "$value": {
                        "colorSpace": "srgb",
                        "components": [1.0, 1.0, 1.0],
                        "hex": "#ffffff"
                    }
                },
                "translucent": {
                    "$value": {
                        "colorSpace": "srgb",
                        "components": [1.0, 1.0, 1.0],
                        "alpha": 0.75
                    }
                }
            },
            "action": {
                "tonal": {
                    "$value": {
                        "colorSpace": "srgb",
                        "components": [1.0, 1.0, 1.0],
                        "alpha": 31.0 / 255.0
                    }
                },
                "brand": {
                    "$value": {
                        "colorSpace": "oklch",
                        "components": [0.78, 0.16, 240.0]
                    }
                }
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
fn uniwind_target_emits_theme_invariants_and_all_context_variants_identically_in_cli_and_wasm() {
    let dir = temp_project_dir("uniwind");
    let (manifest_toml, files) = fixture_project_files();
    std::fs::write(dir.join("kento.toml"), &manifest_toml).unwrap();
    for (rel, body) in &files {
        let p = dir.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, body).unwrap();
    }

    let config = Config::load(&dir.join("kento.toml")).unwrap();
    let check = check_project(&config, &dir, &BTreeMap::new()).unwrap();
    let files_out = generate_targets(&config, &check, &dir).unwrap();

    let uniwind = files_out
        .iter()
        .find(|f| f.path.ends_with("theme.css"))
        .expect("theme.css generated");

    // Invariant tokens live in @theme; varying tokens live ONLY in @layer theme { :root { @variant ... } }
    let (theme_part, layer_part) = uniwind
        .contents
        .split_once("@layer theme {")
        .expect("expected @layer theme block");

    assert!(theme_part.contains("@theme {"));
    assert!(theme_part.contains("--color-blue600: #0072ce;"));
    assert!(theme_part.contains("--spacing-4: 1rem;"));
    assert!(
        !theme_part.contains("--color-surface-page:"),
        "varying token should not be duplicated in @theme:\n{}",
        uniwind.contents
    );

    assert!(layer_part.contains(":root {"));
    assert!(layer_part.contains("@variant dark {"));
    assert!(layer_part.contains("@variant light {"));
    assert!(layer_part.contains("--color-surface-page: #111111;"));
    assert!(layer_part.contains("--color-surface-page: #ffffff;"));
    assert!(layer_part.contains("--color-text-primary: #ffffff;"));
    assert!(layer_part.contains("--color-text-primary: #111111;"));
    assert!(
        !layer_part.contains("--spacing-4:"),
        "invariant token should stay in @theme:\n{}",
        uniwind.contents
    );

    // Custom mode_selectors overrides @variant name cleanly
    let custom = files_out
        .iter()
        .find(|f| f.path.ends_with("theme-custom.css"))
        .expect("theme-custom.css generated");
    assert!(custom.contents.contains("@variant dark-hc {"));
    assert!(custom.contents.contains("@variant light {"));

    // Wide-gamut fallbacks with Uniwind emit @supports wrapping @layer theme { :root { @variant ... } }
    let gamut = files_out
        .iter()
        .find(|f| f.path.ends_with("theme-gamut.css"))
        .expect("theme-gamut.css generated");
    assert!(gamut.contents.contains("@supports (color: oklch(0 0 0)) {"));
    assert!(gamut.contents.contains("      @variant dark {"));
    assert!(gamut.contents.contains("      @variant light {"));

    // Manual mode_selectors = { "theme=dark" = "@variant dark" } also nests inside @layer theme { :root { ... } }
    let manual = files_out
        .iter()
        .find(|f| f.path.ends_with("theme-manual.css"))
        .expect("theme-manual.css generated");
    assert!(
        manual
            .contents
            .contains("@layer theme {\n  :root {\n    @variant dark {")
    );

    // WASM buildProject produces byte-identical Uniwind CSS!
    let wasm_raw = build_project_wasm(
        &manifest_toml,
        &serde_json::to_string(&files).unwrap(),
        "{}",
    );
    let wasm_val: Value = serde_json::from_str(&wasm_raw).unwrap();
    assert_eq!(wasm_val["ok"], Value::Bool(true));
    let wasm_theme = wasm_val["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["path"].as_str().unwrap().ends_with("theme.css"))
        .unwrap()["contents"]
        .as_str()
        .unwrap();
    assert_eq!(wasm_theme, uniwind.contents);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[allow(clippy::too_many_lines)]
fn alpha_composited_wcag_contrast_works_across_cli_wasm_and_mcp() {
    let dir = temp_project_dir("alpha-wcag");
    let (manifest_toml, files) = fixture_project_files();
    std::fs::write(dir.join("kento.toml"), &manifest_toml).unwrap();
    for (rel, body) in &files {
        let p = dir.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, body).unwrap();
    }

    // 1. Direct color math: #1111111a over #ffffff == #e7e7e7, contrast with #111111 >= 14.0
    let tonal_light = srgb(17.0 / 255.0, 17.0 / 255.0, 17.0 / 255.0, 26.0 / 255.0);
    let white = srgb(1.0, 1.0, 1.0, 1.0);
    let ink_dark = srgb(17.0 / 255.0, 17.0 / 255.0, 17.0 / 255.0, 1.0);
    let composited_light = tonal_light.composite_over(&white).unwrap();
    assert_eq!(composited_light.to_hex().unwrap(), "#e7e7e7");
    let ratio_light = ink_dark.contrast_ratio_over(&composited_light).unwrap();
    assert!(ratio_light > 14.0, "expected >14:1, got {ratio_light}");

    // Translucent 10% black text on white MUST fail AA (previously ignored alpha and falsely returned 21:1!)
    let faint_black = srgb(0.0, 0.0, 0.0, 0.1);
    let faint_ratio = faint_black.contrast_ratio_over(&white).unwrap();
    assert!(
        faint_ratio < 1.5,
        "10% black over white must have low contrast, got {faint_ratio}"
    );

    // 2. Native kento test across both theme=light and theme=dark
    let config = Config::load(&dir.join("kento.toml")).unwrap();
    let report = run_project_tests(&config, &dir, &BTreeMap::new()).unwrap();
    assert!(
        report.all_passed(),
        "expected all alpha-composited contrast assertions to pass: {report:#?}"
    );
    assert!(report.cases.iter().any(|c| {
        c.name
            .contains("primary text on tonal fill over page (theme=light)")
            && c.passed
            && c.message.contains("#e7e7e7")
    }));
    assert!(report.cases.iter().any(|c| {
        c.name
            .contains("primary text on tonal fill over page (theme=dark)")
            && c.passed
            && c.message.contains("#2e2e2e")
    }));

    // 3. WASM testProject matches native results
    let wasm_test_raw = test_project_wasm(
        &manifest_toml,
        &serde_json::to_string(&files).unwrap(),
        "{}",
    );
    let wasm_test: Value = serde_json::from_str(&wasm_test_raw).unwrap();
    assert_eq!(wasm_test["ok"], Value::Bool(true));
    assert_eq!(wasm_test["report"]["failed"], json!(0));

    // 4. Translucent background WITHOUT `over` fails with actionable guidance
    let mut bad_config = config.clone();
    bad_config.tests.contrast = vec![kento_core::ContrastAssertion {
        name: Some("Missing backdrop".to_owned()),
        foreground: "color.text.primary".to_owned(),
        background: "color.action.tonal".to_owned(),
        over: None,
        min_ratio: 4.5,
        contexts: Vec::new(),
    }];
    let bad_report = run_project_tests(&bad_config, &dir, &BTreeMap::new()).unwrap();
    assert!(!bad_report.all_passed());
    assert!(
        bad_report.cases.iter().any(|c| {
            c.kind == "contrast" && !c.passed && c.message.contains("specify 'over =")
        })
    );

    // 5. WASM standalone checkColorContrast + checkColorContrastOver + compositeColor
    let fg_json = serde_json::to_string(&ink_dark).unwrap();
    let tonal_json = serde_json::to_string(&tonal_light).unwrap();
    let white_json = serde_json::to_string(&white).unwrap();
    let faint_json = serde_json::to_string(&faint_black).unwrap();

    let comp_val: Value =
        serde_json::from_str(&composite_color_json(&tonal_json, &white_json)).unwrap();
    assert_eq!(comp_val["ok"], Value::Bool(true));
    assert_eq!(comp_val["css"], json!("#e7e7e7"));

    let over_val: Value = serde_json::from_str(&check_color_contrast_over_json(
        &fg_json,
        &tonal_json,
        &white_json,
    ))
    .unwrap();
    assert_eq!(over_val["ok"], Value::Bool(true));
    assert_eq!(over_val["aa_normal"], Value::Bool(true));
    assert!(over_val["ratio"].as_f64().unwrap() > 14.0);

    let faint_val: Value =
        serde_json::from_str(&check_color_contrast_json(&faint_json, &white_json)).unwrap();
    assert_eq!(faint_val["ok"], Value::Bool(true));
    assert_eq!(faint_val["aa_normal"], Value::Bool(false));
    assert!(faint_val["ratio"].as_f64().unwrap() < 1.5);

    // 6. MCP check_contrast tool supports optional `over` backdrop token
    let server = McpServer::new(dir.join("kento.toml"));
    let req = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": {
            "name": "check_contrast",
            "arguments": {
                "foreground": "color.text.primary",
                "background": "color.action.tonal",
                "over": "color.surface.page",
                "context": { "theme": "light" }
            }
        }
    });
    let resp_line = server.handle_message(&req.to_string()).unwrap();
    let resp_val: Value = serde_json::from_str(&resp_line).unwrap();
    let text = resp_val["result"]["content"][0]["text"].as_str().unwrap();
    let payload: Value = serde_json::from_str(text).unwrap();
    assert_eq!(payload["effectiveBackground"], json!("#e7e7e7"));
    assert_eq!(payload["wcag"]["aaNormal"], Value::Bool(true));

    let _ = std::fs::remove_dir_all(&dir);
}

fn rgba_gen() -> Gen<(f64, f64, f64, f64)> {
    r#gen::tuple((
        r#gen::f64_range(0.0..=1.0),
        r#gen::f64_range(0.0..=1.0),
        r#gen::f64_range(0.0..=1.0),
        r#gen::f64_range(0.0..=1.0),
    ))
}

#[tear_pbt::test(runs = 200)]
fn tear_porter_duff_composite_over_algebraic_laws() {
    property(
        (rgba_gen(), rgba_gen(), rgba_gen()),
        |_, ((r1, g1, b1, a1), (r2, g2, b2, a2), (r3, g3, b3, _))| {
            let top = srgb(r1, g1, b1, a1);
            let mid = srgb(r2, g2, b2, a2);
            let base = srgb(r3, g3, b3, 1.0);

            // Identity laws: opaque over anything = self; transparent over anything = backdrop
            let opaque_top = srgb(r1, g1, b1, 1.0);
            let out_opaque = opaque_top.composite_over(&base).unwrap();
            let rgb_opaque = out_opaque.to_srgb().unwrap();
            prop_assert!((rgb_opaque[0] - r1).abs() < 1e-9);
            prop_assert!((rgb_opaque[1] - g1).abs() < 1e-9);
            prop_assert!((rgb_opaque[2] - b1).abs() < 1e-9);
            prop_assert!((out_opaque.alpha - 1.0).abs() < 1e-9);

            let clear = srgb(r1, g1, b1, 0.0);
            let out_clear = clear.composite_over(&base).unwrap();
            let rgb_clear = out_clear.to_srgb().unwrap();
            prop_assert!((rgb_clear[0] - r3).abs() < 1e-9);
            prop_assert!((rgb_clear[1] - g3).abs() < 1e-9);
            prop_assert!((rgb_clear[2] - b3).abs() < 1e-9);

            // Associativity over an opaque base: (top over mid) over base == top over (mid over base)
            let lhs = top
                .composite_over(&mid)
                .unwrap()
                .composite_over(&base)
                .unwrap();
            let rhs = top
                .composite_over(&mid.composite_over(&base).unwrap())
                .unwrap();
            let l_rgb = lhs.to_srgb().unwrap();
            let r_rgb = rhs.to_srgb().unwrap();
            for i in 0..3 {
                prop_assert!((0.0..=1.0).contains(&l_rgb[i]));
                prop_assert!(
                    (l_rgb[i] - r_rgb[i]).abs() < 1e-9,
                    "associativity mismatch channel {i}: {} vs {}",
                    l_rgb[i],
                    r_rgb[i]
                );
            }
            prop_assert!((lhs.alpha - 1.0).abs() < 1e-9);
            prop_assert!((rhs.alpha - 1.0).abs() < 1e-9);
        },
    )
    .check();
}

#[tear_pbt::test(runs = 200)]
fn tear_alpha_composited_wcag_contrast_monotonicity_and_bounds() {
    property(
        (rgba_gen(), rgba_gen()),
        |_, ((r1, g1, b1, a_raw_1), (r2, g2, b2, a_raw_2))| {
            let (a_lo, a_hi) = if a_raw_1 <= a_raw_2 {
                (a_raw_1, a_raw_2)
            } else {
                (a_raw_2, a_raw_1)
            };
            let bg = srgb(r2, g2, b2, 1.0);
            let fg_zero = srgb(r1, g1, b1, 0.0);
            let fg_lo = srgb(r1, g1, b1, a_lo);
            let fg_hi = srgb(r1, g1, b1, a_hi);
            let fg_full = srgb(r1, g1, b1, 1.0);

            let r_zero = fg_zero.contrast_ratio_over(&bg).unwrap();
            let r_lo = fg_lo.contrast_ratio_over(&bg).unwrap();
            let r_hi = fg_hi.contrast_ratio_over(&bg).unwrap();
            let r_full = fg_full.contrast_ratio_over(&bg).unwrap();

            prop_assert!((r_zero - 1.0).abs() < 1e-9);
            prop_assert!((1.0..=21.0).contains(&r_lo));
            prop_assert!((1.0..=21.0).contains(&r_hi));
            // Lower alpha never exceeds full-opacity contrast ratio
            prop_assert!(r_lo <= r_hi + 1e-9);
            prop_assert!(r_hi <= r_full + 1e-9);
        },
    )
    .check();
}
