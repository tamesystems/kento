//! Phase 2 toolchain tests & Tear (`tear-pbt`) property tests:
//! - WCAG 2.1 contrast ratio mathematical invariants
//! - Semantic diff reflexivity, add/remove duality, `SemVer` soundness, and blast radius
//! - Canonical DTCG JSON formatter idempotence and semantic preservation
//! - Multi-context CSS layering (`:root` + `[data-theme="dark"]`) and TypeScript generation
//! - Built-in lint validators (`DeprecatedReferenceValidator`)

use kento_color::{ColorComponent, ColorSpace, ColorValue};
use kento_compiler::{
    SemVerBump, TokenChangeKind, check_project, diff_snapshots, format_dtcg_str, generate_targets,
    run_default_lints,
};
use kento_core::{Config, DiagnosticCode, TokenGraph, TokenNode, TokenPath, TokenType, TokenValue};
use kento_parser::parse_str;
use kento_resolver::resolve_graph;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::path::Path;
use tear_pbt::prelude::*;

fn srgb_gen() -> Gen<ColorValue> {
    r#gen::tuple((
        r#gen::u16_range(0..=1000),
        r#gen::u16_range(0..=1000),
        r#gen::u16_range(0..=1000),
    ))
    .map(|(r, g, b)| ColorValue {
        color_space: ColorSpace::Srgb,
        components: [
            ColorComponent::Number(f64::from(r) / 1000.0),
            ColorComponent::Number(f64::from(g) / 1000.0),
            ColorComponent::Number(f64::from(b) / 1000.0),
        ],
        alpha: 1.0,
        hex: None,
    })
}

#[tear_pbt::test(runs = 200)]
fn wcag_contrast_ratio_algebraic_laws() {
    property((srgb_gen(), srgb_gen()), |_cx, (a, b)| {
        let self_ratio = a.contrast_ratio(&a).expect("sRGB contrast");
        prop_assert!((self_ratio - 1.0).abs() < 1e-12);

        let ab = a.contrast_ratio(&b).expect("sRGB contrast");
        let ba = b.contrast_ratio(&a).expect("sRGB contrast");
        prop_assert!((ab - ba).abs() < 1e-12, "contrast must be symmetric");
        prop_assert!(
            (1.0 - 1e-9..=21.0 + 1e-9).contains(&ab),
            "contrast ratio out of WCAG [1, 21] bounds: {ab}"
        );
    })
    .check();
}

#[test]
fn wcag_black_vs_white_is_twenty_one() {
    let black = ColorValue {
        color_space: ColorSpace::Srgb,
        components: [
            ColorComponent::Number(0.0),
            ColorComponent::Number(0.0),
            ColorComponent::Number(0.0),
        ],
        alpha: 1.0,
        hex: None,
    };
    let white = ColorValue {
        color_space: ColorSpace::Srgb,
        components: [
            ColorComponent::Number(1.0),
            ColorComponent::Number(1.0),
            ColorComponent::Number(1.0),
        ],
        alpha: 1.0,
        hex: None,
    };
    let ratio = black.contrast_ratio(&white).unwrap();
    assert!((ratio - 21.0).abs() < 1e-9);
}

#[derive(Clone, Debug)]
enum TokenSpec {
    Absent,
    Number(i64),
    Dimension(i64),
}

fn token_map_gen() -> Gen<Vec<TokenSpec>> {
    let slot = r#gen::one_of(vec![
        r#gen::constant(TokenSpec::Absent),
        r#gen::i64_range(0..=5).map(TokenSpec::Number),
        r#gen::i64_range(0..=5).map(TokenSpec::Dimension),
    ]);
    r#gen::vec(slot, 5..=5)
}

fn build_graph_from_specs(specs: &[TokenSpec]) -> TokenGraph {
    let names = ["t0", "t1", "t2", "t3", "t4"];
    let mut graph = TokenGraph::new();
    for (i, spec) in specs.iter().enumerate() {
        let (ty, val) = match spec {
            TokenSpec::Absent => continue,
            TokenSpec::Number(v) => (TokenType::Number, TokenValue::Raw(json!(v))),
            TokenSpec::Dimension(v) => (
                TokenType::Dimension,
                TokenValue::Raw(json!({ "value": v, "unit": "px" })),
            ),
        };
        graph.insert(TokenNode {
            path: TokenPath::parse(names[i]).unwrap(),
            token_type: Some(ty),
            custom_type: None,
            value: val,
            description: None,
            deprecated: None,
            extensions: BTreeMap::new(),
            source: None,
            span: None,
        });
    }
    graph
}

#[tear_pbt::test(runs = 200)]
fn semantic_diff_algebraic_laws() {
    property(
        (token_map_gen(), token_map_gen()),
        |_cx, (a_specs, b_specs)| {
            let g_a = build_graph_from_specs(&a_specs);
            let g_b = build_graph_from_specs(&b_specs);
            let r_a = resolve_graph(&g_a, true);
            let r_b = resolve_graph(&g_b, true);

            // Reflexivity: diff(A, A) is empty and recommends no bump.
            let self_diff = diff_snapshots(&g_a, &r_a.tokens, &r_a.tokens);
            prop_assert!(self_diff.is_empty());
            prop_assert_eq!(self_diff.suggested_bump, SemVerBump::None);

            let ab = diff_snapshots(&g_a, &r_a.tokens, &r_b.tokens);
            let ba = diff_snapshots(&g_b, &r_b.tokens, &r_a.tokens);

            // Add/remove duality across direction reversal.
            prop_assert_eq!(ab.summary.added, ba.summary.removed);
            prop_assert_eq!(ab.summary.removed, ba.summary.added);

            // Breaking changes iff Major bump.
            prop_assert_eq!(ab.has_breaking(), ab.suggested_bump == SemVerBump::Major);
            prop_assert_eq!(ba.has_breaking(), ba.suggested_bump == SemVerBump::Major);
        },
    )
    .check();
}

