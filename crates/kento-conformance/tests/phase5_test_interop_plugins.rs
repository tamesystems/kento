use kento_color::ColorValue;
use kento_compiler::{
    check_project, diff_snapshots, export_figma_variables, generate_targets,
    import_figma_variables, import_tokens_studio, parse_legacy_hex_to_dtcg, render_diff_markdown,
    render_lint_markdown, render_multi_context_html_catalog, render_test_markdown,
    run_project_lints, run_project_tests,
};
use kento_core::{
    Config, ContrastAssertion, ProjectConfig, TargetConfig, TestsConfig, TokenAssertion, TokenPath,
    TypedValue, ValidationConfig,
};
use kento_plugin::PluginError;
use kento_plugin_wasm::{WasmPlugin, sha256_hex, split_plugin_checksum};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use tear_pbt::prelude::*;

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn temp_test_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kento_phase5_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn kento_test_passes_on_example_project_across_all_contexts() {
    let example_dir = workspace_root().join("examples/basic");
    let config = Config::load(&example_dir.join("kento.toml")).unwrap();

    let report = run_project_tests(&config, &example_dir, &BTreeMap::new()).unwrap();
    assert!(
        report.all_passed(),
        "expected all example tests to pass, got: {report:#?}"
    );
    // Resolution for light & dark + parity + 2 contrast + 4 require + 2 no_deprecated_refs
    assert!(
        report
            .cases
            .iter()
            .any(|c| c.kind == "context_parity" && c.passed),
        "expected context_parity case"
    );
    assert!(
        report
            .cases
            .iter()
            .any(|c| c.kind == "contrast" && c.context == "theme=dark" && c.passed),
        "expected contrast check in theme=dark"
    );
}

#[test]
fn kento_test_detects_contrast_failure_and_missing_required_token() {
    let example_dir = workspace_root().join("examples/basic");
    let mut config = Config::load(&example_dir.join("kento.toml")).unwrap();
    config.tests = TestsConfig {
        all_contexts: false,
        no_deprecated_refs: false,
        contrast: vec![ContrastAssertion {
            name: Some("Impossible contrast".to_owned()),
            foreground: "color.button.primary.foreground".to_owned(),
            background: "color.button.primary.background".to_owned(),
            over: None,
            min_ratio: 20.5,
            contexts: Vec::new(),
        }],
        require: vec![
            TokenAssertion {
                name: None,
                path: "color.does.not.exist".to_owned(),
                token_type: Some("color".to_owned()),
                not_deprecated: false,
                contexts: Vec::new(),
            },
            TokenAssertion {
                name: None,
                path: "spacing.button.paddingX".to_owned(),
                token_type: Some("color".to_owned()),
                not_deprecated: false,
                contexts: Vec::new(),
            },
        ],
    };

    let report = run_project_tests(&config, &example_dir, &BTreeMap::new()).unwrap();
    assert!(!report.all_passed());
    assert_eq!(report.failed, 3, "expected 3 failures: {report:#?}");
    assert!(
        report
            .cases
            .iter()
            .any(|c| c.kind == "contrast" && !c.passed && c.message.contains("< required 20.50:1"))
    );
}

#[test]
fn figma_variables_multi_context_round_trip_preserves_tokens_and_modes() {
    let example_dir = workspace_root().join("examples/basic");
    let config = Config::load(&example_dir.join("kento.toml")).unwrap();

    let light = check_project(
        &config,
        &example_dir,
        &BTreeMap::from([("theme".to_owned(), "light".to_owned())]),
    )
    .unwrap();
    let dark = check_project(
        &config,
        &example_dir,
        &BTreeMap::from([("theme".to_owned(), "dark".to_owned())]),
    )
    .unwrap();

    let mut modes = BTreeMap::new();
    modes.insert("light".to_owned(), light.resolved.clone());
    modes.insert("dark".to_owned(), dark.resolved.clone());

    let figma_json = export_figma_variables(&light.graph, "light", &modes, true);
    let figma_str = serde_json::to_string_pretty(&figma_json).unwrap();
    assert!(figma_str.contains("VARIABLE_ALIAS"));
    assert!(figma_str.contains("color/button/primary/background"));

    // Import Figma JSON back into canonical DTCG 2025.10 + resolver project.
    let imported = import_figma_variables(&figma_str).unwrap();
    assert!(imported.token_count > 0);
    assert_eq!(imported.modes_imported, 2);

    let out_dir = temp_test_dir("figma_roundtrip");
    for (rel, contents) in &imported.files {
        let dest = out_dir.join(rel);
        std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
        std::fs::write(&dest, contents).unwrap();
    }

    let imported_cfg = Config::load(&out_dir.join("kento.toml")).unwrap();
    let check_light = check_project(
        &imported_cfg,
        &out_dir,
        &BTreeMap::from([("design-tokens".to_owned(), "light".to_owned())]),
    )
    .unwrap();
    assert_eq!(
        check_light.error_count(),
        0,
        "imported light errors: {:?}",
        check_light.diagnostics
    );

    let check_dark = check_project(
        &imported_cfg,
        &out_dir,
        &BTreeMap::from([("design-tokens".to_owned(), "dark".to_owned())]),
    )
    .unwrap();
    assert_eq!(
        check_dark.error_count(),
        0,
        "imported dark errors: {:?}",
        check_dark.diagnostics
    );

    let btn_path = TokenPath::parse("color.button.primary.background").unwrap();
    let orig_hex = match &light.resolved[&btn_path].typed {
        Some(TypedValue::Color(c)) => c.to_hex().unwrap(),
        other => panic!("expected color, got {other:?}"),
    };
    let roundtrip_hex = match &check_light.resolved[&btn_path].typed {
        Some(TypedValue::Color(c)) => c.to_hex().unwrap(),
        other => panic!("expected color, got {other:?}"),
    };
    assert_eq!(
        orig_hex.to_ascii_lowercase(),
        roundtrip_hex.to_ascii_lowercase()
    );

    let _ = std::fs::remove_dir_all(&out_dir);
}

