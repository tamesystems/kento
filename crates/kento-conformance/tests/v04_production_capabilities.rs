//! End-to-end tests for Kento production capabilities:
//! 1. First-class multi-context (`contexts = true`) & CSS-var (`css_vars = true`) codegen
//!    for TypeScript and React Native targets (including complete RN lowering)
//! 2. Multi-axis resolver targets (`theme` × `density`) with orthogonal CSS selectors,
//!    compound interaction overrides, multi-axis TS/RN `resolveTokens`, and multi-axis
//!    `kento test` WCAG AA/AAA assertions
//! 3. `kento audit` codebase-to-token enforcement (raw colors with `OKLab` ΔE suggestions,
//!    off-scale fontSize, raw zIndex, broken/deprecated `var(--...)`, `--unused`,
//!    baseline/ratchet mode, and text/JSON/SARIF/Markdown output)
//! 4. `kento build --check` built-in CI drift gate (library + WASM + CLI)

use kento_color::ColorValue;
use kento_compiler::{
    AuditBaseline, AuditOptions, AuditRule, DriftStatus, audit_sources, build_audit_manifest,
    check_outputs_in_memory, check_outputs_on_disk, check_project, discover_audit_sources,
    generate_targets, render_audit_markdown, render_audit_sarif, render_audit_text,
    run_project_tests, write_outputs,
};
use kento_core::Config;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use tear_pbt::prelude::*;

fn temp_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "kento-v04-{label}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir");
    dir
}

