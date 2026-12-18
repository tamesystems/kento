//! Integration tests verifying Kento against all 26 real-world open-source design systems
//! under `examples/real-world/`:
//! - 19 strict DTCG 2025.10 ports (Vercel Geist, Porsche v4, Red Hat RHDS, Visa Nova,
//!   Palantir Blueprint, Cisco Momentum, eBay Evo, Clarity Design System, `HashiCorp` Helios,
//!   Workday Canvas, Adobe Spectrum 2, Dell Design System, JSTOR Pharos, Instructure UI,
//!   USWDS, Salesforce Lightning, GOV.UK, Oracle JET Redwood, SAP Horizon)
//! - 7 verbatim `terrazzoapp/dtcg-examples` corpora (Adobe Spectrum, Apple HIG, Figma SDS,
//!   GitHub Primer, IBM Carbon, Microsoft Fluent 2, Shopify Polaris).

use kento_compiler::{check_project, discover_project_json_files, fix_dtcg_str, generate_targets};
use kento_core::{Config, DiagnosticCode, Severity};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use tear_pbt::prelude::*;

fn real_world_dir(brand: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/real-world")
        .join(brand)
}

fn ctx_map(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

#[test]
fn shopify_polaris_passes_strict_dtcg_and_builds_cleanly() {
    let dir = real_world_dir("shopify-polaris");
    let (config, base_dir) = Config::load_or_discover(Some(&dir)).expect("discover polaris");
    let check = check_project(&config, &base_dir, &BTreeMap::new()).expect("check polaris");

    assert_eq!(check.error_count(), 0, "{:?}", check.diagnostics);
    assert_eq!(check.warning_count(), 0, "{:?}", check.diagnostics);
    assert_eq!(check.graph.len(), 67);
    assert_eq!(check.resolved.len(), 67);

    let outputs = generate_targets(&config, &check, &base_dir).expect("generate polaris");
    let css = outputs
        .iter()
        .find(|f| f.path.extension().and_then(|e| e.to_str()) == Some("css"))
        .expect("css output");
    assert!(css.contents.contains(":root {"));
    assert!(!css.contents.contains(": {"));
}

#[test]
fn github_primer_resolves_52_files_and_builds_multi_context_css_lenient() {
    let dir = real_world_dir("github-primer");
    let (mut config, base_dir) = Config::load_or_discover(Some(&dir)).expect("discover primer");

    // Strict mode: optional `delay` and `letterSpacing` pass; only 5 genuine upstream quirks remain.
    let strict = check_project(&config, &base_dir, &BTreeMap::new()).expect("strict primer");
    assert_eq!(strict.loaded_files, 52);
    assert_eq!(strict.graph.len(), 1473);
    assert_eq!(strict.error_count(), 5, "{:?}", strict.diagnostics);
    assert!(
        !strict
            .diagnostics
            .iter()
            .any(|d| d.code == DiagnosticCode::MissingType),
        "UnknownType tokens should not emit duplicate MissingType"
    );

    // Lenient mode: 0 errors, 5 warnings, full multi-context CSS with zero JSON leaks.
    config.validation.strict = false;
    let lenient = check_project(&config, &base_dir, &BTreeMap::new()).expect("lenient primer");
    assert_eq!(lenient.error_count(), 0, "{:?}", lenient.diagnostics);
    assert_eq!(lenient.warning_count(), 5);

    let outputs = generate_targets(&config, &lenient, &base_dir).expect("generate primer");
    let css = outputs
        .iter()
        .find(|f| f.path.extension().and_then(|e| e.to_str()) == Some("css"))
        .expect("css output");
    assert!(css.contents.contains("[data-theme=\"dark\"]"));
    assert!(
        css.contents
            .contains("--text-codeInline-shorthand: 400 0.9285em ")
    );
    assert!(
        !css.contents
            .lines()
            .any(|line| line.contains(": {") || line.contains(": [")),
        "generated Primer CSS must not leak raw JSON"
    );
}

#[test]
fn real_world_brands_compile_clean_css_in_lenient_mode() {
    struct BrandCase {
        brand: &'static str,
        contexts: &'static [(&'static str, &'static str)],
        expected_tokens: usize,
    }

    let brands = [
        BrandCase {
            brand: "adobe-spectrum",
            contexts: &[("theme", "light"), ("size", "desktop")],
            expected_tokens: 1579,
        },
        BrandCase {
            brand: "figma-sds",
            contexts: &[],
            expected_tokens: 298,
        },
        BrandCase {
            brand: "ibm-carbon",
            contexts: &[("breakpoint", "md")],
            expected_tokens: 356,
        },
        BrandCase {
            brand: "microsoft-fluent",
            contexts: &[("theme", "default")],
            expected_tokens: 179,
        },
    ];

    for case in brands {
        let brand = case.brand;
        let dir = real_world_dir(brand);
        let (mut config, base_dir) = Config::load_or_discover(Some(&dir)).expect(brand);
        let contexts = ctx_map(case.contexts);

        // Strict mode accurately flags upstream spec violations.
        let strict = check_project(&config, &base_dir, &contexts).expect(brand);
        assert_eq!(strict.graph.len(), case.expected_tokens, "{brand}");
        assert!(
            strict.error_count() > 0,
            "{brand} should report strict errors"
        );
        assert!(
            !strict
                .diagnostics
                .iter()
                .any(|d| d.code == DiagnosticCode::MissingType),
            "{brand} should not emit duplicate MissingType for custom $type"
        );

        // Lenient mode downgrades non-structural spec quirks to warnings and produces valid CSS.
        config.validation.strict = false;
        let lenient = check_project(&config, &base_dir, &contexts).expect(brand);
        assert_eq!(
            lenient.error_count(),
            0,
            "{brand} lenient errors: {:?}",
            lenient.diagnostics
        );
        assert!(
            lenient.warning_count() > 0,
            "{brand} should retain warnings"
        );

        let outputs = generate_targets(&config, &lenient, &base_dir).expect(brand);
        let css = outputs
            .iter()
            .find(|f| f.path.extension().and_then(|e| e.to_str()) == Some("css"))
            .expect("css output");
        assert!(css.contents.contains(":root {"), "{brand}");
        assert!(
            !css.contents
                .lines()
                .any(|line| line.contains(": {") || line.contains(": [")),
            "{brand} CSS leaked raw JSON"
        );
    }
}

#[test]
fn apple_hig_catches_upstream_broken_aliases_even_in_lenient_mode() {
    let dir = real_world_dir("apple-hig");
    let (mut config, base_dir) = Config::load_or_discover(Some(&dir)).expect("discover apple-hig");

    let strict = check_project(&config, &base_dir, &BTreeMap::new()).expect("strict apple-hig");
    assert_eq!(strict.graph.len(), 29);
    assert!(
        strict
            .diagnostics
            .iter()
            .any(|d| d.code == DiagnosticCode::MissingType)
    );
    assert!(
        strict
            .diagnostics
            .iter()
            .any(|d| d.code == DiagnosticCode::UnresolvedAlias)
    );

    // Lenient mode suppresses MissingType, but broken alias graphs remain hard errors.
    config.validation.strict = false;
    let lenient = check_project(&config, &base_dir, &BTreeMap::new()).expect("lenient apple-hig");
    let unresolved = lenient
        .diagnostics
        .iter()
        .filter(|d| d.code == DiagnosticCode::UnresolvedAlias && d.severity == Severity::Error)
        .count();
    assert_eq!(unresolved, 11);
    assert_eq!(lenient.error_count(), 11);
}

#[test]
fn kento_fix_upgrades_figma_sds_and_microsoft_fluent_to_zero_strict_errors() {
    struct FixCase {
        brand: &'static str,
        contexts: &'static [(&'static str, &'static str)],
        expected_errors_after_fix: usize,
    }

    let cases = [
        FixCase {
            brand: "figma-sds",
            contexts: &[],
            expected_errors_after_fix: 0,
        },
        FixCase {
            brand: "microsoft-fluent",
            contexts: &[("theme", "default")],
            expected_errors_after_fix: 0,
        },
        FixCase {
            brand: "ibm-carbon",
            contexts: &[("breakpoint", "md")],
            expected_errors_after_fix: 3, // only 3 fluidSpacing `vw` tokens remain non-spec
        },
    ];

    let tmp_root = std::env::temp_dir().join(format!("kento-fix-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_root);

    for case in cases {
        let brand = case.brand;
        let src_dir = real_world_dir(brand);
        let dst_dir = tmp_root.join(brand);
        std::fs::create_dir_all(&dst_dir).expect("mkdir");
        for entry in std::fs::read_dir(&src_dir).expect("readdir") {
            let entry = entry.expect("entry");
            if entry.file_type().expect("ft").is_file() {
                std::fs::copy(entry.path(), dst_dir.join(entry.file_name())).expect("copy");
            }
        }

        let (config, base_dir) = Config::load_or_discover(Some(&dst_dir)).expect(brand);
        let files = discover_project_json_files(&config, &base_dir);
        let mut total_fixes = 0usize;
        for file in &files {
            let raw = std::fs::read_to_string(file).expect("read");
            let res = fix_dtcg_str(&raw).expect("fix");
            if res.changed {
                total_fixes += res.changes.len();
                // Idempotency check on every real-world fixed file.
                let second = fix_dtcg_str(&res.formatted).expect("re-fix");
                assert!(
                    !second.changed,
                    "{brand} {} was not idempotent",
                    file.display()
                );
                std::fs::write(file, &res.formatted).expect("write");
            }
        }
        assert!(total_fixes > 0, "{brand} should apply fixes");

        // Re-check in STRICT DTCG 2025.10 mode!
        let strict_after = check_project(&config, &base_dir, &ctx_map(case.contexts)).expect(brand);
        assert_eq!(
            strict_after.error_count(),
            case.expected_errors_after_fix,
            "{brand} strict errors after fix: {:?}",
            strict_after.diagnostics
        );
    }

    let _ = std::fs::remove_dir_all(&tmp_root);
}

struct PortedBrand {
    brand: &'static str,
    contexts: &'static [(&'static str, usize)],
    has_dark_theme: bool,
}

const PORTED_BRANDS: &[PortedBrand] = &[
    PortedBrand {
        brand: "vercel-geist",
        contexts: &[("light", 114), ("dark", 114)],
        has_dark_theme: true,
    },
    PortedBrand {
        brand: "porsche-v4",
        contexts: &[("light", 72), ("dark", 72)],
        has_dark_theme: true,
    },
    PortedBrand {
        brand: "redhat-ux",
        contexts: &[("light", 266), ("dark", 266)],
        has_dark_theme: true,
    },
    PortedBrand {
        brand: "visa-nova",
        contexts: &[("light", 120), ("dark", 128), ("hybrid", 128)],
        has_dark_theme: true,
    },
    PortedBrand {
        brand: "palantir-blueprint",
        contexts: &[("light", 145), ("dark", 145)],
        has_dark_theme: true,
    },
    PortedBrand {
        brand: "cisco-momentum",
        contexts: &[
            ("light", 694),
            ("dark", 694),
            ("hc-light", 721),
            ("hc-dark", 721),
        ],
        has_dark_theme: true,
    },
    PortedBrand {
        brand: "ebay-evo",
        contexts: &[("light", 337), ("dark", 337)],
        has_dark_theme: true,
    },
    PortedBrand {
        brand: "clarity-design",
        contexts: &[("light", 553), ("dark", 553)],
        has_dark_theme: true,
    },
    PortedBrand {
        brand: "hashicorp-helios",
        contexts: &[("light", 216), ("dark", 216), ("darkest", 216)],
        has_dark_theme: true,
    },
    PortedBrand {
        brand: "workday-canvas",
        contexts: &[("light", 686), ("dark", 686)],
        has_dark_theme: true,
    },
    PortedBrand {
        brand: "adobe-spectrum-2",
        contexts: &[("light", 881), ("dark", 881), ("wireframe", 881)],
        has_dark_theme: true,
    },
    PortedBrand {
        brand: "dell-dds",
        contexts: &[("light", 305), ("dark", 305)],
        has_dark_theme: true,
    },
    PortedBrand {
        brand: "jstor-pharos",
        contexts: &[("", 100)],
        has_dark_theme: false,
    },
    PortedBrand {
        brand: "instructure-ui",
        contexts: &[
            ("light", 103),
            ("dark", 103),
            ("canvas", 103),
            ("high-contrast", 103),
        ],
        has_dark_theme: true,
    },
    PortedBrand {
        brand: "uswds",
        contexts: &[("", 596)],
        has_dark_theme: false,
    },
    PortedBrand {
        brand: "salesforce-lightning",
        contexts: &[("", 370)],
        has_dark_theme: false,
    },
    PortedBrand {
        brand: "govuk",
        contexts: &[("", 120)],
        has_dark_theme: false,
    },
    PortedBrand {
        brand: "oracle-redwood",
        contexts: &[("light", 307), ("dark", 307)],
        has_dark_theme: true,
    },
    PortedBrand {
        brand: "sap-horizon",
        contexts: &[("light", 329), ("dark", 329), ("hcb", 329), ("hcw", 329)],
        has_dark_theme: true,
    },
];

#[test]
fn ported_real_world_design_systems_pass_strict_dtcg_and_compile_all_contexts() {
    for case in PORTED_BRANDS {
        let brand = case.brand;
        let dir = real_world_dir(brand);
        let (config, base_dir) = Config::load_or_discover(Some(&dir)).expect(brand);

        // Every declared theme context passes strict DTCG 2025.10 with 0 errors and 0 warnings.
        for &(theme, expected_tokens) in case.contexts {
            let ctx = if theme.is_empty() {
                BTreeMap::new()
            } else {
                ctx_map(&[("theme", theme)])
            };
            let check = check_project(&config, &base_dir, &ctx).expect(brand);
            assert_eq!(
                check.error_count(),
                0,
                "{brand} ({theme}) strict errors: {:?}",
                check.diagnostics
            );
            assert_eq!(
                check.warning_count(),
                0,
                "{brand} ({theme}) strict warnings: {:?}",
                check.diagnostics
            );
            assert_eq!(check.graph.len(), expected_tokens, "{brand} ({theme})");
            assert_eq!(check.resolved.len(), expected_tokens, "{brand} ({theme})");
        }

        // Default multi-context build compiles clean CSS with zero JSON leaks.
        let default_check = check_project(&config, &base_dir, &BTreeMap::new()).expect(brand);
        let outputs = generate_targets(&config, &default_check, &base_dir).expect(brand);
        let css = outputs
            .iter()
            .find(|f| f.path.extension().and_then(|e| e.to_str()) == Some("css"))
            .expect("css output");
        assert!(css.contents.contains(":root {"), "{brand}");
        if case.has_dark_theme {
            assert!(
                css.contents.contains("[data-theme=\"dark\"]"),
                "{brand} missing dark mode selector"
            );
        }
        assert!(
            !css.contents
                .lines()
                .any(|line| line.contains(": {") || line.contains(": [")),
            "{brand} CSS leaked raw JSON"
        );

        // Every token document is already canonically compliant (kento fix needs 0 changes).
        for file in discover_project_json_files(&config, &base_dir) {
            if file
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.ends_with(".resolver.json"))
            {
                continue;
            }
            let raw = std::fs::read_to_string(&file).expect("read token file");
            let fixed = fix_dtcg_str(&raw).expect("fix check");
            assert!(
                !fixed.changed,
                "{brand} {} should require 0 fixes, got: {:?}",
                file.display(),
                fixed.changes
            );
        }
    }
}