#[tear_pbt::test(runs = 200)]
fn format_dtcg_is_idempotent_and_semantically_preserving() {
    let entry_gen = r#gen::vec(
        r#gen::tuple((
            r#gen::usize_range(0..=3),
            r#gen::i64_range(0..=20),
            r#gen::bool(),
        )),
        1..=6,
    );

    property(entry_gen, |_cx, entries| {
        let names = ["z", "a", "m", "b"];
        let mut group = Map::new();
        for (idx, val, has_desc) in entries {
            let mut tok = Map::new();
            // Intentionally insert keys in non-canonical order (`$value` before `$type`).
            tok.insert("$value".to_owned(), json!(val));
            if has_desc {
                tok.insert("$description".to_owned(), json!("desc"));
            }
            tok.insert("$type".to_owned(), json!("number"));
            group.insert(names[idx].to_owned(), Value::Object(tok));
        }

        let raw = serde_json::to_string(&Value::Object(group)).unwrap();
        let once = format_dtcg_str(&raw).expect("valid JSON formats cleanly");
        let twice = format_dtcg_str(&once).expect("formatted JSON re-formats cleanly");

        // Idempotence.
        prop_assert_eq!(once.clone(), twice);

        // Semantic preservation.
        let r_raw = resolve_graph(&parse_str(&raw, None).graph, true);
        let r_fmt = resolve_graph(&parse_str(&once, None).graph, true);
        prop_assert_eq!(r_raw.tokens.len(), r_fmt.tokens.len());
        for (path, tok) in &r_raw.tokens {
            prop_assert_eq!(&r_fmt.tokens[path].value, &tok.value);
            prop_assert_eq!(r_fmt.tokens[path].token_type, tok.token_type);
        }
    })
    .check();
}

#[test]
fn semantic_diff_reports_blast_radius_for_removed_primitive() {
    let v1 = r#"{
        "spacing": {
            "$type": "dimension",
            "base": { "$value": { "value": 8, "unit": "px" } },
            "card": { "$value": "{spacing.base}" },
            "modal": { "$value": "{spacing.card}" }
        }
    }"#;
    let v2 = r#"{
        "spacing": {
            "$type": "dimension",
            "card": { "$value": { "value": 8, "unit": "px" } },
            "modal": { "$value": "{spacing.card}" }
        }
    }"#;

    let g1 = parse_str(v1, None).graph;
    let g2 = parse_str(v2, None).graph;
    let r1 = resolve_graph(&g1, true);
    let r2 = resolve_graph(&g2, true);

    let diff = diff_snapshots(&g1, &r1.tokens, &r2.tokens);
    assert_eq!(diff.suggested_bump, SemVerBump::Major);
    assert_eq!(diff.summary.removed, 1);

    let removed = diff
        .changes
        .iter()
        .find(|c| c.path.as_str() == "spacing.base")
        .expect("spacing.base removal should be reported");
    assert!(matches!(
        removed.kind,
        TokenChangeKind::Removed {
            dependent_count: 2,
            ..
        }
    ));
}

#[test]
fn generates_multi_context_css_and_typescript_for_example_project() {
    let workspace_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    let example_dir = workspace_root.join("examples/basic");
    let config = Config::load(&example_dir.join("kento.toml")).unwrap();

    let check = check_project(&config, &example_dir, &BTreeMap::new()).unwrap();
    assert_eq!(check.error_count(), 0, "{:?}", check.diagnostics);

    let files = generate_targets(&config, &check, &example_dir).unwrap();
    let css = files
        .iter()
        .find(|f| f.path.ends_with("tokens.css"))
        .expect("CSS output");
    let ts = files
        .iter()
        .find(|f| f.path.ends_with("typescript/tokens.ts"))
        .expect("TypeScript output");

    // Multi-context CSS emits default `:root` plus minimal `[data-theme="dark"]` override block.
    assert!(css.contents.contains(":root {"));
    assert!(css.contents.contains("[data-theme=\"dark\"] {"));
    assert!(
        css.contents
            .contains("--color-button-primary-background: var(--color-blue-500);")
    );
    assert!(
        css.contents
            .contains("--color-surface-canvas: var(--color-neutral-900);")
    );

    // TypeScript output exports typed `tokens`, `cssVars`, `TokenName`, and JSDoc descriptions.
    assert!(ts.contents.contains("export const tokens = {"));
    assert!(ts.contents.contains("export const cssVars = {"));
    assert!(
        ts.contents
            .contains("export type TokenName = keyof typeof tokens;")
    );
    assert!(
        ts.contents
            .contains("/** Default background color for primary CTA buttons */")
    );
}

#[test]
fn lint_flags_reference_to_deprecated_token() {
    let doc = r#"{
        "spacing": {
            "$type": "dimension",
            "old": {
                "$deprecated": "Use spacing.md instead",
                "$value": { "value": 12, "unit": "px" }
            },
            "button": {
                "$value": "{spacing.old}"
            }
        }
    }"#;

    let graph = parse_str(doc, None).graph;
    let resolved = resolve_graph(&graph, true);
    let diags = run_default_lints(&graph, &resolved.tokens);

    assert!(
        diags
            .iter()
            .any(|d| d.code == DiagnosticCode::DeprecatedReference
                && d.token_path.as_deref() == Some("spacing.button")),
        "{diags:?}"
    );
}