/// Builds a realistic Oracle JET Redwood-style multi-axis project:
/// - `theme`: `light` (default) | `dark` | `high-contrast`
/// - `density`: `desktop` (default) | `hmi`
///
/// Includes colors, dimensions (`rem` + `px`), durations, `zIndex`, shadows (including `none`),
/// deprecated tokens, a cross-axis alias interaction (triggering a compound override!), and
/// WCAG AA + AAA (`high-contrast`) contrast assertions.
#[allow(clippy::too_many_lines)]
fn write_redwood_multi_axis_project(root: &Path) {
    std::fs::create_dir_all(root.join("tokens/themes")).unwrap();
    std::fs::create_dir_all(root.join("tokens/density")).unwrap();
    std::fs::create_dir_all(root.join("src")).unwrap();

    std::fs::write(
        root.join("kento.toml"),
        r##"[project]
name = "rondo-redwood"
spec = "2025.10"
resolver = "system.resolver.json"

[targets.css]
plugin = "css"
output = "dist/css/tokens.css"
prefix = "rw"
preserve_references = true
contexts = true

[targets.typescript]
plugin = "typescript"
output = "dist/ts/tokens.ts"
prefix = "rw"
contexts = true
css_vars = true

[targets.typescript_static]
plugin = "typescript"
output = "dist/ts/tokens.static.ts"
prefix = "rw"
contexts = false
css_vars = false

[targets.react_native]
plugin = "react-native"
output = "dist/rn/tokens.ts"
contexts = true
rem_base = 16.0

[validation]
strict = true

[tests]
all_contexts = true
no_deprecated_refs = false

[[tests.contrast]]
name = "primary text on surface (AA)"
foreground = "color.text.primary"
background = "color.surface.canvas"
min_ratio = 4.5

[[tests.contrast]]
name = "primary text on surface (AAA high-contrast)"
foreground = "color.text.primary"
background = "color.surface.canvas"
min_ratio = 7.0
contexts = ["theme=high-contrast"]

[[tests.contrast]]
name = "brand button label on accent (HMI high-contrast)"
foreground = "color.text.onBrand"
background = "color.brand.primary"
min_ratio = 7.0
contexts = ["theme=high-contrast,density=hmi"]

[audit]
include = ["src/**/*.{ts,tsx,js,jsx,css,scss}"]
allow_colors = ["#000000"]
allow_z_index = [-1, 0, 1]
rem_base = 16.0
"##,
    )
    .unwrap();

    std::fs::write(
        root.join("system.resolver.json"),
        r##"{
  "version": "2025.10",
  "name": "rondo-redwood",
  "sets": {
    "primitives": {
      "sources": [{ "$ref": "tokens/primitives.tokens.json" }]
    },
    "semantic": {
      "sources": [{ "$ref": "tokens/semantic.tokens.json" }]
    }
  },
  "modifiers": {
    "theme": {
      "default": "light",
      "contexts": {
        "light": [{ "$ref": "tokens/themes/light.tokens.json" }],
        "dark": [{ "$ref": "tokens/themes/dark.tokens.json" }],
        "high-contrast": [{ "$ref": "tokens/themes/high-contrast.tokens.json" }]
      }
    },
    "density": {
      "default": "desktop",
      "contexts": {
        "desktop": [{ "$ref": "tokens/density/desktop.tokens.json" }],
        "hmi": [{ "$ref": "tokens/density/hmi.tokens.json" }]
      }
    }
  },
  "resolutionOrder": [
    { "$ref": "#/sets/primitives" },
    { "$ref": "#/sets/semantic" },
    { "$ref": "#/modifiers/theme" },
    { "$ref": "#/modifiers/density" }
  ]
}"##,
    )
    .unwrap();

    std::fs::write(
        root.join("tokens/primitives.tokens.json"),
        r##"{
  "palette": {
    "$type": "color",
    "brand500": {
      "$value": { "colorSpace": "srgb", "components": [0.145, 0.388, 0.922], "hex": "#2563eb" }
    },
    "brand300": {
      "$value": { "colorSpace": "srgb", "components": [0.576, 0.773, 0.992], "hex": "#93c5fd" }
    },
    "brandHC": {
      "$value": { "colorSpace": "srgb", "components": [0.0, 0.2, 0.65], "hex": "#0033a6" }
    },
    "neutral0": {
      "$value": { "colorSpace": "srgb", "components": [1.0, 1.0, 1.0], "hex": "#ffffff" }
    },
    "neutral900": {
      "$value": { "colorSpace": "srgb", "components": [0.067, 0.094, 0.153], "hex": "#111827" }
    },
    "neutral950": {
      "$value": { "colorSpace": "srgb", "components": [0.039, 0.055, 0.098], "hex": "#0a0e19" }
    },
    "danger500": {
      "$value": { "colorSpace": "srgb", "components": [0.863, 0.149, 0.149], "hex": "#dc2626" }
    },
    "unusedMint": {
      "$value": { "colorSpace": "srgb", "components": [0.2, 0.85, 0.65], "hex": "#33d9a6" }
    }
  },
  "spacing": {
    "$type": "dimension",
    "unit": { "$value": { "value": 0.25, "unit": "rem" } },
    "md": { "$value": { "value": 1, "unit": "rem" } }
  },
  "font": {
    "size": {
      "$type": "dimension",
      "sm": { "$value": { "value": 0.875, "unit": "rem" } },
      "base": { "$value": { "value": 1, "unit": "rem" } },
      "lg": { "$value": { "value": 1.25, "unit": "rem" } }
    }
  },
  "zIndex": {
    "$type": "number",
    "dropdown": { "$value": 100 },
    "modal": { "$value": 500 },
    "toast": { "$value": 1000 }
  },
  "motion": {
    "fast": { "$type": "duration", "$value": { "value": 150, "unit": "ms" } }
  },
  "shadow": {
    "$type": "shadow",
    "none": {
      "$value": [{
        "color": { "colorSpace": "srgb", "components": [0, 0, 0], "alpha": 0 },
        "offsetX": { "value": 0, "unit": "px" },
        "offsetY": { "value": 0, "unit": "px" },
        "blur": { "value": 0, "unit": "px" },
        "spread": { "value": 0, "unit": "px" }
      }]
    },
    "card": {
      "$value": [{
        "color": { "colorSpace": "srgb", "components": [0, 0, 0], "alpha": 0.16 },
        "offsetX": { "value": 0, "unit": "px" },
        "offsetY": { "value": 4, "unit": "px" },
        "blur": { "value": 12, "unit": "px" },
        "spread": { "value": 0, "unit": "px" }
      }]
    }
  }
}"##,
    )
    .unwrap();

    std::fs::write(
        root.join("tokens/semantic.tokens.json"),
        r#"{
  "color": {
    "$type": "color",
    "surface": {
      "canvas": { "$value": "{palette.neutral0}" }
    },
    "text": {
      "primary": { "$value": "{palette.neutral900}" },
      "onBrand": { "$value": "{palette.neutral0}" }
    },
    "brand": {
      "primary": { "$value": "{palette.brand500}" }
    },
    "focus": {
      "ring": { "$value": "{color.brand.primary}" }
    },
    "legacy": {
      "accent": {
        "$deprecated": "Use color.brand.primary instead",
        "$value": "{palette.brand500}"
      }
    }
  },
  "control": {
    "$type": "dimension",
    "touchTarget": { "$value": { "value": 36, "unit": "px" } },
    "gap": { "$value": { "value": 0.5, "unit": "rem" } }
  }
}"#,
    )
    .unwrap();

    std::fs::write(
        root.join("tokens/themes/light.tokens.json"),
        r#"{
  "color": {
    "$type": "color",
    "surface": { "canvas": { "$value": "{palette.neutral0}" } },
    "text": { "primary": { "$value": "{palette.neutral900}" } },
    "brand": { "primary": { "$value": "{palette.brand500}" } }
  }
}"#,
    )
    .unwrap();

    std::fs::write(
        root.join("tokens/themes/dark.tokens.json"),
        r#"{
  "color": {
    "$type": "color",
    "surface": { "canvas": { "$value": "{palette.neutral950}" } },
    "text": { "primary": { "$value": "{palette.neutral0}" } },
    "brand": { "primary": { "$value": "{palette.brand300}" } }
  }
}"#,
    )
    .unwrap();

    std::fs::write(
        root.join("tokens/themes/high-contrast.tokens.json"),
        r##"{
  "color": {
    "$type": "color",
    "surface": { "canvas": { "$value": "{palette.neutral0}" } },
    "text": { "primary": { "$value": { "colorSpace": "srgb", "components": [0, 0, 0], "hex": "#000000" } } },
    "brand": { "primary": { "$value": "{palette.brandHC}" } }
  }
}"##,
    )
    .unwrap();

    std::fs::write(
        root.join("tokens/density/desktop.tokens.json"),
        r#"{
  "control": {
    "$type": "dimension",
    "touchTarget": { "$value": { "value": 36, "unit": "px" } },
    "gap": { "$value": { "value": 0.5, "unit": "rem" } }
  }
}"#,
    )
    .unwrap();

    // Notice `color.focus.ring` in HMI aliases `{color.text.primary}` (which varies by theme!)
    // so (theme=dark, density=hmi) and (theme=high-contrast, density=hmi) create a REAL
    // non-orthogonal compound interaction!
    std::fs::write(
        root.join("tokens/density/hmi.tokens.json"),
        r#"{
  "control": {
    "$type": "dimension",
    "touchTarget": { "$value": { "value": 56, "unit": "px" } },
    "gap": { "$value": { "value": 1, "unit": "rem" } }
  },
  "font": {
    "size": {
      "$type": "dimension",
      "base": { "$value": { "value": 1.25, "unit": "rem" } }
    }
  },
  "color": {
    "$type": "color",
    "focus": {
      "ring": { "$value": "{color.text.primary}" }
    }
  }
}"#,
    )
    .unwrap();
}

