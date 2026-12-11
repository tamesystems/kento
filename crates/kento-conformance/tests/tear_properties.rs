//! Property-based tests powered by Tear (`tear-pbt`) covering Kento's core invariants:
//! - `TokenPath` <-> RFC 6901 JSON Pointer bijective round-trips
//! - DTCG Color module sRGB <-> OKLCH and HSL/HWB conversion invariants
//! - `TokenGraph` bidirectional edge symmetry & transitive impact closure under overwrites
//! - DTCG deep-merge algebraic laws (identity, idempotence, token atomicity)
//! - Resolver termination, cycle detection, and soundness on arbitrary alias topologies

use kento_color::{ColorComponent, ColorSpace, ColorValue};
use kento_core::{DiagnosticCode, TokenGraph, TokenNode, TokenPath, TokenType, TokenValue};
use kento_parser::merge_token_documents;
use kento_resolver::resolve_graph;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use tear_pbt::prelude::*;

/// Small pool of valid segment characters including RFC 6901 escape chars (`~`, `/`).
fn valid_segment_gen() -> Gen<String> {
    let chars = ['a', 'b', '0', '1', '-', '_', '~', '/'];
    r#gen::vec(r#gen::usize_range(0..=(chars.len() - 1)), 1..=6)
        .map(move |idxs| idxs.into_iter().map(|i| chars[i]).collect::<String>())
}

