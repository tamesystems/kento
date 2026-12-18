//! Tests and Tear (`tear-pbt`) properties for Tailwind CSS v4, `SwiftUI`, Jetpack Compose,
//! static HTML token catalog (`kento docs`), and `kento-lsp` Language Server.

use kento_color::{ColorComponent, ColorSpace, ColorValue};
use kento_compiler::docs::{html_escape, render_html_catalog};
use kento_compiler::kotlin::kotlin_color;
use kento_compiler::swift::swift_color;
use kento_compiler::tailwind::to_tailwind_var;
use kento_compiler::{KotlinGenerator, SwiftGenerator, TailwindGenerator, check_project};
use kento_core::{Config, TargetConfig, TokenPath, TokenType};
use kento_lsp::LspServer;
use kento_plugin::{GenerateContext, Generator};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use tear_pbt::prelude::*;

fn example_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("examples/basic")
}

#[tear_pbt::test(runs = 200)]
fn tailwind_var_never_contains_dots_or_double_color_prefix() {
    let segs = ["blue", "600", "brand", "primary", "surface"];
    let input = r#gen::tuple((
        r#gen::bool(),
        r#gen::usize_range(0..=(segs.len() - 1)),
        r#gen::usize_range(0..=(segs.len() - 1)),
        r#gen::bool(),
    ));

    property(input, |_cx, (has_color_prefix, i1, i2, with_root)| {
        let mut parts = Vec::new();
        if has_color_prefix {
            parts.push("color");
        }
        parts.push(segs[i1]);
        parts.push(segs[i2]);
        if with_root {
            parts.push("$root");
        }
        let path = TokenPath::parse(parts.join(".")).unwrap();
        let var = to_tailwind_var(&path, Some(TokenType::Color));

        prop_assert!(var.starts_with("--color-"), "got {var}");
        prop_assert!(!var.starts_with("--color-color-"), "double prefix in {var}");
        prop_assert!(!var.contains('.'), "dot in CSS var {var}");
        prop_assert!(!var.contains("$root"), "$root leaked into {var}");
    })
    .check();
}

#[tear_pbt::test(runs = 200)]
fn swift_and_kotlin_colors_are_always_well_formed() {
    let input = r#gen::tuple((
        r#gen::u16_range(0..=1000),
        r#gen::u16_range(0..=1000),
        r#gen::u16_range(0..=1000),
        r#gen::u16_range(0..=1000),
    ));

    property(input, |_cx, (r, g, b, a)| {
        let color = ColorValue {
            color_space: ColorSpace::Srgb,
            components: [
                ColorComponent::Number(f64::from(r) / 1000.0),
                ColorComponent::Number(f64::from(g) / 1000.0),
                ColorComponent::Number(f64::from(b) / 1000.0),
            ],
            alpha: f64::from(a) / 1000.0,
            hex: None,
        };

        let swift = swift_color(&color);
        prop_assert!(swift.starts_with("Color(.sRGB, red: ") && swift.ends_with(')'));

        let kt = kotlin_color(&color);
        prop_assert!(kt.starts_with("Color(0x") && kt.ends_with(')'));
        let hex_part = &kt["Color(0x".len()..kt.len() - 1];
        prop_assert_eq!(
            hex_part.len(),
            8,
            "Compose ARGB literal must be 8 hex digits: {kt}"
        );
        prop_assert!(hex_part.bytes().all(|ch| ch.is_ascii_hexdigit()));
    })
    .check();
}

#[tear_pbt::test(runs = 200)]
fn html_escape_eliminates_raw_markup_delimiters() {
    let alphabet = ['a', 'b', '<', '>', '&', '"', '\'', ' ', '/'];
    let gen_str = r#gen::vec(r#gen::usize_range(0..=(alphabet.len() - 1)), 0..=24)
        .map(move |idxs| idxs.into_iter().map(|i| alphabet[i]).collect::<String>());

    property(gen_str, |_cx, raw| {
        let escaped = html_escape(&raw);
        prop_assert!(!escaped.contains('<'));
        prop_assert!(!escaped.contains('>'));
        prop_assert!(!escaped.contains('"'));
        prop_assert!(!escaped.contains('\''));
    })
    .check();
}

