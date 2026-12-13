use kento_compiler::{
    check_project, diff_snapshots, filter_resolved, generate_targets, glob_match,
    run_configured_lint_rules, run_project_lints,
};
use kento_core::{
    Config, DiagnosticCode, LintRulesConfig, NamingCase, ProjectConfig, Severity, TargetConfig,
    TestsConfig, TokenPath, ValidationConfig,
};
use kento_lsp::LspServer;
use kento_parser::{index_json_key_spans, parse_str};
use kento_resolver::resolve_graph;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Instant;
use tear_pbt::prelude::*;

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

#[test]
fn source_spans_attach_exact_line_and_column_to_parser_resolver_and_lsp() {
    let doc = r##"{
  "color": {
    "$type": "color",
    "brand": {
      "$value": {
        "colorSpace": "srgb",
        "components": [0.145, 0.388, 0.922],
        "hex": "#2563EB"
      }
    },
    "broken": {
      "$value": "{color.does.not.exist}"
    }
  }
}"##;

    let spans = index_json_key_spans(doc);
    assert_eq!(spans["color.brand"].line, 4);
    assert_eq!(spans["color.broken"].line, 11);

    let parsed = parse_str(doc, Some(Path::new("tokens.json")));
    assert_eq!(parsed.diagnostics.len(), 0);
    let broken_path = TokenPath::parse("color.broken").unwrap();
    let broken_node = parsed.graph.get(&broken_path).unwrap();
    assert_eq!(broken_node.span.unwrap().line, 11);

    let resolved = resolve_graph(&parsed.graph, true);
    let diag = resolved
        .diagnostics
        .iter()
        .find(|d| d.code == DiagnosticCode::UnresolvedAlias)
        .expect("expected unresolved alias diagnostic");
    assert_eq!(diag.span.unwrap().line, 11);
    assert!(
        diag.to_string().contains("tokens.json:11:"),
        "expected file:line:col in display, got: {diag}"
    );

    // Invalid JSON also captures exact serde_json line:col span.
    let bad = parse_str(
        "{\n  \"color\": {\n    bad\n  }\n}",
        Some(Path::new("bad.json")),
    );
    assert_eq!(bad.diagnostics[0].code, DiagnosticCode::InvalidJson);
    assert_eq!(bad.diagnostics[0].span.unwrap().line, 3);

    // LSP publishes exact 0-based line 10 (1-based line 11) range for `color.broken`.
    let mut lsp = LspServer::new(None);
    let replies = lsp.handle_message(
        &json!({
            "jsonrpc": "2.0",
            "method": "textDocument/didOpen",
            "params": {
                "textDocument": {
                    "uri": "file:///tokens.json",
                    "languageId": "json",
                    "version": 1,
                    "text": doc
                }
            }
        })
        .to_string(),
    );
    let notif: Value = serde_json::from_str(&replies[0]).unwrap();
    let lsp_line = notif["params"]["diagnostics"][0]["range"]["start"]["line"]
        .as_u64()
        .unwrap();
    assert_eq!(lsp_line, 10);
}

