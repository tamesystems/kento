//! Tests and Tear (`tear-pbt`) properties for Kento's sandboxed external WASM plugin runtime
//! (`kento-plugin-wasm`).

use kento_compiler::{check_project, generate_targets, run_project_lints};
use kento_core::{
    Config, DiagnosticCode, ProjectConfig, Severity, TargetConfig, TestsConfig, ValidationConfig,
};
use kento_plugin::{PluginError, pack_ptr_len, unpack_ptr_len};
use kento_plugin_wasm::WasmPlugin;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use tear_pbt::prelude::*;

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

#[tear_pbt::test(runs = 200)]
fn abi_ptr_len_packing_roundtrips_for_all_u32_pairs() {
    let pair = r#gen::tuple((
        r#gen::u32_range(0..=u32::MAX),
        r#gen::u32_range(0..=u32::MAX),
    ));
    property(pair, |_cx, (ptr, len)| {
        let packed = pack_ptr_len(ptr, len);
        let (got_ptr, got_len) = unpack_ptr_len(packed);
        prop_assert_eq!(got_ptr, ptr);
        prop_assert_eq!(got_len, len);
    })
    .check();
}

#[tear_pbt::test(runs = 150)]
fn arbitrary_non_wasm_bytes_are_cleanly_rejected() {
    property(
        r#gen::vec(r#gen::u8_range(0..=255), 0..=64),
        |_cx, bytes| {
            // Skip the astronomically unlikely valid WASM magic header `\0asm`.
            if bytes.starts_with(b"\0asm") {
                return;
            }
            let res = WasmPlugin::from_bytes("fuzz.wasm", &bytes);
            prop_assert!(matches!(res, Err(PluginError::AbiViolation { .. })));
        },
    )
    .check();
}

/// Verifies deterministic `wasmi` fuel metering terminates a hostile infinite-loop plugin.
#[test]
fn hostile_infinite_loop_plugin_terminates_via_fuel_limit() {
    let wat = r#"
        (module
            (memory (export "memory") 1)
            (func (export "kento_alloc") (param i32) (result i32)
                (i32.const 0))
            (func (export "kento_generate") (param i32 i32) (result i64)
                (loop (br 0))
                (i64.const 0))
        )
    "#;

    let plugin = WasmPlugin::from_bytes("infinite-loop.wasm", wat.as_bytes())
        .expect("WAT module should compile")
        .with_fuel_limit(1_000);

    let err = plugin
        .invoke_json("kento_generate", b"{}")
        .expect_err("infinite loop must terminate with FuelExhausted");
    assert!(
        matches!(err, PluginError::FuelExhausted { limit: 1_000, .. }),
        "expected FuelExhausted, got {err:?}"
    );
}

/// Verifies ABI version mismatch and out-of-bounds return pointers are cleanly rejected.
#[test]
fn rejects_abi_version_mismatch_and_out_of_bounds_pointer() {
    let bad_abi = r#"
        (module
            (memory (export "memory") 1)
            (func (export "kento_abi_version") (result i32) (i32.const 99))
            (func (export "kento_alloc") (param i32) (result i32) (i32.const 0))
            (func (export "kento_generate") (param i32 i32) (result i64) (i64.const 0))
        )
    "#;
    let err = WasmPlugin::from_bytes("bad-abi.wasm", bad_abi.as_bytes())
        .unwrap()
        .invoke_json("kento_generate", b"{}")
        .unwrap_err();
    assert!(matches!(err, PluginError::AbiViolation { .. }), "{err:?}");

    let oob_ptr = r#"
        (module
            (memory (export "memory") 1)
            (func (export "kento_alloc") (param i32) (result i32) (i32.const 0))
            (func (export "kento_generate") (param i32 i32) (result i64)
                ;; ptr = 0x0010_0000 (past 1-page memory), len = 16
                (i64.const 4503599627370512))
        )
    "#;
    let err = WasmPlugin::from_bytes("oob.wasm", oob_ptr.as_bytes())
        .unwrap()
        .invoke_json("kento_generate", b"{}")
        .unwrap_err();
    assert!(matches!(err, PluginError::AbiViolation { .. }), "{err:?}");
}

