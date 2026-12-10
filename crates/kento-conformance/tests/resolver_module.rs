//! DTCG 2025.10 Resolver Module conformance tests.

use kento_core::{DiagnosticCode, TokenPath};
use kento_resolver::{resolve_document_file, resolve_document_str};
use std::collections::BTreeMap;
use std::path::Path;

#[test]
fn resolves_inline_sets_and_modifiers_with_default_and_override() {
    let resolver = r##"{
        "version": "2025.10",
        "sets": {
            "base": {
                "sources": [
                    {
                        "color": {
                            "$type": "color",
                            "white": {
                                "$value": { "colorSpace": "srgb", "components": [1, 1, 1], "hex": "#ffffff" }
                            },
                            "black": {
                                "$value": { "colorSpace": "srgb", "components": [0, 0, 0], "hex": "#000000" }
                            }
                        }
                    }
                ]
            }
        },
        "modifiers": {
            "theme": {
                "contexts": {
                    "light": [
                        { "color": { "$type": "color", "bg": { "$value": "{color.white}" } } }
                    ],
                    "dark": [
                        { "color": { "$type": "color", "bg": { "$value": "{color.black}" } } }
                    ]
                },
                "default": "light"
            }
        },
        "resolutionOrder": [
            { "$ref": "#/sets/base" },
            { "$ref": "#/modifiers/theme" }
        ]
    }"##;

    let bg_path = TokenPath::parse("color.bg").unwrap();

    // Default context (`light`).
    let light_run = resolve_document_str(resolver, Path::new("."), &BTreeMap::new(), true);
    assert!(
        light_run.diagnostics.is_empty(),
        "{:?}",
        light_run.diagnostics
    );
    assert_eq!(light_run.active_contexts["theme"], "light");
    assert_eq!(
        light_run.resolution.tokens[&bg_path].value["hex"],
        "#ffffff"
    );

    // Explicit override (`dark`).
    let dark_inputs = BTreeMap::from([("theme".to_owned(), "dark".to_owned())]);
    let dark_run = resolve_document_str(resolver, Path::new("."), &dark_inputs, true);
    assert!(
        dark_run.diagnostics.is_empty(),
        "{:?}",
        dark_run.diagnostics
    );
    assert_eq!(dark_run.active_contexts["theme"], "dark");
    assert_eq!(dark_run.resolution.tokens[&bg_path].value["hex"], "#000000");
}

#[test]
fn rejects_unsupported_resolver_version() {
    let resolver = r#"{
        "version": "2024.01",
        "resolutionOrder": []
    }"#;

    let run = resolve_document_str(resolver, Path::new("."), &BTreeMap::new(), true);
    assert!(
        run.diagnostics
            .iter()
            .any(|d| d.code == DiagnosticCode::UnsupportedResolverVersion),
        "{:?}",
        run.diagnostics
    );
}

#[test]
fn reports_missing_and_unknown_modifier_contexts() {
    let resolver = r##"{
        "version": "2025.10",
        "modifiers": {
            "brand": {
                "contexts": {
                    "acme": [],
                    "beta": []
                }
            }
        },
        "resolutionOrder": [
            { "$ref": "#/modifiers/brand" }
        ]
    }"##;

    let missing = resolve_document_str(resolver, Path::new("."), &BTreeMap::new(), true);
    assert!(
        missing
            .diagnostics
            .iter()
            .any(|d| d.code == DiagnosticCode::MissingModifierContext),
        "{:?}",
        missing.diagnostics
    );

    let unknown_inputs = BTreeMap::from([("brand".to_owned(), "gamma".to_owned())]);
    let unknown = resolve_document_str(resolver, Path::new("."), &unknown_inputs, true);
    assert!(
        unknown
            .diagnostics
            .iter()
            .any(|d| d.code == DiagnosticCode::UnknownModifierContext),
        "{:?}",
        unknown.diagnostics
    );
}

#[test]
fn resolves_example_system_resolver_file_for_light_and_dark_themes() {
    let workspace_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    let resolver_path = workspace_root.join("examples/basic/system.resolver.json");

    let canvas_path = TokenPath::parse("color.surface.canvas").unwrap();
    let btn_path = TokenPath::parse("color.button.primary.background").unwrap();

    // Default (`light`).
    let light = resolve_document_file(&resolver_path, &BTreeMap::new(), true);
    assert!(light.diagnostics.is_empty(), "{:?}", light.diagnostics);
    assert_eq!(light.loaded_files, 3);
    assert_eq!(
        light.resolution.tokens[&canvas_path].value["hex"],
        "#FFFFFF"
    );
    assert_eq!(light.resolution.tokens[&btn_path].value["hex"], "#2563EB");

    // Dark theme override.
    let dark_inputs = BTreeMap::from([("theme".to_owned(), "dark".to_owned())]);
    let dark = resolve_document_file(&resolver_path, &dark_inputs, true);
    assert!(dark.diagnostics.is_empty(), "{:?}", dark.diagnostics);
    assert_eq!(dark.resolution.tokens[&canvas_path].value["hex"], "#111827");
    assert_eq!(
        dark.resolution.tokens[&btn_path].value["colorSpace"],
        "oklch"
    );
}
