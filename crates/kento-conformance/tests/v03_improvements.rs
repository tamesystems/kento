//! Conformance and Tear property tests covering all Kento v0.3 improvements:
//! - `kento import css` (`import_css_variables`) & `kento import style-dictionary` (`import_style_dictionary`)
//! - CSS `light-dark()`, `base_selector`, `@property` registration, `org.kento.fluid` (`clamp()`),
//!   and `org.kento.forcedColors` (`@media (forced-colors: active)`)
//! - Web Components / Lit Constructable `CSSStyleSheet` target (`lit`)
//! - SCSS `@mixin` theme output (`mixins = true`)
//! - Multi-context `SwiftUI` (`KentoTheme` + `adaptiveColor`) and Jetpack Compose (`LocalKentoTheme`)
//! - Combined `luminosity: dark` + `contrast: high` clauses in iOS `.xcassets`
//! - Standalone DTCG 2025.10 single-file bundle (`dtcg-bundle`), Panda CSS (`panda`), and `UnoCSS` (`unocss`)

use kento_compiler::{
    check_project, generate_targets, import_css_variables, import_style_dictionary,
};
use kento_core::{Config, TargetConfig};
use kento_parser::parse_str;
use kento_resolver::resolve_graph;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use tear_pbt::prelude::*;

fn temp_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kento-v03-{label}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir");
    dir
}

fn write_files(root: &Path, files: &BTreeMap<PathBuf, String>) {
    for (rel, content) in files {
        let dest = root.join(rel);
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent).expect("mkdir parent");
        }
        std::fs::write(&dest, content).expect("write file");
    }
}

