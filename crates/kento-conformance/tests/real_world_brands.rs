//! Integration tests verifying Kento against all 7 real-world open-source design systems
//! vendored under `examples/real-world/` (Adobe Spectrum, Apple HIG, Figma SDS, GitHub Primer,
//! IBM Carbon, Microsoft Fluent 2, and Shopify Polaris).

use kento_compiler::{check_project, generate_targets};
use kento_core::{Config, DiagnosticCode, Severity};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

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