#[tear_pbt::test(runs = 200)]
fn token_path_json_pointer_roundtrip() {
    let segs_gen = (r#gen::vec(valid_segment_gen(), 1..=4), r#gen::bool());

    property(segs_gen, |cx, (mut segments, with_root)| {
        if with_root {
            segments.push("$root".to_owned());
        }
        cx.collect(if with_root { "with-$root" } else { "standard" });

        let raw = segments.join(".");
        let path = TokenPath::parse(&raw).expect("generated segments must form a valid TokenPath");
        let ptr = path.to_json_pointer();
        let roundtripped = TokenPath::from_json_pointer(&ptr)
            .expect("JSON pointer from valid TokenPath must parse back");

        prop_assert_eq!(roundtripped, path);
        prop_assert_eq!(path.is_root_token(), with_root);
    })
    .check();
}

#[tear_pbt::test(runs = 200)]
fn color_srgb_oklch_roundtrip_and_hex_format() {
    let rgb_alpha = (
        r#gen::u16_range(0..=1000),
        r#gen::u16_range(0..=1000),
        r#gen::u16_range(0..=1000),
        r#gen::u16_range(0..=1000),
    );

    property(rgb_alpha, |_cx, (r_milli, g_milli, b_milli, a_milli)| {
        let r = f64::from(r_milli) / 1000.0;
        let g = f64::from(g_milli) / 1000.0;
        let b = f64::from(b_milli) / 1000.0;
        let alpha = f64::from(a_milli) / 1000.0;

        let color = ColorValue {
            color_space: ColorSpace::Srgb,
            components: [
                ColorComponent::Number(r),
                ColorComponent::Number(g),
                ColorComponent::Number(b),
            ],
            alpha,
            hex: None,
        };

        prop_assert!(color.validate().is_ok());

        let hex = color.to_hex().expect("valid sRGB converts to hex");
        prop_assert_eq!(hex.len(), 7);
        prop_assert!(hex.starts_with('#'));
        prop_assert!(hex[1..].bytes().all(|ch| ch.is_ascii_hexdigit()));

        let oklch = color.to_oklch().expect("valid sRGB converts to OKLCH");
        prop_assert!(oklch[0].is_finite() && (-1e-6..=1.0 + 1e-6).contains(&oklch[0]));
        prop_assert!(oklch[1].is_finite() && oklch[1] >= 0.0);
        prop_assert!(oklch[2].is_finite() && (0.0..360.0).contains(&oklch[2]));

        let back = ColorValue {
            color_space: ColorSpace::Oklch,
            components: [
                ColorComponent::Number(oklch[0]),
                ColorComponent::Number(oklch[1]),
                ColorComponent::Number(oklch[2]),
            ],
            alpha,
            hex: None,
        }
        .to_srgb()
        .expect("valid OKLCH converts back to sRGB");

        for (orig, got) in [(r, back[0]), (g, back[1]), (b, back[2])] {
            prop_assert!(
                (orig - got).abs() < 1e-4,
                "sRGB -> OKLCH -> sRGB drift: orig={orig}, got={got}"
            );
        }
    })
    .check();
}

#[tear_pbt::test(runs = 200)]
fn color_hsl_and_hwb_stay_within_srgb_gamut() {
    let params = (
        r#gen::bool(),
        r#gen::i32_range(-360..=720),
        r#gen::u16_range(0..=100),
        r#gen::u16_range(0..=100),
    );

    property(params, |cx, (is_hsl, hue, c1, c2)| {
        let space = if is_hsl {
            cx.collect("hsl");
            ColorSpace::Hsl
        } else {
            cx.collect("hwb");
            ColorSpace::Hwb
        };

        let color = ColorValue {
            color_space: space,
            components: [
                ColorComponent::Number(f64::from(hue)),
                ColorComponent::Number(f64::from(c1)),
                ColorComponent::Number(f64::from(c2)),
            ],
            alpha: 1.0,
            hex: None,
        };

        let srgb = color.to_srgb().expect("HSL/HWB must convert to sRGB");
        for ch in srgb {
            prop_assert!(
                ch.is_finite() && (-1e-9..=1.0 + 1e-9).contains(&ch),
                "out-of-gamut sRGB channel {ch} for {space:?}({hue}, {c1}, {c2})"
            );
        }
    })
    .check();
}

const NODE_NAMES: [&str; 6] = ["t.a", "t.b", "t.c", "t.d", "t.e", "t.f"];

/// Action applied to a `TokenGraph` during random insertion/overwrite sequences.
#[derive(Clone, Debug)]
enum GraphOp {
    Concrete {
        node: usize,
        val: i64,
    },
    Alias {
        node: usize,
        target: usize,
    },
    Composite {
        node: usize,
        target1: usize,
        target2: usize,
    },
}

fn graph_op_gen() -> Gen<GraphOp> {
    let idx = || r#gen::usize_range(0..=(NODE_NAMES.len() - 1));
    r#gen::one_of(vec![
        r#gen::tuple((idx(), r#gen::i64_range(0..=10)))
            .map(|(node, val)| GraphOp::Concrete { node, val }),
        r#gen::tuple((idx(), idx())).map(|(node, target)| GraphOp::Alias { node, target }),
        r#gen::tuple((idx(), idx(), idx())).map(|(node, target1, target2)| GraphOp::Composite {
            node,
            target1,
            target2,
        }),
    ])
}

