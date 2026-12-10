//! Phase 3 ecosystem & watch-engine tests (including Tear `tear-pbt` properties):
//! - `WatchEngine` deterministic state-machine properties over arbitrary file-edit sequences
//! - `kento-wasm` zero-I/O JSON API verification (resolve, diff, format, CSS, TS, WCAG contrast)
//! - `kento-mcp` JSON-RPC 2.0 server lifecycle, tool invocation, and protocol fuzzing

use kento_compiler::WatchEngine;
use kento_mcp::{MCP_PROTOCOL_VERSION, McpServer};
use kento_wasm::{
    check_color_contrast_json, compile_css_json, compile_typescript_json, diff_documents_json,
    format_document_json, parse_and_resolve_json,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use tear_pbt::prelude::*;

fn example_manifest() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("examples/basic/kento.toml")
}

/// Generates a random filesystem snapshot over 4 watched paths with small hash values
/// so no-ops, modifications, additions, and removals all occur frequently.
fn fs_snapshot_gen() -> Gen<BTreeMap<PathBuf, u64>> {
    let file_state = r#gen::one_of(vec![
        r#gen::constant(None),
        r#gen::u64_range(1..=4).map(Some),
    ]);
    r#gen::vec(file_state, 4..=4).map(|states| {
        let names = ["kento.toml", "a.json", "b.json", "c.json"];
        let mut map = BTreeMap::new();
        for (i, st) in states.into_iter().enumerate() {
            if let Some(hash) = st {
                map.insert(PathBuf::from(names[i]), hash);
            }
        }
        map
    })
}

#[tear_pbt::test(runs = 200)]
fn watch_engine_state_machine_invariants() {
    property(r#gen::vec(fs_snapshot_gen(), 2..=12), |cx, snapshots| {
        let mut engine = WatchEngine::new();
        let mut prev: Option<BTreeMap<PathBuf, u64>> = None;
        let mut expected_rebuilds = 0u64;

        for snap in snapshots {
            let diff = engine.step(snap.clone());

            match &prev {
                None => {
                    // Initial poll always records all present files and triggers rebuild #1.
                    expected_rebuilds = 1;
                    prop_assert_eq!(engine.rebuild_count(), expected_rebuilds);
                    let expected_added: Vec<PathBuf> = snap.keys().cloned().collect();
                    prop_assert_eq!(diff.added, expected_added);
                    prop_assert!(diff.modified.is_empty());
                    prop_assert!(diff.removed.is_empty());
                }
                Some(old) => {
                    let unchanged = *old == snap;
                    if unchanged {
                        cx.collect("noop-poll");
                        prop_assert!(!diff.has_changes());
                        prop_assert_eq!(engine.rebuild_count(), expected_rebuilds);
                    } else {
                        cx.collect("changed-poll");
                        expected_rebuilds += 1;
                        prop_assert!(diff.has_changes());
                        prop_assert_eq!(engine.rebuild_count(), expected_rebuilds);

                        // Verify exact partition of added / modified / removed paths.
                        let added_set: BTreeSet<&PathBuf> = diff.added.iter().collect();
                        let mod_set: BTreeSet<&PathBuf> = diff.modified.iter().collect();
                        let rem_set: BTreeSet<&PathBuf> = diff.removed.iter().collect();
                        for (k, v) in &snap {
                            match old.get(k) {
                                None => prop_assert!(added_set.contains(k)),
                                Some(ov) if ov != v => prop_assert!(mod_set.contains(k)),
                                Some(_) => prop_assert!(
                                    !added_set.contains(k)
                                        && !mod_set.contains(k)
                                        && !rem_set.contains(k)
                                ),
                            }
                        }
                        for k in old.keys() {
                            if !snap.contains_key(k) {
                                prop_assert!(rem_set.contains(k));
                            }
                        }
                    }
                }
            }

            prev = Some(snap);
        }
    })
    .check();
}

#[test]
fn wasm_portable_api_resolves_compiles_diffs_formats_and_checks_contrast() {
    let v1 = r##"{
        "color": {
            "$type": "color",
            "brand": {
                "$value": { "colorSpace": "srgb", "components": [0.145, 0.388, 0.922], "hex": "#2563EB" }
            },
            "cta": {
                "$value": "{color.brand}"
            }
        }
    }"##;
    let v2 = r##"{
        "color": {
            "$type": "color",
            "cta": {
                "$value": { "colorSpace": "srgb", "components": [0.145, 0.388, 0.922], "hex": "#2563EB" }
            }
        }
    }"##;

    let resolved: Value = serde_json::from_str(&parse_and_resolve_json(v1, true)).unwrap();
    assert_eq!(resolved["ok"], true);
    assert_eq!(resolved["tokens"]["color.cta"]["value"]["hex"], "#2563EB");

    let css: Value = serde_json::from_str(&compile_css_json(v1, true)).unwrap();
    assert_eq!(css["ok"], true);
    assert!(
        css["output"]
            .as_str()
            .unwrap()
            .contains("--color-cta: var(--color-brand);")
    );

    let ts: Value = serde_json::from_str(&compile_typescript_json(v1)).unwrap();
    assert_eq!(ts["ok"], true);
    assert!(
        ts["output"]
            .as_str()
            .unwrap()
            .contains("\"color.cta\": \"#2563EB\"")
    );

    let diff: Value = serde_json::from_str(&diff_documents_json(v1, v2)).unwrap();
    assert_eq!(diff["suggested_bump"], "major");
    assert_eq!(diff["summary"]["removed"], 1);

    let fmt: Value = serde_json::from_str(&format_document_json(v1)).unwrap();
    assert_eq!(fmt["ok"], true);

    let fg = r#"{ "colorSpace": "srgb", "components": [1, 1, 1] }"#;
    let bg = r#"{ "colorSpace": "srgb", "components": [0.145, 0.388, 0.922] }"#;
    let contrast: Value = serde_json::from_str(&check_color_contrast_json(fg, bg)).unwrap();
    assert_eq!(contrast["ok"], true);
    assert_eq!(contrast["aa_normal"], true);
    assert!(contrast["ratio"].as_f64().unwrap() > 4.5);
}