#[tear_pbt::test(runs = 150)]
fn tear_fix_dtcg_str_is_idempotent_on_messy_tokens() {
    property(
        (
            r#gen::u8_range(0..=15),
            r#gen::u8_range(0..=15),
            r#gen::u8_range(0..=15),
            r#gen::i32_range(-10..=100),
            r#gen::bool(),
        ),
        |_cx, (r, g, b, spacing, use_legacy_hex)| {
            let short_hex = format!("#{r:x}{g:x}{b:x}");
            let color_val = if use_legacy_hex {
                serde_json::json!(short_hex)
            } else {
                serde_json::json!({
                    "colorSpace": "srgb",
                    "components": [f64::from(r) / 15.0, f64::from(g) / 15.0, f64::from(b) / 15.0],
                    "alpha": 1.0,
                    "hex": short_hex,
                })
            };
            let doc = serde_json::json!({
                "brand": {
                    "primary": {
                        "$type": "color",
                        "$value": color_val,
                    },
                    "zero": {
                        "$type": "dimension",
                        "$value": { "value": 0, "unit": "" },
                    },
                    "body": {
                        "$type": "typography",
                        "$value": {
                            "fontFamily": "Inter",
                            "fontSize": { "value": 16, "unit": "px" },
                            "fontWeight": 400,
                            "letterSpacing": spacing,
                            "lineHeight": { "value": 24, "unit": "px" },
                            "WebkitFontSmoothing": "antialiased",
                        },
                    },
                }
            });
            let first = fix_dtcg_str(&doc.to_string()).expect("first fix");
            prop_assert!(first.changed);
            let second = fix_dtcg_str(&first.formatted).expect("second fix");
            prop_assert!(!second.changed);
            prop_assert_eq!(first.formatted, second.formatted);
        },
    )
    .check();
}

#[test]
fn primer_css_only_needs_five_non_default_slices() {
    use kento_parser::extends::expansion_count;
    let (mut config, dir) =
        Config::load_or_discover(Some(&real_world_dir("github-primer"))).unwrap();
    config.validation.strict = false;
    config.targets.retain(|_, target| target.plugin == "css");
    let check = check_project(&config, &dir, &BTreeMap::new()).unwrap();
    let start = expansion_count();
    let outputs = generate_targets(&config, &check, &dir).unwrap();
    assert_eq!(outputs.len(), 1);
    assert_eq!(expansion_count() - start, 5, "three themes and two sizes");
}