#[test]
fn import_css_round_trips_multi_context_p3_fluid_and_forced_colors_strictly() {
    let css = r#"
        :root, :host {
          --color-blue-500: #0968f6;
          --color-surface: #ffffff;
          --color-text: #111418;
          --color-link: var(--color-blue-500);
          --color-accent: light-dark(#0066cc, #92c5f9);
          --spacing-md: 16px;
          --spacing-fluid: clamp(16px, 1.25vw + 12px, 36px);
          --motion-fast: 150ms;
          --motion-ease: cubic-bezier(0.25, 0.1, 0.25, 1);
          --shadow-sm: 0px 2px 6px rgba(0, 0, 0, 0.15);
          --font-family-sans: "Inter", system-ui, sans-serif;
          --font-weight-bold: 700;
        }
        @media (color-gamut: p3) {
          :root {
            --color-blue-500: oklch(0.57 0.22 258);
          }
        }
        [data-theme="dark"] {
          --color-surface: #0e0e12;
          --color-text: #f6f7f9;
        }
        @media (forced-colors: active) {
          :root {
            --color-text: CanvasText;
            --color-link: LinkText;
          }
        }
    "#;

    let imported = import_css_variables(css).expect("import css");
    assert!(
        imported.token_count >= 10,
        "count: {}",
        imported.token_count
    );
    assert_eq!(imported.modes_imported, 2);

    let dir = temp_dir("import-css");
    write_files(&dir, &imported.files);

    let (config, base_dir) = Config::load_or_discover(Some(&dir)).expect("load imported");
    let light = check_project(&config, &base_dir, &BTreeMap::new()).expect("check light");
    assert_eq!(light.error_count(), 0, "{:?}", light.diagnostics);
    assert_eq!(light.warning_count(), 0, "{:?}", light.diagnostics);

    let mut dark_ctx = BTreeMap::new();
    dark_ctx.insert("theme".to_owned(), "dark".to_owned());
    let dark = check_project(&config, &base_dir, &dark_ctx).expect("check dark");
    assert_eq!(dark.error_count(), 0, "{:?}", dark.diagnostics);

    let outputs = generate_targets(&config, &light, &base_dir).expect("build imported");
    let out_css = outputs
        .iter()
        .find(|f| f.path.extension().and_then(|e| e.to_str()) == Some("css"))
        .expect("css output");
    assert!(out_css.contents.contains("oklch(0.57 0.22 258)"));
    assert!(
        out_css
            .contents
            .contains("clamp(16px, 1.25vw + 12px, 36px)")
    );
    assert!(out_css.contents.contains("@media (forced-colors: active)"));
    assert!(out_css.contents.contains("CanvasText"));
    assert!(out_css.contents.contains("LinkText"));
    assert!(out_css.contents.contains("[data-theme=\"dark\"]"));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn import_style_dictionary_supports_nested_v3_and_flat_modes_v4_strictly() {
    let sd_v3 = r##"{
        "color": {
            "blue": {
                "500": { "value": "#0066cc", "type": "color", "comment": "Primary brand blue" }
            },
            "action": {
                "primary": { "value": "#0066cc", "original": { "value": "{color.blue.500.value}" }, "type": "color" }
            }
        },
        "spacing": {
            "md": { "value": "16px", "type": "spacing" }
        },
        "motion": {
            "fast": { "value": "200ms", "type": "duration" }
        }
    }"##;

    let imported_v3 = import_style_dictionary(sd_v3).expect("import sd v3");
    assert_eq!(imported_v3.token_count, 4);
    let dir_v3 = temp_dir("import-sd-v3");
    write_files(&dir_v3, &imported_v3.files);
    let (cfg_v3, base_v3) = Config::load_or_discover(Some(&dir_v3)).expect("load sd v3");
    let check_v3 = check_project(&cfg_v3, &base_v3, &BTreeMap::new()).expect("check sd v3");
    assert_eq!(check_v3.error_count(), 0, "{:?}", check_v3.diagnostics);
    assert_eq!(check_v3.warning_count(), 0, "{:?}", check_v3.diagnostics);
    let prim_json = imported_v3
        .files
        .get(&PathBuf::from("tokens/primitives.tokens.json"))
        .expect("primitives");
    assert!(prim_json.contains("{color.blue.500}"));
    let _ = std::fs::remove_dir_all(&dir_v3);

    // Style Dictionary v4 flat array with `$modes` (Helios pattern)
    let sd_v4 = r##"[
        {
            "path": ["core", "blue", "500"],
            "$type": "color",
            "$value": "#1060ff"
        },
        {
            "path": ["surface", "primary"],
            "$type": "color",
            "$value": "#ffffff",
            "$modes": {
                "default": "#ffffff",
                "dark": "#161616"
            }
        },
        {
            "path": ["radius", "sm"],
            "$type": "dimension",
            "$value": "4px"
        }
    ]"##;
    let imported_v4 = import_style_dictionary(sd_v4).expect("import sd v4");
    assert_eq!(imported_v4.modes_imported, 2);
    let dir_v4 = temp_dir("import-sd-v4");
    write_files(&dir_v4, &imported_v4.files);
    let (cfg_v4, base_v4) = Config::load_or_discover(Some(&dir_v4)).expect("load sd v4");
    let check_v4 = check_project(&cfg_v4, &base_v4, &BTreeMap::new()).expect("check sd v4");
    assert_eq!(check_v4.error_count(), 0, "{:?}", check_v4.diagnostics);
    let _ = std::fs::remove_dir_all(&dir_v4);
}