#[test]
#[allow(clippy::too_many_lines)]
fn redwood_multi_axis_css_ts_rn_and_tests_end_to_end() {
    let dir = temp_dir("redwood-e2e");
    write_redwood_multi_axis_project(&dir);

    let (config, base_dir) = Config::load_or_discover(Some(&dir)).expect("load config");
    let check = check_project(&config, &base_dir, &BTreeMap::new()).expect("check");
    assert_eq!(check.error_count(), 0, "{:?}", check.diagnostics);

    let files = generate_targets(&config, &check, &base_dir).expect("generate targets");
    let get = |suffix: &str| {
        files
            .iter()
            .find(|f| f.path.to_string_lossy().ends_with(suffix))
            .unwrap_or_else(|| panic!("missing output {suffix}"))
            .contents
            .clone()
    };

    // 1. Multi-axis CSS: orthogonal independent selectors + compound override only when axes interact!
    let css = get("dist/css/tokens.css");
    assert!(css.contains("--rw-color-surface-canvas:"), "{css}");
    assert!(css.contains("[data-theme=\"dark\"] {"), "{css}");
    assert!(css.contains("[data-theme=\"high-contrast\"] {"), "{css}");
    assert!(css.contains("[data-density=\"hmi\"] {"), "{css}");
    assert!(css.contains("--rw-control-touchTarget: 56px;"), "{css}");
    // Because preserve_references = true, `--rw-color-focus-ring: var(--rw-color-text-primary)` is
    // identical across themes under `hmi` so no unnecessary compound explosion happens!
    assert!(
        !css.contains("[data-theme=\"dark\"][data-density=\"hmi\"]"),
        "orthogonal CSS with preserved references should avoid combinatorial explosion:\n{css}"
    );

    // 2. Now disable `preserve_references` on CSS so `color.focus.ring` resolves concretely and
    // verify compound selector IS emitted for the interacting combination!
    let mut concrete_cfg = config.clone();
    concrete_cfg
        .targets
        .get_mut("css")
        .unwrap()
        .preserve_references = false;
    let concrete_files = generate_targets(&concrete_cfg, &check, &base_dir).expect("concrete css");
    let concrete_css = concrete_files
        .iter()
        .find(|f| f.path.to_string_lossy().ends_with("dist/css/tokens.css"))
        .unwrap()
        .contents
        .clone();
    assert!(
        concrete_css.contains(
            "[data-theme=\"dark\"][data-density=\"hmi\"] {\n  --rw-color-focus-ring: #ffffff;\n}"
        ),
        "expected compound override for concrete alias interaction:\n{concrete_css}"
    );
    assert!(
        concrete_css.contains("[data-theme=\"high-contrast\"][data-density=\"hmi\"] {\n  --rw-color-focus-ring: #000000;\n}"),
        "expected compound override for high-contrast + hmi:\n{concrete_css}"
    );
    // And verify non-interacting tokens (like `--rw-control-touchTarget`) are NOT duplicated into compound blocks!
    let hc_hmi_block = concrete_css
        .split("[data-theme=\"high-contrast\"][data-density=\"hmi\"] {")
        .nth(1)
        .unwrap()
        .split('}')
        .next()
        .unwrap();
    assert!(!hc_hmi_block.contains("touchTarget"), "{hc_hmi_block}");

    // 3. Multi-axis TypeScript target (`contexts = true`, `css_vars = true`, `prefix = "rw"`):
    let ts = get("dist/ts/tokens.ts");
    assert!(ts.contains("export const tokens = {"), "{ts}");
    assert!(ts.contains("export const invariantTokens = {"), "{ts}");
    assert!(ts.contains("export const themes = {"), "{ts}");
    assert!(ts.contains("\"high-contrast\": {"), "{ts}");
    assert!(ts.contains("export const axes = {"), "{ts}");
    assert!(ts.contains("\"density\": {"), "{ts}");
    assert!(ts.contains("\"hmi\": {"), "{ts}");
    assert!(ts.contains("export const compoundOverrides = {"), "{ts}");
    assert!(ts.contains("\"density=hmi,theme=dark\": {"), "{ts}");
    assert!(ts.contains("export function resolveTokens("), "{ts}");
    assert!(ts.contains("export function contextAttributes("), "{ts}");
    assert!(ts.contains("export const cssVarNames = {"), "{ts}");
    assert!(
        ts.contains("\"color.brand.primary\": \"--rw-color-brand-primary\","),
        "{ts}"
    );
    assert!(
        ts.contains("\"color.brand.primary\": \"var(--rw-color-brand-primary)\","),
        "{ts}"
    );
    assert!(
        ts.contains("export function cssVar<K extends TokenName>"),
        "{ts}"
    );

    // Verify `css_vars = false` omits CSS var exports.
    let ts_static = get("dist/ts/tokens.static.ts");
    assert!(ts_static.contains("export const tokens = {"), "{ts_static}");
    assert!(!ts_static.contains("cssVars"), "{ts_static}");

    // 4. Multi-axis React Native target (`contexts = true`, `rem_base = 16.0`):
    let rn = get("dist/rn/tokens.ts");
    assert!(rn.contains("export const invariantTokens = {"), "{rn}");
    assert!(rn.contains("export const themes = {"), "{rn}");
    assert!(rn.contains("\"high-contrast\": {"), "{rn}");
    assert!(rn.contains("export const axes = {"), "{rn}");
    assert!(rn.contains("\"density\": {"), "{rn}");
    assert!(rn.contains("\"spacing.md\": 16,"), "{rn}");
    assert!(rn.contains("\"font.size.sm\": 14,"), "{rn}");
    assert!(rn.contains("\"zIndex.modal\": 500,"), "{rn}");
    assert!(rn.contains("\"motion.fast\": 150,"), "{rn}");
    // Shadow none has elevation 0, card shadow has elevation 6!
    assert!(
        rn.contains("\"shadow.none\": { shadowColor: \"#000000\", shadowOffset: { width: 0, height: 0 }, shadowOpacity: 0, shadowRadius: 0, elevation: 0 },"),
        "{rn}"
    );
    assert!(
        rn.contains("\"shadow.card\": { shadowColor: \"#000000\", shadowOffset: { width: 0, height: 4 }, shadowOpacity: 0.16, shadowRadius: 12, elevation: 6 },"),
        "{rn}"
    );
    assert!(rn.contains("export function resolveTokens("), "{rn}");
    assert!(
        rn.contains("export function createStyles(themeOrContexts: ThemeName | ContextSelection = \"light\")"),
        "{rn}"
    );

    // 5. Multi-axis declarative tests: 3 themes × 2 densities = 6 contexts, AA + AAA + compound filter!
    let report = run_project_tests(&config, &base_dir, &BTreeMap::new()).expect("run tests");
    assert!(report.all_passed(), "tests failed: {report:#?}");
    let resolution_cases: Vec<_> = report
        .cases
        .iter()
        .filter(|c| c.kind == "resolution")
        .collect();
    assert_eq!(resolution_cases.len(), 6, "3 themes × 2 densities = 6");
    let aaa_cases: Vec<_> = report
        .cases
        .iter()
        .filter(|c| c.name.contains("AAA high-contrast"))
        .collect();
    assert_eq!(
        aaa_cases.len(),
        2,
        "theme=high-contrast matches both desktop & hmi"
    );
    let compound_cases: Vec<_> = report
        .cases
        .iter()
        .filter(|c| c.name.contains("HMI high-contrast"))
        .collect();
    assert_eq!(
        compound_cases.len(),
        1,
        "compound filter theme=high-contrast,density=hmi matches exactly 1 combo"
    );

    // 6. Built-in CI drift gate (`check_outputs_on_disk` + `kento build --check` CLI):
    let missing_report = check_outputs_on_disk(&files);
    assert!(!missing_report.ok);
    assert_eq!(missing_report.missing, files.len());
    assert_eq!(missing_report.stale, 0);
    // Ensure check did NOT mutate disk!
    assert!(!dir.join("dist/css/tokens.css").exists());

    // Write files -> check passes!
    write_outputs(&files).expect("write outputs");
    let clean_report = check_outputs_on_disk(&files);
    assert!(clean_report.ok, "{clean_report:#?}");
    assert_eq!(clean_report.up_to_date, files.len());

    // Mutate one output file -> check reports stale without overwriting it!
    let css_path = dir.join("dist/css/tokens.css");
    std::fs::write(&css_path, "/* drifted */\n").unwrap();
    let stale_report = check_outputs_on_disk(&files);
    assert!(!stale_report.ok);
    assert_eq!(stale_report.stale, 1);
    assert_eq!(stale_report.missing, 0);
    assert!(
        stale_report
            .files
            .iter()
            .any(|f| f.status == DriftStatus::Stale && f.path.ends_with("tokens.css"))
    );
    assert_eq!(
        std::fs::read_to_string(&css_path).unwrap(),
        "/* drifted */\n",
        "build --check must never mutate disk"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[allow(clippy::too_many_lines)]
fn kento_audit_flags_literals_suggests_closest_tokens_handles_unused_and_baseline() {
    let dir = temp_dir("redwood-audit");
    write_redwood_multi_axis_project(&dir);

    // Generate Kento's own output files inside `src/generated` or `dist/` to ensure they are ignored.
    let (config, base_dir) = Config::load_or_discover(Some(&dir)).expect("load config");
    let check = check_project(&config, &base_dir, &BTreeMap::new()).expect("check");
    let generated = generate_targets(&config, &check, &base_dir).expect("gen");
    write_outputs(&generated).expect("write");

    // Application files with violations + edge cases that MUST be ignored.
    std::fs::write(
        dir.join("src/Button.tsx"),
        r##"import React from "react";
const primaryBg = "#2564ec"; // near #2563eb (palette.brand500 / color.brand.primary)
const okAllowed = "#000000"; // in allow_colors
const ignoredLine = "#dc2626"; // kento-audit-ignore
// kento-audit-ignore-next-line
const ignoredNext = "#dc2626";
const svgUri = "data:image/svg+xml;utf8,<svg xmlns='http://www.w3.org/2000/svg'><path fill='#ff00ff'/></svg>";
const docUrl = "https://example.com/docs#abcdef";
const goodVar = "var(--rw-color-surface-canvas)";
const brokenVar = "var(--rw-color-brand-primry)";
const deprecatedVar = "var(--rw-color-legacy-accent)";
export const styles = {
  fontSize: 15,
  zIndex: 500,
  safeZ: { zIndex: 1 },
};
"##,
    )
    .unwrap();

    std::fs::write(
        dir.join("src/panel.css"),
        r"#app {
  color: var(--rw-color-text-primary);
  background: oklch(0.55 0.22 260);
  font-size: 0.9375rem;
  z-index: 999;
}
",
    )
    .unwrap();

    // Test file MUST be automatically excluded!
    std::fs::write(
        dir.join("src/Button.test.tsx"),
        "export const mockColor = '#123456'; export const s = { zIndex: 9999 };\n",
    )
    .unwrap();

    let manifest = build_audit_manifest(&config, &check, &base_dir).expect("audit manifest");
    let sources = discover_audit_sources(&base_dir, &manifest, &[]);
    assert_eq!(
        sources.len(),
        2,
        "only Button.tsx and panel.css: {:?}",
        sources.keys().collect::<Vec<_>>()
    );

    let report = audit_sources(
        &manifest,
        &sources,
        &AuditOptions {
            report_unused: true,
            baseline: None,
        },
    );
    assert!(!report.ok);
    assert_eq!(report.scanned_files, 2);

    // 1. Raw color near `#2563eb` suggests `color.brand.primary` (semantic preferred over primitive!)
    let color_finding = report
        .findings
        .iter()
        .find(|f| f.rule == AuditRule::RawColor && f.raw_value == "#2564ec")
        .expect("raw hex finding");
    let color_sug = color_finding.suggestion.as_ref().expect("color suggestion");
    assert_eq!(color_sug.token_path, "color.brand.primary");
    assert_eq!(color_sug.css_var, "--rw-color-brand-primary");
    assert!(
        color_sug.distance < 0.02,
        "tiny OKLab ΔE: {}",
        color_sug.distance
    );

    // 2. Raw oklch() in CSS is caught too, while `#app` CSS ID selector is NOT flagged!
    assert!(
        report
            .findings
            .iter()
            .any(|f| f.rule == AuditRule::RawColor && f.raw_value.starts_with("oklch("))
    );
    assert!(
        !report.findings.iter().any(|f| f.raw_value == "#app"
            || f.raw_value == "#000000"
            || f.raw_value == "#dc2626"
            || f.raw_value == "#ff00ff"
            || f.raw_value == "#abcdef"),
        "allowlist, ignore comments, SVG data URI, URLs, and CSS ID selectors must not be flagged: {:#?}",
        report.findings
    );

    // 3. Off-scale fontSize (`15` in TSX, `0.9375rem` in CSS) suggests closest font.size token!
    let fs_findings: Vec<_> = report
        .findings
        .iter()
        .filter(|f| f.rule == AuditRule::RawFontSize)
        .collect();
    assert_eq!(fs_findings.len(), 2, "{fs_findings:#?}");
    assert!(fs_findings.iter().all(|f| {
        f.suggestion
            .as_ref()
            .is_some_and(|s| s.token_path.starts_with("font.size."))
    }));

    // 4. Raw zIndex (`500` exact match `zIndex.modal`, `999` closest `zIndex.toast`); `zIndex: 1` allowed!
    let z_findings: Vec<_> = report
        .findings
        .iter()
        .filter(|f| f.rule == AuditRule::RawZIndex)
        .collect();
    assert_eq!(z_findings.len(), 2, "{z_findings:#?}");
    let z500 = z_findings.iter().find(|f| f.raw_value == "500").unwrap();
    assert_eq!(z500.suggestion.as_ref().unwrap().token_path, "zIndex.modal");
    assert!(z500.suggestion.as_ref().unwrap().exact);
    let z999 = z_findings.iter().find(|f| f.raw_value == "999").unwrap();
    assert_eq!(z999.suggestion.as_ref().unwrap().token_path, "zIndex.toast");

    // 5. Broken CSS var `--rw-color-brand-primry` suggests `--rw-color-brand-primary`!
    let broken = report
        .findings
        .iter()
        .find(|f| f.rule == AuditRule::BrokenCssVar)
        .expect("broken css var");
    assert_eq!(
        broken.suggestion.as_ref().unwrap().css_var,
        "--rw-color-brand-primary"
    );

    // 6. Deprecated CSS var `--rw-color-legacy-accent` flagged with reason!
    let dep = report
        .findings
        .iter()
        .find(|f| f.rule == AuditRule::DeprecatedCssVar)
        .expect("deprecated css var");
    assert!(dep.message.contains("Use color.brand.primary instead"));

    // 7. Unused tokens: `palette.unusedMint` IS unused, while `palette.neutral0` (aliased by used
    // `color.surface.canvas`) is NOT falsely flagged as unused!
    assert!(
        report
            .unused_tokens
            .iter()
            .any(|t| t.path == "palette.unusedMint"),
        "expected palette.unusedMint in unused_tokens"
    );
    assert!(
        !report
            .unused_tokens
            .iter()
            .any(|t| t.path == "palette.neutral0"),
        "transitively aliased primitive palette.neutral0 must not be flagged unused"
    );

    // 8. Baseline / ratchet mode!
    let baseline = AuditBaseline::from_findings(&report.findings);
    let baselined_report = audit_sources(
        &manifest,
        &sources,
        &AuditOptions {
            report_unused: false,
            baseline: Some(baseline.clone()),
        },
    );
    assert!(baselined_report.ok, "all existing findings suppressed");
    assert_eq!(
        baselined_report.suppressed_by_baseline,
        report.findings.len()
    );
    assert_eq!(baselined_report.stale_baseline_entries, 0);

    // Add one NEW hardcoded color -> ratchet catches ONLY the new finding!
    let mut updated_sources = sources.clone();
    updated_sources.insert(
        "src/NewWidget.tsx".to_owned(),
        "export const badgeColor = '#ff5500';\n".to_owned(),
    );
    let ratchet_report = audit_sources(
        &manifest,
        &updated_sources,
        &AuditOptions {
            report_unused: false,
            baseline: Some(baseline),
        },
    );
    assert!(!ratchet_report.ok);
    assert_eq!(ratchet_report.findings.len(), 1);
    assert_eq!(ratchet_report.findings[0].file, "src/NewWidget.tsx");
    assert_eq!(ratchet_report.findings[0].raw_value, "#ff5500");

    // 9. Reporters: text, markdown, SARIF 2.1.0!
    let text = render_audit_text(&report);
    assert!(text.contains("Audit failed"), "{text}");
    assert!(text.contains("raw-color"), "{text}");

    let md = render_audit_markdown(&report);
    assert!(md.contains("### Kento Codebase Token Audit"), "{md}");
    assert!(md.contains("--rw-color-brand-primary"), "{md}");

    let sarif = render_audit_sarif(&report);
    assert_eq!(sarif["version"], "2.1.0");
    assert_eq!(
        sarif["runs"][0]["results"].as_array().unwrap().len(),
        report.findings.len()
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn native_cli_build_check_and_audit_commands_work_end_to_end() {
    let dir = temp_dir("cli-e2e");
    write_redwood_multi_axis_project(&dir);
    std::fs::write(dir.join("src/App.tsx"), "export const c = '#2563eb';\n").unwrap();

    // Build `kento` CLI binary path via `cargo build -p kento-cli` or CARGO_BIN_EXE fallback.
    let workspace_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    let status = Command::new("cargo")
        .args(["build", "-p", "kento-cli", "--quiet"])
        .current_dir(workspace_root)
        .status()
        .expect("build kento-cli");
    assert!(status.success());
    let bin = workspace_root.join("target/debug/kento");

    // 1. `kento build --check` fails before initial build (missing files).
    let check_missing = Command::new(&bin)
        .args(["build", "--check", "--format", "json"])
        .current_dir(&dir)
        .output()
        .expect("kento build --check");
    assert!(!check_missing.status.success());
    let missing_json: Value = serde_json::from_slice(&check_missing.stdout).unwrap();
    assert_eq!(missing_json["ok"], false);
    assert!(missing_json["missing"].as_u64().unwrap() >= 3);

    // 2. `kento build` writes files -> `kento build --check` exits 0.
    let build = Command::new(&bin)
        .args(["build"])
        .current_dir(&dir)
        .output()
        .expect("kento build");
    assert!(
        build.status.success(),
        "{}",
        String::from_utf8_lossy(&build.stderr)
    );

    let check_clean = Command::new(&bin)
        .args(["build", "--check"])
        .current_dir(&dir)
        .output()
        .expect("kento build --check clean");
    assert!(check_clean.status.success());

    // 3. `kento audit --format sarif` fails on raw color and emits SARIF 2.1.0.
    let audit_fail = Command::new(&bin)
        .args(["audit", "--format", "sarif"])
        .current_dir(&dir)
        .output()
        .expect("kento audit");
    assert!(!audit_fail.status.success());
    let sarif: Value = serde_json::from_slice(&audit_fail.stdout).unwrap();
    assert_eq!(sarif["version"], "2.1.0");

    // 4. `kento audit --write-baseline` then `kento audit --baseline` exits 0!
    let write_base = Command::new(&bin)
        .args(["audit", "--write-baseline", "kento-baseline.json"])
        .current_dir(&dir)
        .output()
        .expect("write baseline");
    assert!(write_base.status.success());

    let audit_pass = Command::new(&bin)
        .args(["audit", "--baseline", "kento-baseline.json"])
        .current_dir(&dir)
        .output()
        .expect("audit with baseline");
    assert!(audit_pass.status.success());

    let _ = std::fs::remove_dir_all(&dir);
}

#[tear_pbt::test(runs = 200)]
fn tear_css_color_parse_and_oklab_distance_properties() {
    let gen_rgb = r#gen::tuple((
        r#gen::u8_range(0..=255),
        r#gen::u8_range(0..=255),
        r#gen::u8_range(0..=255),
        r#gen::u8_range(0..=255),
        r#gen::u8_range(0..=255),
        r#gen::u8_range(0..=255),
    ));
    property(gen_rgb, |_cx, (r1, g1, b1, r2, g2, b2)| {
        let hex1 = format!("#{r1:02x}{g1:02x}{b1:02x}");
        let rgb1 = format!("rgb({r1}, {g1}, {b1})");
        let hex2 = format!("#{r2:02x}{g2:02x}{b2:02x}");

        let c1_hex = ColorValue::parse_css(&hex1).expect("parse hex1");
        let c1_rgb = ColorValue::parse_css(&rgb1).expect("parse rgb1");
        let c2 = ColorValue::parse_css(&hex2).expect("parse hex2");

        // Identity: hex and rgb for the same triple have ΔE_OK == 0.
        prop_assert!(c1_hex.delta_e_ok(&c1_rgb).unwrap() < 1e-9);
        // Symmetry: ΔE_OK(a, b) == ΔE_OK(b, a) and >= 0.
        let d12 = c1_hex.delta_e_ok(&c2).unwrap();
        let d21 = c2.delta_e_ok(&c1_hex).unwrap();
        prop_assert!(d12 >= 0.0);
        prop_assert!((d12 - d21).abs() < 1e-12);
    })
    .check();
}

#[test]
fn audit_flags_top_level_scss_variables_and_nested_media_compound_selectors() {
    let dir = temp_dir("scss-media");
    write_redwood_multi_axis_project(&dir);

    let (mut config, base_dir) = Config::load_or_discover(Some(&dir)).expect("load");
    let css_target = config.targets.get_mut("css").unwrap();
    css_target.preserve_references = false;
    css_target.mode_selectors.insert(
        "theme=dark".to_owned(),
        "@media (prefers-color-scheme: dark)".to_owned(),
    );
    css_target.mode_selectors.insert(
        "density=hmi".to_owned(),
        "[data-density=\"hmi\"]".to_owned(),
    );

    let check = check_project(&config, &base_dir, &BTreeMap::new()).expect("check");
    let files = generate_targets(&config, &check, &base_dir).expect("gen");
    let css = files
        .iter()
        .find(|f| f.path.ends_with("tokens.css"))
        .unwrap()
        .contents
        .clone();
    // Compound override nests `[data-density="hmi"]` cleanly inside `@media (prefers-color-scheme: dark)`.
    assert!(
        css.contains("@media (prefers-color-scheme: dark) {\n  [data-density=\"hmi\"] {\n    --rw-color-focus-ring: #ffffff;\n  }\n}"),
        "expected nested @media compound block:\n{css}"
    );

    // Top-level SCSS variables with hardcoded hex colors are flagged.
    let manifest = build_audit_manifest(&config, &check, &base_dir).expect("audit manifest");
    let mut sources = BTreeMap::new();
    sources.insert(
        "src/theme.scss".to_owned(),
        "$accent: #2564ec;\n.card { background: $accent; }\n".to_owned(),
    );
    let report = audit_sources(&manifest, &sources, &AuditOptions::default());
    assert!(!report.ok);
    assert!(
        report
            .findings
            .iter()
            .any(|f| f.rule == AuditRule::RawColor && f.raw_value == "#2564ec"),
        "expected top-level SCSS variable color finding: {report:#?}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[tear_pbt::test(runs = 200)]
fn tear_audit_sources_never_panics_on_arbitrary_utf8_css_and_tsx() {
    let dir = temp_dir("pbt-audit");
    write_redwood_multi_axis_project(&dir);
    let (config, base_dir) = Config::load_or_discover(Some(&dir)).expect("load");
    let check = check_project(&config, &base_dir, &BTreeMap::new()).expect("check");
    let manifest = build_audit_manifest(&config, &check, &base_dir).expect("audit manifest");
    let _ = std::fs::remove_dir_all(&dir);

    property((r#gen::string(), r#gen::string()), |_cx, (tsx, css)| {
        let mut sources = BTreeMap::new();
        sources.insert("src/fuzz.tsx".to_owned(), tsx);
        sources.insert("src/fuzz.css".to_owned(), css);
        let report = audit_sources(&manifest, &sources, &AuditOptions::default());
        prop_assert_eq!(report.findings_count, report.findings.len());
        prop_assert_eq!(report.ok, report.findings.is_empty());
    })
    .check();
}

#[tear_pbt::test(runs = 200)]
fn tear_check_outputs_in_memory_detects_exact_stale_and_missing() {
    let input = r#gen::tuple((r#gen::string(), r#gen::string(), r#gen::bool()));
    property(input, |_cx, (a, b, drop_second)| {
        let generated = vec![
            kento_plugin::GeneratedFile {
                path: PathBuf::from("dist/a.css"),
                contents: a.clone(),
            },
            kento_plugin::GeneratedFile {
                path: PathBuf::from("dist/b.ts"),
                contents: b.clone(),
            },
        ];

        // Exact match always passes.
        let mut exact = BTreeMap::new();
        exact.insert("dist/a.css".to_owned(), a.clone());
        exact.insert("dist/b.ts".to_owned(), b.clone());
        let clean = check_outputs_in_memory(&generated, &exact);
        prop_assert!(clean.ok);
        prop_assert_eq!(clean.up_to_date, 2);

        // Mutating file `a` or dropping file `b` is always caught.
        let mut mutated = exact;
        mutated.insert("dist/a.css".to_owned(), format!("{a}!"));
        if drop_second {
            mutated.remove("dist/b.ts");
        }
        let drifted = check_outputs_in_memory(&generated, &mutated);
        prop_assert!(!drifted.ok);
        prop_assert_eq!(drifted.stale, 1);
        prop_assert_eq!(drifted.missing, usize::from(drop_second));
    })
    .check();
}