#[tear_pbt::test(runs = 200)]
fn token_graph_bidirectional_edge_symmetry_and_closure() {
    property(r#gen::vec(graph_op_gen(), 1..=20), |_cx, ops| {
        let mut graph = TokenGraph::new();

        for op in ops {
            let (node_idx, value) = match op {
                GraphOp::Concrete { node, val } => (node, TokenValue::Raw(json!(val))),
                GraphOp::Alias { node, target } => (
                    node,
                    TokenValue::Alias(TokenPath::parse(NODE_NAMES[target]).unwrap()),
                ),
                GraphOp::Composite {
                    node,
                    target1,
                    target2,
                } => (
                    node,
                    TokenValue::Raw(json!({
                        "first": format!("{{{}}}", NODE_NAMES[target1]),
                        "second": format!("{{{}}}", NODE_NAMES[target2]),
                    })),
                ),
            };

            graph.insert(TokenNode {
                path: TokenPath::parse(NODE_NAMES[node_idx]).unwrap(),
                token_type: Some(TokenType::Number),
                custom_type: None,
                value,
                description: None,
                deprecated: None,
                extensions: BTreeMap::new(),
                source: None,
                span: None,
            });

            // Check bidirectional invariant after EVERY mutation (including overwrites!).
            for name in NODE_NAMES {
                let p = TokenPath::parse(name).unwrap();
                if let Some(deps) = graph.dependencies_of(&p) {
                    for dep in deps {
                        let rev = graph.dependents_of(dep);
                        prop_assert!(
                            rev.is_some_and(|set| set.contains(&p)),
                            "missing reverse edge {dep} -> {p}"
                        );
                    }
                }
                if let Some(revs) = graph.dependents_of(&p) {
                    for rev in revs {
                        let fwd = graph.dependencies_of(rev);
                        prop_assert!(
                            fwd.is_some_and(|set| set.contains(&p)),
                            "stale reverse edge {p} <- {rev} after overwrite"
                        );
                    }
                }
            }
        }

        // Verify transitive_dependents matches independent BFS for every node.
        for name in NODE_NAMES {
            let root = TokenPath::parse(name).unwrap();
            let got = graph.transitive_dependents(&root);

            let mut expected = BTreeSet::new();
            let mut queue = VecDeque::from([root.clone()]);
            while let Some(curr) = queue.pop_front() {
                for (candidate, _) in graph.iter() {
                    if graph
                        .dependencies_of(candidate)
                        .is_some_and(|deps| deps.contains(&curr))
                        && expected.insert(candidate.clone())
                    {
                        queue.push_back(candidate.clone());
                    }
                }
            }

            prop_assert_eq!(got, expected);
        }
    })
    .check();
}

/// Small 2-level token document generator for testing DTCG deep-merge laws.
fn small_doc_gen() -> Gen<Value> {
    let keys = ["a", "b", "c"];
    let entry = r#gen::tuple((
        r#gen::usize_range(0..=2),
        r#gen::bool(),
        r#gen::usize_range(0..=2),
        r#gen::i64_range(0..=5),
    ));

    r#gen::vec(entry, 0..=6).map(move |entries| {
        let mut root = Map::new();
        for (top_i, is_token, sub_i, val) in entries {
            let top_key = keys[top_i].to_owned();
            if is_token {
                root.insert(top_key, json!({ "$type": "number", "$value": val }));
            } else {
                let sub_key = keys[sub_i].to_owned();
                let group = root
                    .entry(top_key)
                    .or_insert_with(|| Value::Object(Map::new()));
                if let Some(map) = group.as_object_mut()
                    && !map.contains_key("$value")
                {
                    map.insert(sub_key, json!({ "$type": "number", "$value": val }));
                }
            }
        }
        Value::Object(root)
    })
}

#[tear_pbt::test(runs = 200)]
fn merge_token_documents_satisfies_identity_idempotence_and_atomicity() {
    property(
        (small_doc_gen(), small_doc_gen()),
        |_cx, (base, overlay)| {
            // Right identity: merge(base, {}) == base
            let mut with_empty = base.clone();
            merge_token_documents(&mut with_empty, &json!({}));
            prop_assert_eq!(with_empty, base.clone());

            // Idempotence: merge(base, base) == base
            let mut self_merged = base.clone();
            merge_token_documents(&mut self_merged, &base);
            prop_assert_eq!(self_merged, base.clone());

            // Overlay precedence & atomicity: every top-level token in `overlay` appears verbatim.
            let mut merged = base.clone();
            merge_token_documents(&mut merged, &overlay);
            if let Some(over_map) = overlay.as_object() {
                for (k, v) in over_map {
                    if v.as_object().is_some_and(|m| m.contains_key("$value")) {
                        prop_assert_eq!(&merged[k], v);
                    }
                }
            }

            // Disjoint base keys are preserved intact.
            if let (Some(base_map), Some(over_map)) = (base.as_object(), overlay.as_object()) {
                for (k, v) in base_map {
                    if !over_map.contains_key(k) {
                        prop_assert_eq!(&merged[k], v);
                    }
                }
            }
        },
    )
    .check();
}