#[test]
#[allow(clippy::too_many_lines)]
fn modern_css_lit_scss_mixins_fluid_forced_colors_native_and_ecosystem_targets() {
    let dir = temp_dir("all-targets");
    let primitives = r#"{
        "spacing": {
            "$type": "dimension",
            "fluid": {
                "$value": { "value": 16, "unit": "px" },
                "$extensions": {
                    "org.kento.fluid": {
                        "min": "16px",
                        "max": "32px",
                        "minViewport": "400px",
                        "maxViewport": "1200px"
                    }
                }
            }
        },
        "radius": {
            "$type": "dimension",
            "md": { "$value": { "value": 8, "unit": "px" } }
        },
        "motion": {
            "fast": { "$type": "duration", "$value": { "value": 150, "unit": "ms" } }
        }
    }"#;
    let light = r##"{
        "color": {
            "$type": "color",
            "surface": {
                "$value": { "colorSpace": "srgb", "components": [1, 1, 1], "hex": "#ffffff" },
                "$extensions": { "org.kento.forcedColors": "Canvas" }
            },
            "text": {
                "$value": { "colorSpace": "srgb", "components": [0.067, 0.078, 0.094], "hex": "#111418" },
                "$extensions": { "org.kento.forcedColors": "CanvasText" }
            }
        }
    }"##;
    let dark = r##"{
        "color": {
            "$type": "color",
            "surface": {
                "$value": { "colorSpace": "srgb", "components": [0.055, 0.055, 0.071], "hex": "#0e0e12" },
                "$extensions": { "org.kento.forcedColors": "Canvas" }
            },
            "text": {
                "$value": { "colorSpace": "srgb", "components": [0.965, 0.969, 0.976], "hex": "#f6f7f9" },
                "$extensions": { "org.kento.forcedColors": "CanvasText" }
            }
        }
    }"##;
    let resolver = r##"{
        "name": "v03-test",
        "version": "2025.10",
        "sets": { "primitives": { "sources": [{ "$ref": "primitives.tokens.json" }] } },
        "modifiers": {
            "theme": {
                "default": "light",
                "contexts": {
                    "light": [{ "$ref": "light.tokens.json" }],
                    "dark": [{ "$ref": "dark.tokens.json" }]
                }
            }
        },
        "resolutionOrder": [{ "$ref": "#/sets/primitives" }, { "$ref": "#/modifiers/theme" }]
    }"##;

    std::fs::write(dir.join("primitives.tokens.json"), primitives).unwrap();
    std::fs::write(dir.join("light.tokens.json"), light).unwrap();
    std::fs::write(dir.join("dark.tokens.json"), dark).unwrap();
    std::fs::write(dir.join("system.resolver.json"), resolver).unwrap();

    let (mut config, base_dir) = Config::load_or_discover(Some(&dir)).expect("discover");
    config.targets.clear();

    // 1. Modern CSS with light-dark(), @property, custom base_selector, forced-colors, and fluid clamp()
    config.targets.insert(
        "css".to_owned(),
        TargetConfig {
            plugin: "css".to_owned(),
            output: PathBuf::from("dist/tokens.css"),
            contexts: true,
            base_selector: Some(":root, :host".to_owned()),
            light_dark: true,
            register_properties: true,
            forced_colors: true,
            ..TargetConfig::default()
        },
    );
    // 2. Web Components / Lit Constructable CSSStyleSheet
    config.targets.insert(
        "lit".to_owned(),
        TargetConfig {
            plugin: "lit".to_owned(),
            output: PathBuf::from("dist/tokens.sheet.js"),
            contexts: true,
            ..TargetConfig::default()
        },
    );
    // 3. SCSS with @mixin theme output
    config.targets.insert(
        "scss".to_owned(),
        TargetConfig {
            plugin: "scss".to_owned(),
            output: PathBuf::from("dist/tokens.scss"),
            contexts: true,
            mixins: true,
            ..TargetConfig::default()
        },
    );
    // 4. Multi-context SwiftUI
    config.targets.insert(
        "swift".to_owned(),
        TargetConfig {
            plugin: "swift".to_owned(),
            output: PathBuf::from("dist/KentoTokens.swift"),
            contexts: true,
            ..TargetConfig::default()
        },
    );
    // 5. Multi-context Jetpack Compose
    config.targets.insert(
        "kotlin".to_owned(),
        TargetConfig {
            plugin: "kotlin".to_owned(),
            output: PathBuf::from("dist/KentoTokens.kt"),
            contexts: true,
            ..TargetConfig::default()
        },
    );
    // 6. DTCG single-file bundle
    config.targets.insert(
        "bundle".to_owned(),
        TargetConfig {
            plugin: "dtcg-bundle".to_owned(),
            output: PathBuf::from("dist/tokens.bundle.json"),
            preserve_references: true,
            ..TargetConfig::default()
        },
    );
    // 7. Panda CSS multi-context
    config.targets.insert(
        "panda".to_owned(),
        TargetConfig {
            plugin: "panda".to_owned(),
            output: PathBuf::from("dist/tokens.panda.ts"),
            contexts: true,
            ..TargetConfig::default()
        },
    );
    // 8. UnoCSS preset
    config.targets.insert(
        "unocss".to_owned(),
        TargetConfig {
            plugin: "unocss".to_owned(),
            output: PathBuf::from("dist/unocss.preset.ts"),
            ..TargetConfig::default()
        },
    );

    let check = check_project(&config, &base_dir, &BTreeMap::new()).expect("check");
    assert_eq!(check.error_count(), 0, "{:?}", check.diagnostics);

    let files = generate_targets(&config, &check, &base_dir).expect("generate all");
    let find = |suffix: &str| {
        files
            .iter()
            .find(|f| f.path.to_string_lossy().ends_with(suffix))
            .unwrap_or_else(|| panic!("missing output {suffix}"))
            .contents
            .clone()
    };

    // Assert modern CSS features
    let css = find("tokens.css");
    assert!(css.contains("@property --color-surface"), "{css}");
    assert!(css.contains("syntax: \"<color>\""), "{css}");
    assert!(css.contains(":root, :host {"), "{css}");
    assert!(css.contains("color-scheme: light dark;"), "{css}");
    assert!(css.contains("--color-surface: light-dark("), "{css}");
    assert!(css.contains("clamp(16px, 0.5rem + 2vw, 32px)"), "{css}");
    assert!(css.contains("@media (forced-colors: active)"), "{css}");
    assert!(css.contains("--color-text: CanvasText;"), "{css}");

    // Assert Lit Constructable CSSStyleSheet
    let lit = find("tokens.sheet.js");
    assert!(lit.contains("new CSSStyleSheet()"), "{lit}");
    assert!(lit.contains(":host, :root {"), "{lit}");
    assert!(lit.contains("[data-theme=\"dark\"]"), "{lit}");

    // Assert SCSS @mixin output
    let scss = find("tokens.scss");
    assert!(scss.contains("@mixin light {"), "{scss}");
    assert!(scss.contains("@mixin dark {"), "{scss}");
    assert!(scss.contains("--color-surface:"), "{scss}");

    // Assert multi-context SwiftUI
    let swift = find("KentoTokens.swift");
    assert!(
        swift.contains("public struct KentoTheme: Sendable"),
        "{swift}"
    );
    assert!(swift.contains("static let light = KentoTheme("), "{swift}");
    assert!(swift.contains("static let dark = KentoTheme("), "{swift}");
    assert!(
        swift.contains("static func adaptiveColor(light: Color, dark: Color)"),
        "{swift}"
    );
    assert!(
        swift.contains("static let adaptive = KentoTheme("),
        "{swift}"
    );

    // Assert multi-context Jetpack Compose
    let kt = find("KentoTokens.kt");
    assert!(kt.contains("data class KentoTheme("), "{kt}");
    assert!(kt.contains("val LightKentoTheme = KentoTheme("), "{kt}");
    assert!(kt.contains("val DarkKentoTheme = KentoTheme("), "{kt}");
    assert!(
        kt.contains("val LocalKentoTheme = staticCompositionLocalOf"),
        "{kt}"
    );

    // Assert DTCG single-file bundle parses back with 0 errors and preserves extensions
    let bundle = find("tokens.bundle.json");
    let parsed_bundle = parse_str(&bundle, None);
    let resolved_bundle = resolve_graph(&parsed_bundle.graph, true);
    assert!(
        parsed_bundle.diagnostics.is_empty(),
        "{:?}",
        parsed_bundle.diagnostics
    );
    assert!(
        resolved_bundle.diagnostics.is_empty(),
        "{:?}",
        resolved_bundle.diagnostics
    );
    assert!(bundle.contains("org.kento.fluid"));
    assert!(bundle.contains("org.kento.forcedColors"));

    // Assert Panda CSS
    let panda = find("tokens.panda.ts");
    assert!(panda.contains("export const semanticTokens"), "{panda}");
    assert!(panda.contains("\"_dark\""), "{panda}");
    assert!(panda.contains("clamp(16px, 0.5rem + 2vw, 32px)"), "{panda}");

    // Assert UnoCSS
    let uno = find("unocss.preset.ts");
    assert!(uno.contains("export function presetKento()"), "{uno}");
    assert!(uno.contains("\"colors\""), "{uno}");
    assert!(uno.contains("\"borderRadius\""), "{uno}");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn xcassets_emits_combined_dark_and_high_contrast_appearances_for_cisco_momentum() {
    let dir =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/real-world/cisco-momentum");
    let (mut config, base_dir) = Config::load_or_discover(Some(&dir)).expect("discover momentum");
    config.targets.clear();
    config.targets.insert(
        "ios".to_owned(),
        TargetConfig {
            plugin: "xcassets".to_owned(),
            output: PathBuf::from("dist/Colors.xcassets"),
            contexts: true,
            ..TargetConfig::default()
        },
    );
    let check = check_project(&config, &base_dir, &BTreeMap::new()).expect("check momentum");

    // Momentum's dark and high-contrast themes define colors the default (light) theme lacks.
    // A color set needs a default color, so the catalog cannot hold them: the build says so,
    // and they are left to `exclude`.
    let Err(kento_compiler::CompileError::StrandedTokens(report)) =
        generate_targets(&config, &check, &base_dir)
    else {
        panic!("colors only a non-default theme defines were dropped without a word");
    };
    assert!(
        report.0.iter().all(|t| {
            t.context.starts_with("theme=")
                && !check.resolved.keys().any(|p| p.as_str() == t.path)
                && t.reason
                    == kento_compiler::StrandedReason::NoDeclaration(
                        "default color for its color set",
                    )
        }),
        "{report}"
    );
    let target = config.targets.get_mut("ios").expect("ios target");
    target.exclude = report.0.iter().map(|t| t.path.clone()).collect();
    let files = generate_targets(&config, &check, &base_dir).expect("generate xcassets");

    let has_combined_hc_dark = files.iter().any(|f| {
        f.contents.contains("\"appearance\": \"luminosity\"")
            && f.contents.contains("\"value\": \"dark\"")
            && f.contents.contains("\"appearance\": \"contrast\"")
            && f.contents.contains("\"value\": \"high\"")
    });
    assert!(
        has_combined_hc_dark,
        "expected Cisco Momentum hc-dark context to emit combined luminosity:dark + contrast:high appearances"
    );
}