#[test]
fn target_filters_prefixes_split_by_group_mode_selectors_and_gamut_fallbacks() {
    let example_dir = workspace_root().join("examples/basic");
    let mut config = Config::load(&example_dir.join("kento.toml")).unwrap();

    // 1. Filtered + prefixed + custom @media mode_selectors + @supports gamut_fallbacks CSS
    config.targets = BTreeMap::from([(
        "css".to_owned(),
        TargetConfig {
            plugin: "css".to_owned(),
            output: PathBuf::from("dist/css/semantic.css"),
            preserve_references: true,
            contexts: true,
            include: vec!["color.button.*".to_owned(), "color.blue.500".to_owned()],
            exclude: vec!["color.neutral.*".to_owned()],
            prefix: Some("ds".to_owned()),
            strip_prefix: Some("color.".to_owned()),
            mode_selectors: BTreeMap::from([(
                "theme=dark".to_owned(),
                "@media (prefers-color-scheme: dark)".to_owned(),
            )]),
            gamut_fallbacks: true,
            ..TargetConfig::default()
        },
    )]);

    let check = check_project(&config, &example_dir, &BTreeMap::new()).unwrap();
    assert_eq!(check.error_count(), 0);

    let files = generate_targets(&config, &check, &example_dir).unwrap();
    assert_eq!(files.len(), 1);
    let css = &files[0].contents;

    // Prefix + strip_prefix applied cleanly (`color.button.primary.background` -> `--ds-button-primary-background`).
    assert!(
        css.contains("--ds-button-primary-background: #2563EB;"),
        "{css}"
    );
    // Excluded primitive (`color.blue.$root`) was NOT emitted, so `preserve_references` fell back
    // safely to concrete value instead of a dangling `var(--ds-blue)`.
    assert!(!css.contains("var(--ds-blue)"), "{css}");
    // Wide-gamut OKLCH token gets sRGB hex fallback in `:root` + `@supports` progressive upgrade!
    assert!(css.contains("@supports (color: oklch(0 0 0))"), "{css}");
    assert!(
        css.contains("--ds-blue-500: oklch(0.623 0.214 259.815);"),
        "{css}"
    );
    // Custom `@media (prefers-color-scheme: dark)` wraps `:root { ... }` cleanly.
    assert!(
        css.contains("@media (prefers-color-scheme: dark) {"),
        "{css}"
    );
    assert!(css.contains("  :root {"), "{css}");
    assert!(!css.contains("[data-theme=\"dark\"]"), "{css}");

    // 2. `split_by_group = true` splits output into `color.css`, `spacing.css`, etc.
    config.targets = BTreeMap::from([(
        "css_split".to_owned(),
        TargetConfig {
            plugin: "css".to_owned(),
            output: PathBuf::from("dist/css/tokens.css"),
            split_by_group: true,
            ..TargetConfig::default()
        },
    )]);
    let split_files = generate_targets(&config, &check, &example_dir).unwrap();
    let names: Vec<String> = split_files
        .iter()
        .map(|f| f.path.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert!(names.contains(&"color.css".to_owned()), "{names:?}");
    assert!(names.contains(&"spacing.css".to_owned()), "{names:?}");
    assert!(names.contains(&"typography.css".to_owned()), "{names:?}");
}

#[test]
fn configurable_builtin_lint_rules_enforce_descriptions_casing_raw_values_spaces_and_depth() {
    let example_dir = workspace_root().join("examples/basic");
    let mut config = Config::load(&example_dir.join("kento.toml")).unwrap();
    config.validation.rules = LintRulesConfig {
        require_description: vec!["color.surface.*".to_owned()],
        naming_case: Some(NamingCase::KebabCase),
        no_raw_values_in: vec!["color.blue.*".to_owned()],
        allowed_color_spaces: vec!["srgb".to_owned()],
        max_alias_depth: Some(0),
    };

    let check = check_project(&config, &example_dir, &BTreeMap::new()).unwrap();
    let diags = run_project_lints(&config, &example_dir, &check.graph, &check.resolved);

    let policy_msgs: Vec<&str> = diags
        .iter()
        .filter(|d| d.code == DiagnosticCode::PolicyViolation && d.severity == Severity::Warning)
        .map(|d| d.message.as_str())
        .collect();

    assert!(
        policy_msgs
            .iter()
            .any(|m| m.contains("color.surface.canvas")
                && m.contains("missing a required $description")),
        "{policy_msgs:?}"
    );
    assert!(
        policy_msgs
            .iter()
            .any(|m| m.contains("spacing.button.paddingX") && m.contains("naming_case")),
        "{policy_msgs:?}"
    );
    assert!(
        policy_msgs
            .iter()
            .any(|m| m.contains("color.blue.500") && m.contains("must reference an alias")),
        "{policy_msgs:?}"
    );
    assert!(
        policy_msgs
            .iter()
            .any(|m| m.contains("color.blue.500") && m.contains("disallowed colorSpace 'oklch'")),
        "{policy_msgs:?}"
    );
    assert!(
        policy_msgs
            .iter()
            .any(|m| m.contains("exceeds max_alias_depth (0)")),
        "{policy_msgs:?}"
    );

    // Also verify direct `run_configured_lint_rules` returns empty when rules are default.
    assert_eq!(
        run_configured_lint_rules(&LintRulesConfig::default(), &check.graph, &check.resolved).len(),
        0
    );
}

#[test]
#[allow(clippy::too_many_lines)]
fn enterprise_scale_2500_tokens_parse_resolve_diff_and_compile_fast() {
    // Generate a realistic 2,520-token enterprise design system:
    // - 1,000 OKLCH/sRGB primitive colors (50 palettes x 20 shades)
    // - 1,000 semantic color aliases referencing primitives
    // - 320 spacing/size dimensions
    // - 200 numeric/duration/font-weight tokens
    let mut color_group = Map::new();
    color_group.insert("$type".to_owned(), Value::String("color".to_owned()));

    let mut prim_group = Map::new();
    let mut sem_group = Map::new();
    for p in 0u32..50 {
        let mut palette = Map::new();
        let mut sem_palette = Map::new();
        for step in 0u32..20 {
            let l = 0.15 + f64::from(step) * 0.04;
            let hue = f64::from((p * 7) % 360);
            let shade_key = format!("s{step:02}");
            palette.insert(
                shade_key.clone(),
                json!({
                    "$value": { "colorSpace": "oklch", "components": [l, 0.14, hue] }
                }),
            );
            sem_palette.insert(
                shade_key.clone(),
                json!({
                    "$description": "Semantic surface token",
                    "$value": format!("{{color.primitive.p{p:02}.{shade_key}}}")
                }),
            );
        }
        prim_group.insert(format!("p{p:02}"), Value::Object(palette));
        sem_group.insert(format!("s{p:02}"), Value::Object(sem_palette));
    }
    color_group.insert("primitive".to_owned(), Value::Object(prim_group));
    color_group.insert("semantic".to_owned(), Value::Object(sem_group));

    let mut spacing_group = Map::new();
    spacing_group.insert("$type".to_owned(), Value::String("dimension".to_owned()));
    for i in 0u32..320 {
        spacing_group.insert(
            format!("step{i:03}"),
            json!({ "$value": { "value": f64::from(i + 1) * 2.0, "unit": "px" } }),
        );
    }

    let mut scale_group = Map::new();
    scale_group.insert("$type".to_owned(), Value::String("number".to_owned()));
    for i in 0u32..200 {
        scale_group.insert(format!("n{i:03}"), json!({ "$value": f64::from(i) }));
    }

    let doc = json!({
        "color": Value::Object(color_group),
        "spacing": Value::Object(spacing_group),
        "scale": Value::Object(scale_group),
    });
    let raw_json = serde_json::to_string(&doc).unwrap();

    let t0 = Instant::now();
    let parsed = parse_str(&raw_json, Some(Path::new("enterprise.tokens.json")));
    let parse_ms = t0.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(parsed.diagnostics.len(), 0);
    assert_eq!(parsed.graph.len(), 2520);

    let t1 = Instant::now();
    let resolved = resolve_graph(&parsed.graph, true);
    let resolve_ms = t1.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(resolved.diagnostics.len(), 0);
    assert_eq!(resolved.tokens.len(), 2520);

    let t2 = Instant::now();
    let diff = diff_snapshots(&parsed.graph, &resolved.tokens, &resolved.tokens);
    let diff_ms = t2.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(diff.changes.len(), 0);

    // Compile CSS (with gamut fallbacks) + Tailwind + TypeScript + React Native + Swift + Kotlin + JSON
    let tmp = std::env::temp_dir().join(format!("kento_scale_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    std::fs::write(tmp.join("enterprise.tokens.json"), &raw_json).unwrap();

    let cfg = Config {
        project: ProjectConfig {
            name: "enterprise".to_owned(),
            spec: "2025.10".to_owned(),
            resolver: None,
            sources: vec![PathBuf::from("enterprise.tokens.json")],
        },
        targets: BTreeMap::from([
            (
                "css".to_owned(),
                TargetConfig {
                    plugin: "css".to_owned(),
                    output: PathBuf::from("dist/tokens.css"),
                    preserve_references: true,
                    gamut_fallbacks: true,
                    ..TargetConfig::default()
                },
            ),
            (
                "tailwind".to_owned(),
                TargetConfig {
                    plugin: "tailwind".to_owned(),
                    output: PathBuf::from("dist/theme.css"),
                    ..TargetConfig::default()
                },
            ),
            (
                "ts".to_owned(),
                TargetConfig {
                    plugin: "typescript".to_owned(),
                    output: PathBuf::from("dist/tokens.ts"),
                    ..TargetConfig::default()
                },
            ),
            (
                "rn".to_owned(),
                TargetConfig {
                    plugin: "react-native".to_owned(),
                    output: PathBuf::from("dist/rn.ts"),
                    ..TargetConfig::default()
                },
            ),
            (
                "swift".to_owned(),
                TargetConfig {
                    plugin: "swift".to_owned(),
                    output: PathBuf::from("dist/Tokens.swift"),
                    ..TargetConfig::default()
                },
            ),
            (
                "kotlin".to_owned(),
                TargetConfig {
                    plugin: "kotlin".to_owned(),
                    output: PathBuf::from("dist/Tokens.kt"),
                    ..TargetConfig::default()
                },
            ),
        ]),
        validation: ValidationConfig::default(),
        tests: TestsConfig::default(),
        audit: kento_core::AuditConfig::default(),
    };

    let t3 = Instant::now();
    let check = check_project(&cfg, &tmp, &BTreeMap::new()).unwrap();
    let generated = generate_targets(&cfg, &check, &tmp).unwrap();
    let build_ms = t3.elapsed().as_secs_f64() * 1000.0;

    assert_eq!(generated.len(), 6);
    eprintln!(
        "[kento-scale-2520] parse={parse_ms:.1}ms resolve={resolve_ms:.1}ms diff={diff_ms:.1}ms full-6-target-build={build_ms:.1}ms"
    );

    // Filter check on 2,520 tokens
    let sem_only = filter_resolved(
        &resolved.tokens,
        &TargetConfig {
            include: vec!["color.semantic.*".to_owned()],
            ..TargetConfig::default()
        },
    );
    assert_eq!(sem_only.len(), 1000);

    let _ = std::fs::remove_dir_all(&tmp);
}

#[tear_pbt::test(runs = 200)]
fn tear_json_span_indexer_never_panics_on_arbitrary_input() {
    let chars = [
        '{', '}', '[', ']', ':', ',', '"', '\\', 'a', '1', '\n', ' ', 'u', '0', 'é',
    ];
    let gen_str = r#gen::vec(r#gen::usize_range(0..=(chars.len() - 1)), 0..=128)
        .map(move |idxs| idxs.into_iter().map(|i| chars[i]).collect::<String>());

    property(gen_str, |_cx, raw| {
        let spans = index_json_key_spans(&raw);
        for span in spans.values() {
            prop_assert!(span.line >= 1);
            prop_assert!(span.column >= 1);
            prop_assert!(span.end_line >= span.line);
        }
    })
    .check();
}

#[tear_pbt::test(runs = 200)]
fn tear_glob_match_laws() {
    let chars = ['a', 'b', '.', '-', '0', '1'];
    let gen_word = r#gen::vec(r#gen::usize_range(0..=(chars.len() - 1)), 1..=16)
        .map(move |idxs| idxs.into_iter().map(|i| chars[i]).collect::<String>());

    property((gen_word.clone(), gen_word), |_cx, (a, b)| {
        // Reflexivity & universal wildcard
        prop_assert!(glob_match(&a, &a));
        prop_assert!(glob_match("*", &a));
        prop_assert!(glob_match("**", &a));
        // Prefix & suffix wildcards
        let joined = format!("{a}.{b}");
        prop_assert!(glob_match(&format!("{a}.*"), &joined));
        prop_assert!(glob_match(&format!("*.{b}"), &joined));
    })
    .check();
}