#[test]
fn tokens_studio_import_upgrades_legacy_hex_dimensions_and_themes_to_dtcg_2025_10() {
    let raw = r##"{
      "global": {
        "color": {
          "blue": { "value": "#2563eb", "type": "color" },
          "white": { "value": "#ffffff", "type": "color" },
          "slate": { "value": "#0f172a", "type": "color" }
        },
        "spacing": {
          "md": { "value": "16px", "type": "spacing" }
        }
      },
      "light": {
        "surface": {
          "bg": { "value": "{color.white}", "type": "color" }
        }
      },
      "dark": {
        "surface": {
          "bg": { "value": "{color.slate}", "type": "color" }
        }
      },
      "$themes": [
        {
          "name": "Light",
          "selectedTokenSets": { "global": "enabled", "light": "enabled", "dark": "disabled" }
        },
        {
          "name": "Dark",
          "selectedTokenSets": { "global": "enabled", "light": "disabled", "dark": "enabled" }
        }
      ],
      "$metadata": {
        "tokenSetOrder": ["global", "light", "dark"]
      }
    }"##;

    let imported = import_tokens_studio(raw).unwrap();
    assert_eq!(imported.sets_imported, 3);
    assert_eq!(imported.modes_imported, 2);

    let out_dir = temp_test_dir("tokens_studio");
    for (rel, contents) in &imported.files {
        let dest = out_dir.join(rel);
        std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
        std::fs::write(&dest, contents).unwrap();
    }

    let cfg = Config::load(&out_dir.join("kento.toml")).unwrap();
    let dark_check = check_project(
        &cfg,
        &out_dir,
        &BTreeMap::from([("theme".to_owned(), "dark".to_owned())]),
    )
    .unwrap();
    assert_eq!(
        dark_check.error_count(),
        0,
        "tokens studio dark errors: {:?}",
        dark_check.diagnostics
    );

    let bg = TokenPath::parse("surface.bg").unwrap();
    match &dark_check.resolved[&bg].typed {
        Some(TypedValue::Color(c)) => assert_eq!(c.to_hex().unwrap(), "#0f172a"),
        other => panic!("expected color, got {other:?}"),
    }

    let _ = std::fs::remove_dir_all(&out_dir);
}