#[test]
fn generates_tailwind_swift_kotlin_and_html_docs_from_example_project() {
    let dir = example_dir();
    let config = Config::load(&dir.join("kento.toml")).unwrap();
    let check = check_project(&config, &dir, &BTreeMap::new()).unwrap();
    assert_eq!(check.error_count(), 0, "{:?}", check.diagnostics);

    // 1. Tailwind CSS v4
    let tw_target = TargetConfig {
        plugin: "tailwind".to_owned(),
        output: PathBuf::from("tokens.tailwind.css"),
        preserve_references: true,
        ..TargetConfig::default()
    };
    let tw_files = TailwindGenerator
        .generate(&GenerateContext {
            graph: &check.graph,
            resolved: &check.resolved,
            target: &tw_target,
        })
        .unwrap();
    let tw = &tw_files[0].contents;
    assert!(tw.contains("@theme {"));
    assert!(tw.contains("--color-blue: #2563EB;"));
    assert!(tw.contains("--color-button-primary-background: var(--color-blue);"));
    assert!(tw.contains("--font-sans: Inter, system-ui, sans-serif;"));
    assert!(tw.contains("--shadow-card:"));

    // 2. SwiftUI
    let sw_target = TargetConfig {
        plugin: "swift".to_owned(),
        output: PathBuf::from("KentoTokens.swift"),
        ..TargetConfig::default()
    };
    let sw_files = SwiftGenerator
        .generate(&GenerateContext {
            graph: &check.graph,
            resolved: &check.resolved,
            target: &sw_target,
        })
        .unwrap();
    let sw = &sw_files[0].contents;
    assert!(sw.contains("import SwiftUI"));
    assert!(sw.contains("public enum KentoTokens"));
    assert!(sw.contains("public static let colorBlue: Color = Color(.sRGB,"));
    assert!(sw.contains("public static let spacingMd: CGFloat = 16.0"));
    assert!(sw.contains("public static let fontWeightMedium: Font.Weight = .medium"));
    assert!(sw.contains("public static let typographyLabel: KentoTypography ="));

    // 3. Kotlin / Jetpack Compose
    let kt_target = TargetConfig {
        plugin: "kotlin".to_owned(),
        output: PathBuf::from("KentoTokens.kt"),
        ..TargetConfig::default()
    };
    let kt_files = KotlinGenerator
        .generate(&GenerateContext {
            graph: &check.graph,
            resolved: &check.resolved,
            target: &kt_target,
        })
        .unwrap();
    let kt = &kt_files[0].contents;
    assert!(kt.contains("import androidx.compose.ui.graphics.Color"));
    assert!(kt.contains("object KentoTokens"));
    assert!(kt.contains("val colorBlue: Color = Color(0xFF2563EB)"));
    assert!(kt.contains("val spacingMd: Dp = 16.dp"));
    assert!(kt.contains("val motionDurationFast: Long = 150L"));
    assert!(kt.contains("val typographyLabel: KentoTypography ="));

    // 4. Static HTML Catalog (`kento docs`)
    let html = render_html_catalog(
        &config.project.name,
        &check.graph,
        &check.resolved,
        &check.active_contexts,
    );
    assert!(html.contains("<!doctype html>"));
    assert!(html.contains("acme-design-system"));
    assert!(html.contains("color.button.primary.background"));
    assert!(html.contains("Toggle Dark UI"));
}