#[test]
fn executes_real_compiled_scss_wasm_plugin_through_kento_compiler() {
    let root = workspace_root();
    let plugin_manifest = root.join("examples/plugins/scss-generator/Cargo.toml");

    let status = Command::new("cargo")
        .args([
            "build",
            "--manifest-path",
            plugin_manifest.to_str().unwrap(),
            "--target",
            "wasm32-unknown-unknown",
            "--release",
        ])
        .status()
        .expect("cargo must be available");
    assert!(
        status.success(),
        "example SCSS WASM plugin failed to compile"
    );

    let wasm_path = root.join(
        "examples/plugins/scss-generator/target/wasm32-unknown-unknown/release/kento_example_scss_plugin.wasm",
    );
    assert!(
        wasm_path.exists(),
        "compiled wasm plugin missing at {}",
        wasm_path.display()
    );

    let example_dir = root.join("examples/basic");
    let config = Config {
        project: ProjectConfig {
            name: "acme-design-system".to_owned(),
            spec: "2025.10".to_owned(),
            resolver: Some(PathBuf::from("system.resolver.json")),
            sources: Vec::new(),
        },
        targets: BTreeMap::from([(
            "scss".to_owned(),
            TargetConfig {
                plugin: wasm_path.to_string_lossy().into_owned(),
                output: PathBuf::from("dist/scss/_tokens.scss"),
                preserve_references: false,
                contexts: false,
                sha256: None,
                layer: None,
                rem_base: 16.0,
            },
        )]),
        validation: ValidationConfig {
            strict: true,
            plugins: Vec::new(),
            checksums: BTreeMap::new(),
        },
        tests: TestsConfig::default(),
    };

    let check = check_project(&config, &example_dir, &BTreeMap::new()).unwrap();
    assert_eq!(check.error_count(), 0, "{:?}", check.diagnostics);

    let generated = generate_targets(&config, &check, &example_dir).unwrap();
    assert_eq!(generated.len(), 1);
    let scss = &generated[0].contents;
    assert!(scss.contains("// Generated by external Kento WASM SCSS plugin"));
    assert!(scss.contains("$color-blue: #2563EB;"));
    assert!(scss.contains("$color-button-primary-background: #2563EB;"));
    assert!(scss.contains("$spacing-md: 16px;"));
}

#[test]
fn executes_real_compiled_naming_policy_wasm_validator_through_project_lints() {
    let root = workspace_root();
    let plugin_manifest = root.join("examples/plugins/naming-policy/Cargo.toml");

    let status = Command::new("cargo")
        .args([
            "build",
            "--manifest-path",
            plugin_manifest.to_str().unwrap(),
            "--target",
            "wasm32-unknown-unknown",
            "--release",
        ])
        .status()
        .expect("cargo must be available");
    assert!(
        status.success(),
        "example naming-policy WASM validator failed to compile"
    );

    let wasm_path = root.join(
        "examples/plugins/naming-policy/target/wasm32-unknown-unknown/release/kento_example_naming_policy.wasm",
    );
    assert!(wasm_path.exists());

    let example_dir = root.join("examples/basic");
    let config = Config {
        project: ProjectConfig {
            name: "acme-design-system".to_owned(),
            spec: "2025.10".to_owned(),
            resolver: Some(PathBuf::from("system.resolver.json")),
            sources: Vec::new(),
        },
        targets: BTreeMap::new(),
        validation: ValidationConfig {
            strict: true,
            plugins: vec![wasm_path],
            checksums: BTreeMap::new(),
        },
        tests: TestsConfig::default(),
    };

    let check = check_project(&config, &example_dir, &BTreeMap::new()).unwrap();
    let lints = run_project_lints(&config, &example_dir, &check.graph, &check.resolved);

    // `spacing.button.paddingX` contains uppercase `X` and must be flagged by the WASM validator.
    assert!(
        lints.iter().any(|d| {
            d.code == DiagnosticCode::PluginRule
                && d.severity == Severity::Warning
                && d.token_path.as_deref() == Some("spacing.button.paddingX")
        }),
        "expected PluginRule warning on spacing.button.paddingX, got: {lints:?}"
    );
}