/// Generates arbitrary random alias graphs (including cycles, chains, and dangling targets)
/// over 5 token slots to verify resolver termination, soundness, and cycle/dangling diagnostics.
#[derive(Clone, Debug)]
enum SlotKind {
    Concrete(i64),
    Alias(usize),
    Dangling,
}

#[tear_pbt::test(runs = 250)]
fn resolve_graph_terminates_and_classifies_all_topologies() {
    let slot_gen = r#gen::one_of(vec![
        r#gen::i64_range(0..=10).map(SlotKind::Concrete),
        r#gen::usize_range(0..=4).map(SlotKind::Alias),
        r#gen::constant(SlotKind::Dangling),
    ]);

    property(r#gen::vec(slot_gen, 5..=5), |cx, slots| {
        let names = ["n0", "n1", "n2", "n3", "n4"];
        let mut graph = TokenGraph::new();

        for (i, kind) in slots.iter().enumerate() {
            let value = match kind {
                SlotKind::Concrete(v) => TokenValue::Raw(json!(v)),
                SlotKind::Alias(target) => {
                    TokenValue::Alias(TokenPath::parse(names[*target]).unwrap())
                }
                SlotKind::Dangling => TokenValue::Alias(TokenPath::parse("missing.token").unwrap()),
            };
            graph.insert(TokenNode {
                path: TokenPath::parse(names[i]).unwrap(),
                token_type: Some(TokenType::Number),
                custom_type: None,
                value,
                description: None,
                deprecated: None,
                extensions: BTreeMap::new(),
                source: None,
                span: None,
            });
        }

        let res = resolve_graph(&graph, true);

        let mut saw_cycle = false;
        let mut saw_dangling = false;
        let mut saw_resolved = false;

        // Independently trace every slot and assert resolver matches the exact outcome.
        for (i, _) in slots.iter().enumerate() {
            let path = TokenPath::parse(names[i]).unwrap();
            let mut cur = i;
            let mut seen = BTreeSet::new();
            let expected_leaf = loop {
                if !seen.insert(cur) {
                    saw_cycle = true;
                    break Err(DiagnosticCode::CircularAlias);
                }
                match slots[cur] {
                    SlotKind::Concrete(v) => {
                        saw_resolved = true;
                        break Ok(v);
                    }
                    SlotKind::Alias(next) => cur = next,
                    SlotKind::Dangling => {
                        saw_dangling = true;
                        break Err(DiagnosticCode::UnresolvedAlias);
                    }
                }
            };

            match expected_leaf {
                Ok(expected_val) => {
                    let resolved = res.tokens.get(&path);
                    prop_assert!(
                        resolved.is_some(),
                        "expected '{path}' to resolve to {expected_val}"
                    );
                    prop_assert_eq!(resolved.unwrap().value.as_i64(), Some(expected_val));
                }
                Err(expected_code) => {
                    prop_assert!(!res.tokens.contains_key(&path));
                    let has_diag = res.diagnostics.iter().any(|d| {
                        d.code == expected_code && d.token_path.as_deref() == Some(path.as_str())
                    });
                    prop_assert!(
                        has_diag,
                        "missing {expected_code:?} diagnostic for '{path}': {:?}",
                        res.diagnostics
                    );
                }
            }
        }

        if saw_cycle {
            cx.collect("has-cycle");
        }
        if saw_dangling {
            cx.collect("has-dangling");
        }
        if saw_resolved {
            cx.collect("has-resolved");
        }
    })
    // Pinned minimal counterexample found by Tear on first run: transitive dangling alias `n2 -> n3 -> missing`.
    .example(vec![
        SlotKind::Concrete(0),
        SlotKind::Concrete(0),
        SlotKind::Alias(3),
        SlotKind::Dangling,
        SlotKind::Concrete(0),
    ])
    .check();
}