#[test]
#[allow(clippy::too_many_lines)]
fn lsp_server_publishes_diagnostics_completions_hover_and_definition() {
    let mut server = LspServer::new(None);
    let uri = "file:///workspace/tokens.json";

    // 1. Initialize
    let init_replies = server.handle_message(
        &json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} }).to_string(),
    );
    assert_eq!(init_replies.len(), 1);
    let init_val: Value = serde_json::from_str(&init_replies[0]).unwrap();
    assert_eq!(init_val["result"]["serverInfo"]["name"], "kento-lsp");
    assert_eq!(init_val["result"]["capabilities"]["hoverProvider"], true);

    // 2. didOpen with a broken alias -> emits publishDiagnostics with K101
    let broken_doc = r#"{
  "color": {
    "$type": "color",
    "broken": { "$value": "{color.missing}" }
  }
}"#;
    let open_replies = server.handle_message(
        &json!({
            "jsonrpc": "2.0",
            "method": "textDocument/didOpen",
            "params": { "textDocument": { "uri": uri, "text": broken_doc } }
        })
        .to_string(),
    );
    assert_eq!(open_replies.len(), 1);
    let diag_notif: Value = serde_json::from_str(&open_replies[0]).unwrap();
    assert_eq!(diag_notif["method"], "textDocument/publishDiagnostics");
    let diags = diag_notif["params"]["diagnostics"].as_array().unwrap();
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0]["code"], "K101");

    // 3. didChange fixing the document -> 0 diagnostics
    let valid_doc = r##"{
  "color": {
    "$type": "color",
    "brand": {
      "$description": "Primary brand blue",
      "$value": { "colorSpace": "srgb", "components": [0.145, 0.388, 0.922], "hex": "#2563EB" }
    },
    "cta": {
      "$value": "{color.brand}"
    }
  }
}"##;
    let change_replies = server.handle_message(
        &json!({
            "jsonrpc": "2.0",
            "method": "textDocument/didChange",
            "params": {
                "textDocument": { "uri": uri },
                "contentChanges": [{ "text": valid_doc }]
            }
        })
        .to_string(),
    );
    let fixed_notif: Value = serde_json::from_str(&change_replies[0]).unwrap();
    assert_eq!(
        fixed_notif["params"]["diagnostics"]
            .as_array()
            .unwrap()
            .len(),
        0
    );

    // 4. Completion inside `{color.brand}` (line 8, right after `{color.`)
    let comp_replies = server.handle_message(
        &json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "textDocument/completion",
            "params": {
                "textDocument": { "uri": uri },
                "position": { "line": 8, "character": 23 }
            }
        })
        .to_string(),
    );
    let comp_val: Value = serde_json::from_str(&comp_replies[0]).unwrap();
    let items = comp_val["result"]["items"].as_array().unwrap();
    assert!(items.iter().any(|i| i["label"] == "color.brand"));

    // 5. Hover over `{color.brand}` (line 8, character 24)
    let hover_replies = server.handle_message(
        &json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "textDocument/hover",
            "params": {
                "textDocument": { "uri": uri },
                "position": { "line": 8, "character": 24 }
            }
        })
        .to_string(),
    );
    let hover_val: Value = serde_json::from_str(&hover_replies[0]).unwrap();
    let md = hover_val["result"]["contents"]["value"].as_str().unwrap();
    assert!(md.contains("color.brand"));
    assert!(md.contains("Primary brand blue"));

    // 6. Go-to-definition on `{color.brand}` -> jumps to line 3 (`"brand":`)
    let def_replies = server.handle_message(
        &json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "textDocument/definition",
            "params": {
                "textDocument": { "uri": uri },
                "position": { "line": 8, "character": 24 }
            }
        })
        .to_string(),
    );
    let def_val: Value = serde_json::from_str(&def_replies[0]).unwrap();
    assert_eq!(def_val["result"]["uri"], uri);
    assert_eq!(def_val["result"]["range"]["start"]["line"], 3);
}

#[tear_pbt::test(runs = 150)]
fn lsp_server_never_panics_and_preserves_request_ids() {
    let methods = [
        "initialize",
        "initialized",
        "textDocument/completion",
        "textDocument/hover",
        "textDocument/definition",
        "unknown/rpc",
        "shutdown",
    ];
    let gen_req = r#gen::tuple((
        r#gen::usize_range(0..=(methods.len() - 1)),
        r#gen::i64_range(1..=999),
    ));

    property(gen_req, |_cx, (m_idx, id_num)| {
        let mut server = LspServer::new(None);
        let method = methods[m_idx];
        let payload = json!({
            "jsonrpc": "2.0",
            "id": id_num,
            "method": method,
            "params": {
                "textDocument": { "uri": "file:///test.json" },
                "position": { "line": 0, "character": 0 }
            }
        });
        let replies = server.handle_message(&payload.to_string());
        if method == "initialized" {
            prop_assert!(replies.is_empty());
        } else {
            prop_assert_eq!(replies.len(), 1);
            let parsed: Value = serde_json::from_str(&replies[0]).expect("valid JSON-RPC");
            prop_assert_eq!(parsed["id"].as_i64(), Some(id_num));
        }
    })
    .check();
}