#[tear_pbt::test(runs = 200)]
fn tear_import_css_never_panics_on_arbitrary_css_input() {
    property(
        (
            r#gen::string(),
            r#gen::u8_range(0..=255),
            r#gen::u8_range(0..=255),
        ),
        |_cx, (noise, r, g)| {
            let css = format!(
                ":root {{ --c-a: #{r:02x}{g:02x}11; --noise: {noise}; }}\n.dark {{ --c-a: #112233; }}"
            );
            let res = import_css_variables(&css);
            prop_assert!(res.is_ok());
        },
    )
    .check();
}

#[tear_pbt::test(runs = 200)]
fn tear_fluid_viewport_clamp_is_finite_and_valid() {
    property(
        (
            r#gen::u16_range(8..=48),
            r#gen::u16_range(49..=120),
            r#gen::u16_range(320..=640),
            r#gen::u16_range(768..=1920),
        ),
        |_cx, (min_px, max_px, min_vp, max_vp)| {
            let doc = serde_json::json!({
                "size": {
                    "fluid": {
                        "$type": "dimension",
                        "$value": { "value": min_px, "unit": "px" },
                        "$extensions": {
                            "org.kento.fluid": {
                                "min": format!("{min_px}px"),
                                "max": format!("{max_px}px"),
                                "minViewport": format!("{min_vp}px"),
                                "maxViewport": format!("{max_vp}px")
                            }
                        }
                    }
                }
            });
            let parsed = parse_str(&doc.to_string(), None);
            let resolved = resolve_graph(&parsed.graph, true);
            prop_assert!(resolved.diagnostics.is_empty());
            let tok = resolved.tokens.values().next().expect("token");
            let clamp = kento_compiler::format_fluid_clamp(tok, 16.0).expect("clamp");
            prop_assert!(clamp.starts_with(&format!("clamp({min_px}px, ")));
            prop_assert!(clamp.ends_with(&format!(", {max_px}px)")));
            prop_assert!(!clamp.contains("NaN"));
            prop_assert!(!clamp.contains("inf"));
        },
    )
    .check();
}