#[test]
fn sha256_matches_nist_fips_180_4_vectors() {
    assert_eq!(
        sha256_hex(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(
        sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
        "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
    );
}

#[test]
fn wasm_plugin_checksum_pinning_verifies_and_rejects_tampering() {
    let wat = r#"(module
        (memory (export "memory") 1)
        (func (export "kento_abi_version") (result i32) i32.const 1)
        (func (export "kento_alloc") (param i32) (result i32) i32.const 0)
        (func (export "kento_generate") (param i32 i32) (result i64) i64.const 0)
    )"#;

    let actual_digest = sha256_hex(wat.as_bytes());
    let plugin =
        WasmPlugin::from_bytes_verified("pinned-ok", wat.as_bytes(), Some(&actual_digest)).unwrap();
    let info = plugin.verify_contract().unwrap();
    assert_eq!(info.abi_version, Some(1));
    assert!(info.has_generate);
    assert!(!info.has_validate);
    assert_eq!(info.sha256, actual_digest);

    // Wrong checksum must be rejected with ChecksumMismatch before instantiation.
    let err = WasmPlugin::from_bytes_verified(
        "pinned-bad",
        wat.as_bytes(),
        Some("0000000000000000000000000000000000000000000000000000000000000000"),
    )
    .err()
    .expect("mismatched checksum must error");
    assert!(matches!(err, PluginError::ChecksumMismatch { .. }));

    // Verify inline `@sha256:` spec splitting.
    let (path, digest) = split_plugin_checksum("./plugins/scss.wasm@sha256:abcdef");
    assert_eq!(path, "./plugins/scss.wasm");
    assert_eq!(digest, Some("abcdef"));

    // Verify compiler + linter enforce checksum mismatch on disk files too.
    let tmp = temp_test_dir("wasm_checksum");
    let wasm_file = tmp.join("dummy.wasm");
    std::fs::write(&wasm_file, wat.as_bytes()).unwrap();

    let example_dir = workspace_root().join("examples/basic");
    let bad_cfg = Config {
        project: ProjectConfig {
            name: "acme".to_owned(),
            spec: "2025.10".to_owned(),
            resolver: Some(PathBuf::from("system.resolver.json")),
            sources: Vec::new(),
        },
        targets: BTreeMap::from([(
            "custom".to_owned(),
            TargetConfig {
                plugin: wasm_file.to_string_lossy().into_owned(),
                output: PathBuf::from("dist/out.txt"),
                sha256: Some("deadbeef".to_owned()),
                ..TargetConfig::default()
            },
        )]),
        validation: ValidationConfig {
            strict: true,
            plugins: vec![wasm_file.clone()],
            checksums: BTreeMap::from([(
                wasm_file.to_string_lossy().into_owned(),
                "deadbeef".to_owned(),
            )]),
            ..ValidationConfig::default()
        },
        tests: TestsConfig::default(),
        audit: kento_core::AuditConfig::default(),
    };

    let check = check_project(&bad_cfg, &example_dir, &BTreeMap::new()).unwrap();
    let gen_err = generate_targets(&bad_cfg, &check, &example_dir).unwrap_err();
    assert!(gen_err.to_string().contains("SHA-256 mismatch"));

    let lint_diags = run_project_lints(&bad_cfg, &example_dir, &check.graph, &check.resolved);
    assert!(
        lint_diags
            .iter()
            .any(|d| d.message.contains("SHA-256 mismatch")),
        "expected lint diagnostic about SHA-256 mismatch, got: {lint_diags:?}"
    );

    let _ = std::fs::remove_dir_all(&tmp);
}

#[tear_pbt::test(runs = 200)]
fn tear_legacy_hex_upgrade_is_always_valid_dtcg_color() {
    let gen_rgba = (
        r#gen::u8_range(0..=255),
        r#gen::u8_range(0..=255),
        r#gen::u8_range(0..=255),
        r#gen::u8_range(0..=255),
    );

    property(gen_rgba, |_cx, (r, g, b, a)| {
        let hex8 = format!("#{r:02x}{g:02x}{b:02x}{a:02x}");
        let val = parse_legacy_hex_to_dtcg(&hex8).expect("valid 8-digit hex must parse");
        let parsed: ColorValue =
            serde_json::from_value(val).expect("parsed value must be valid DTCG ColorValue");
        parsed.validate().expect("color validation must succeed");
        let expected_hex6 = format!("#{r:02x}{g:02x}{b:02x}");
        let actual_hex6 = parsed.to_hex().expect("to_hex must succeed");
        prop_assert_eq!(actual_hex6, expected_hex6);
        let expected_alpha = f64::from(a) / 255.0;
        prop_assert!((parsed.alpha - expected_alpha).abs() <= 1e-5);
    })
    .check();
}

#[tear_pbt::test(runs = 200)]
fn tear_sha256_is_always_64_lowercase_hex_and_deterministic() {
    let gen_bytes = r#gen::vec(r#gen::u8_range(0..=255), 0..=256);

    property(gen_bytes, |_cx, bytes| {
        let h1 = sha256_hex(&bytes);
        let h2 = sha256_hex(&bytes);
        prop_assert_eq!(&h1, &h2);
        prop_assert_eq!(h1.len(), 64);
        prop_assert!(
            h1.chars()
                .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
        );
    })
    .check();
}

#[test]
fn markdown_reporters_and_multi_context_html_catalog_render_cleanly() {
    let example_dir = workspace_root().join("examples/basic");
    let config = Config::load(&example_dir.join("kento.toml")).unwrap();

    let light = check_project(
        &config,
        &example_dir,
        &BTreeMap::from([("theme".to_owned(), "light".to_owned())]),
    )
    .unwrap();
    let dark = check_project(
        &config,
        &example_dir,
        &BTreeMap::from([("theme".to_owned(), "dark".to_owned())]),
    )
    .unwrap();

    let diff = diff_snapshots(&light.graph, &light.resolved, &dark.resolved);
    let diff_md = render_diff_markdown("theme=light", "theme=dark", &diff);
    assert!(diff_md.contains("### Kento Design Token Diff"));
    assert!(diff_md.contains("color.button.primary.background"));

    let test_report = run_project_tests(&config, &example_dir, &BTreeMap::new()).unwrap();
    let test_md = render_test_markdown(&test_report);
    assert!(test_md.contains("### Kento Token Assertions — ✅ **PASSED**"));
    assert!(test_md.contains("context parity"));

    let lint_diags = run_project_lints(&config, &example_dir, &light.graph, &light.resolved);
    let lint_md = render_lint_markdown(&lint_diags);
    assert!(lint_md.contains("### Kento Policy Lint"));

    let mut snapshots = BTreeMap::new();
    snapshots.insert("light".to_owned(), (light.graph, light.resolved));
    snapshots.insert("dark".to_owned(), (dark.graph, dark.resolved));
    let html = render_multi_context_html_catalog("acme-design-system", "light", &snapshots);
    assert!(html.contains("<select id=\"ctx\""));
    assert!(html.contains("data-ctx=\"dark\""));
    assert!(html.contains("data-type=\"color\""));
}

#[test]
fn zero_config_discovers_tokens_and_resolvers_without_kento_toml() {
    // 1. Standalone `.tokens.json` with NO `kento.toml` and NO resolver.
    let solo_dir = temp_test_dir("zero_config_tokens");
    std::fs::create_dir_all(solo_dir.join("tokens")).unwrap();
    std::fs::write(
        solo_dir.join("tokens/brand.tokens.json"),
        r##"{
          "color": {
            "$type": "color",
            "primary": {
              "$value": { "colorSpace": "srgb", "components": [0.145, 0.388, 0.922], "hex": "#2563EB" }
            }
          }
        }"##,
    )
    .unwrap();

    let (cfg, base_dir) = Config::discover(&solo_dir).unwrap();
    assert_eq!(base_dir, solo_dir);
    assert!(cfg.project.resolver.is_none());
    assert_eq!(
        cfg.project.sources,
        vec![PathBuf::from("tokens/brand.tokens.json")]
    );
    assert!(cfg.targets.contains_key("css"));
    assert!(cfg.targets.contains_key("typescript"));
    assert!(cfg.targets.contains_key("json"));

    let check = check_project(&cfg, &base_dir, &BTreeMap::new()).unwrap();
    assert_eq!(check.error_count(), 0);
    let generated = generate_targets(&cfg, &check, &base_dir).unwrap();
    assert_eq!(generated.len(), 3);
    assert!(
        generated
            .iter()
            .any(|f| f.contents.contains("--color-primary: #2563EB;"))
    );

    // 2. Resolver-backed project with NO `kento.toml`.
    let res_dir = temp_test_dir("zero_config_resolver");
    std::fs::create_dir_all(res_dir.join("tokens")).unwrap();
    std::fs::write(
        res_dir.join("tokens/base.tokens.json"),
        r#"{
          "spacing": {
            "$type": "dimension",
            "md": { "$value": { "value": 16, "unit": "px" } }
          }
        }"#,
    )
    .unwrap();
    std::fs::write(
        res_dir.join("system.resolver.json"),
        r##"{
          "version": "2025.10",
          "sets": { "base": { "sources": [{ "$ref": "tokens/base.tokens.json" }] } },
          "resolutionOrder": [{ "$ref": "#/sets/base" }]
        }"##,
    )
    .unwrap();

    let (res_cfg, res_base) = Config::load_from_target(&res_dir).unwrap();
    assert_eq!(
        res_cfg.project.resolver,
        Some(PathBuf::from("system.resolver.json"))
    );
    let res_check = check_project(&res_cfg, &res_base, &BTreeMap::new()).unwrap();
    assert_eq!(res_check.error_count(), 0);
    assert_eq!(res_check.resolved.len(), 1);

    // 3. Empty directory returns helpful ConfigError::NotFound.
    let empty_dir = temp_test_dir("zero_config_empty");
    let err = Config::discover(&empty_dir).unwrap_err();
    assert!(err.to_string().contains("no kento.toml"));

    let _ = std::fs::remove_dir_all(&solo_dir);
    let _ = std::fs::remove_dir_all(&res_dir);
    let _ = std::fs::remove_dir_all(&empty_dir);
}