#[test]
fn docs_catalog_renders_animated_motion_and_semantic_number_previews() {
    let dir = std::env::temp_dir().join(format!("kento-docs-motion-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("kento.toml"),
        r#"[project]
name = "motion-preview-test"
sources = ["tokens.json"]
"#,
    )
    .unwrap();
    std::fs::write(
        dir.join("tokens.json"),
        r#"{
  "animation": {
    "duration": {
      "$type": "duration",
      "fast": { "$value": { "value": 150, "unit": "ms" } },
      "slow": { "$value": { "value": 500, "unit": "ms" } }
    },
    "easing": {
      "$type": "cubicBezier",
      "easeIn": { "$value": [0.4, 0, 1, 1] }
    },
    "enter": {
      "$type": "transition",
      "$value": {
        "duration": { "value": 250, "unit": "ms" },
        "delay": { "value": 50, "unit": "ms" },
        "timingFunction": [0, 0, 0.2, 1]
      }
    }
  },
  "font": {
    "lineHeight": {
      "$type": "number",
      "body": { "$value": 1.5 }
    }
  },
  "opacity": {
    "$type": "number",
    "disabled": { "$value": 0.4 }
  },
  "zIndex": {
    "$type": "number",
    "dialog": { "$value": 1050 }
  },
  "scale": {
    "$type": "number",
    "golden": { "$value": 1.618 }
  }
}"#,
    )
    .unwrap();

    let config = Config::load(&dir.join("kento.toml")).unwrap();
    let check = check_project(&config, &dir, &BTreeMap::new()).unwrap();
    assert_eq!(check.error_count(), 0);

    let html = render_html_catalog(
        &config.project.name,
        &check.graph,
        &check.resolved,
        &check.active_contexts,
    );

    // Animated motion previews in rows + interactive Inspector replay stage
    assert!(html.contains("class=\"motion-inline\""));
    assert!(html.contains("--motion-dur:150ms"));
    assert!(html.contains("class=\"bezier-inline\""));
    assert!(html.contains("--motion-ease:cubic-bezier(0.4, 0, 1, 1)"));
    // The inspector stage is drawn by the generator too, with its timing as custom properties.
    assert!(html.contains(
        "id=\"insp-motion-stage\" data-motion-kind=\"duration\" \
         style=\"--motion-dur:150ms;--motion-delay:0ms;--motion-ease:linear\""
    ));
    assert!(html.contains(
        "id=\"insp-motion-stage\" data-motion-kind=\"cubicBezier\" \
         style=\"--motion-dur:700ms;--motion-delay:0ms;--motion-ease:cubic-bezier(0.4, 0, 1, 1)\""
    ));
    assert!(!html.contains("\"durationMs\""));
    assert!(!html.contains("\"timingFunction\""));
    assert!(html.contains("insp-motion-replay"));
    assert!(html.contains("Linear reference"));

    // Semantic number previews (no mystery dot fallback)
    assert!(html.contains("class=\"lh-preview\""));
    assert!(html.contains("<p style=\"line-height:1.5\">"));
    assert!(html.contains("40% opacity (0.4)"));
    assert!(html.contains("class=\"z-preview\""));
    assert!(html.contains("z-index: 1050 · 1 of 1 from the top"));
    // The page script is told which preview to show, not how to draw one.
    assert!(!html.contains("\"numberKind\""));
    assert!(html.contains("class=\"num-pill\""));
    assert!(!html.contains("<span class=\"badge\">·</span>"));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn docs_catalog_never_lets_token_values_add_style_declarations() {
    let dir = std::env::temp_dir().join(format!("kento-docs-inject-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("kento.toml"),
        r#"[project]
name = "style-injection-test"
sources = ["tokens.json"]
"#,
    )
    .unwrap();
    // Both tokens are valid DTCG: a font family name is an arbitrary string.
    std::fs::write(
        dir.join("tokens.json"),
        r#"{
  "font": {
    "evil": {
      "$type": "fontFamily",
      "$value": "x;position:fixed;inset:0;background:red"
    }
  },
  "type": {
    "evil": {
      "$type": "typography",
      "$value": {
        "fontFamily": ["y;color:red", "sans-serif"],
        "fontSize": { "value": 16, "unit": "px" },
        "fontWeight": 400,
        "letterSpacing": { "value": 0, "unit": "px" },
        "lineHeight": 1.2
      }
    }
  }
}"#,
    )
    .unwrap();

    let config = Config::load(&dir.join("kento.toml")).unwrap();
    let check = check_project(&config, &dir, &BTreeMap::new()).unwrap();
    assert_eq!(check.error_count(), 0);

    let html = render_html_catalog(
        &config.project.name,
        &check.graph,
        &check.resolved,
        &check.active_contexts,
    );

    // The names are written as quoted CSS strings, so `;` cannot end the declaration.
    assert!(!html.contains("font-family:x;position:fixed"));
    assert!(!html.contains("font-family:y;color:red"));
    assert!(html.contains(
        "style=\"font-family:&quot;x;position:fixed;inset:0;background:red&quot;;font-size:15px\""
    ));
    assert!(html.contains("font-family:&quot;y;color:red&quot;, sans-serif;font-weight:400"));
    // The inspector preview carries the same quoted form.
    assert!(html.contains(
        "style=\"font-family:&quot;x;position:fixed;inset:0;background:red&quot;;font-size:20px\""
    ));

    let _ = std::fs::remove_dir_all(&dir);
}