#[test]
fn mcp_server_handles_full_agent_session_against_example_project() {
    let server = McpServer::new(example_manifest());

    // 1. initialize
    let init_reply: Value = serde_json::from_str(
        &server
            .handle_message(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#)
            .unwrap(),
    )
    .unwrap();
    assert_eq!(init_reply["id"], 1);
    assert_eq!(
        init_reply["result"]["protocolVersion"],
        MCP_PROTOCOL_VERSION
    );
    assert_eq!(init_reply["result"]["serverInfo"]["name"], "kento");

    // 2. notifications/initialized -> no reply
    assert!(
        server
            .handle_message(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#)
            .is_none()
    );

    // 3. tools/list
    let tools_reply: Value = serde_json::from_str(
        &server
            .handle_message(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#)
            .unwrap(),
    )
    .unwrap();
    let tools = tools_reply["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 5);

    // 4. inspect_token in dark theme
    let inspect_req = json!({
        "jsonrpc": "2.0",
        "id": 3,
        "method": "tools/call",
        "params": {
            "name": "inspect_token",
            "arguments": {
                "path": "color.button.primary.background",
                "context": { "theme": "dark" }
            }
        }
    });
    let inspect_reply: Value =
        serde_json::from_str(&server.handle_message(&inspect_req.to_string()).unwrap()).unwrap();
    assert_eq!(inspect_reply["result"]["isError"], false);
    let inspect_payload: Value = serde_json::from_str(
        inspect_reply["result"]["content"][0]["text"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(inspect_payload["activeContexts"]["theme"], "dark");
    assert_eq!(inspect_payload["token"]["value"]["colorSpace"], "oklch");

    // 5. search_tokens by semantic description ("CTA")
    let search_req = json!({
        "jsonrpc": "2.0",
        "id": 4,
        "method": "tools/call",
        "params": {
            "name": "search_tokens",
            "arguments": { "query": "CTA" }
        }
    });
    let search_reply: Value =
        serde_json::from_str(&server.handle_message(&search_req.to_string()).unwrap()).unwrap();
    let search_payload: Value = serde_json::from_str(
        search_reply["result"]["content"][0]["text"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(search_payload["count"], 2);

    // 6. check_contrast on primary button foreground vs background
    let contrast_req = json!({
        "jsonrpc": "2.0",
        "id": 5,
        "method": "tools/call",
        "params": {
            "name": "check_contrast",
            "arguments": {
                "foreground": "color.button.primary.foreground",
                "background": "color.button.primary.background"
            }
        }
    });
    let contrast_reply: Value =
        serde_json::from_str(&server.handle_message(&contrast_req.to_string()).unwrap()).unwrap();
    let contrast_payload: Value = serde_json::from_str(
        contrast_reply["result"]["content"][0]["text"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(contrast_payload["wcag"]["aaNormal"], true);
}

#[tear_pbt::test(runs = 150)]
fn mcp_server_json_rpc_protocol_soundness() {
    let methods = [
        "initialize",
        "ping",
        "tools/list",
        "tools/call",
        "unknown/method",
        "notifications/initialized",
    ];
    let req_gen = r#gen::tuple((
        r#gen::usize_range(0..=(methods.len() - 1)),
        r#gen::bool(),
        r#gen::i64_range(1..=100),
    ));

    let server = McpServer::new(example_manifest());

    property(req_gen, |_cx, (method_idx, is_notification, id_num)| {
        let method = methods[method_idx];
        let payload = if is_notification {
            json!({ "jsonrpc": "2.0", "method": method })
        } else {
            json!({
                "jsonrpc": "2.0",
                "id": id_num,
                "method": method,
                "params": { "name": "nonexistent_tool", "arguments": {} }
            })
        };

        let reply_opt = server.handle_message(&payload.to_string());
        if is_notification {
            prop_assert!(reply_opt.is_none());
        } else {
            let reply_str = reply_opt.expect("request with id must yield JSON-RPC reply");
            let reply: Value = serde_json::from_str(&reply_str).expect("reply must be valid JSON");
            prop_assert_eq!(reply["jsonrpc"].as_str(), Some("2.0"));
            prop_assert_eq!(reply["id"].as_i64(), Some(id_num));
            if method == "unknown/method" {
                prop_assert_eq!(reply["error"]["code"].as_i64(), Some(-32601));
            }
        }
    })
    .check();
}
