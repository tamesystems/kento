//! Regression and Tear property tests for DTCG parser and resolver edge cases.

use kento_core::{Diagnostic, DiagnosticCode, TokenGraph, TokenNode, TokenPath, TokenValue};
use kento_parser::{merge_token_documents_checked, parse_str, parse_value_into};
use kento_resolver::{resolve_document_in_memory, resolve_graph};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::path::Path;
use tear_pbt::prelude::*;

fn token_path(name: &str) -> TokenPath {
    TokenPath::parse(name).unwrap()
}

fn has_code(diagnostics: &[Diagnostic], code: &DiagnosticCode) -> bool {
    diagnostics
        .iter()
        .any(|diagnostic| &diagnostic.code == code)
}

#[test]
fn resolves_json_pointers_in_composites_and_tracks_each_hop() {
    let source = Path::new("composites.tokens.json");
    let color = json!({"colorSpace": "srgb", "components": [0, 0.25, 1]});
    let width = json!({"value": 2, "unit": "px"});
    let duration = json!({"value": 200, "unit": "ms"});
    let document = json!({
        "colors": {
            "$type": "color",
            "blue/bright": {"$value": color},
            "active": {"$value": {"$ref": "#/colors/blue~1bright/$value"}},
        },
        "size": {"$type": "dimension", "$value": width},
        "duration": {"$type": "duration", "$value": duration},
        "border": {"$type": "border", "$value": {
            "color": {"$ref": "#/colors/active/$value"},
            "width": {"$ref": "#/size/$value"},
            "style": "solid",
        }},
        "shadow": {"$type": "shadow", "$value": {
            "color": {"$ref": "#/border/$value/color"},
            "offsetX": width,
            "offsetY": {"$ref": "#/shadow/$value/offsetX"},
            "blur": width,
            "spread": width,
        }},
        "gradient": {"$type": "gradient", "$value": [
            {"color": {"$ref": "#/shadow/$value/color"}, "position": 0},
            {"color": {"$ref": "#/gradient/$value/0/color"}, "position": 1},
        ]},
        "typography": {"$type": "typography", "$value": {
            "fontFamily": "Inter",
            "fontSize": {"$ref": "#/border/$value/width"},
            "fontWeight": 400,
            "letterSpacing": width,
            "lineHeight": 1.5,
        }},
        "transition": {"$type": "transition", "$value": {
            "duration": {"$ref": "#/duration/$value"},
            "delay": {"$ref": "#/transition/$value/duration"},
            "timingFunction": [0, 0, 1, 1],
        }},
        "colorResult": {"$type": "color", "$value": {"$ref": "#/gradient/$value/1/color"}},
    });
    let parsed = parse_str(&document.to_string(), Some(source));
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);

    let resolved = resolve_graph(&parsed.graph, true);
    assert!(
        resolved.diagnostics.is_empty(),
        "{:?}",
        resolved.diagnostics
    );
    let token = |name: &str| &resolved.tokens[&token_path(name)];
    for name in [
        "border",
        "shadow",
        "typography",
        "transition",
        "gradient",
        "colorResult",
    ] {
        assert!(token(name).typed.is_some(), "{name}");
    }
    assert_eq!(token("border").value["color"], color);
    assert_eq!(token("border").value["width"], width);
    assert_eq!(token("shadow").value["offsetY"], width);
    assert_eq!(token("gradient").value[1]["color"], color);
    assert_eq!(token("typography").value["fontSize"], width);
    assert_eq!(token("transition").value["delay"], duration);
    assert_eq!(token("colorResult").source.as_deref(), Some(source));
    assert_eq!(token("colorResult").value, color);
    assert_eq!(
        token("colorResult").alias_chain,
        [
            "gradient",
            "gradient",
            "shadow",
            "border",
            "colors.active",
            "colors.blue/bright"
        ]
        .map(token_path)
    );
}

#[test]
fn composite_pointer_diagnostics_follow_the_root_token_across_sources() {
    let mut document = json!({
        "border": {"$value": {"color": {"$ref": "#/gradient/$value/0/color"}}},
        "gradient": {"$value": [{"color": {"$ref": "#/border/$value/color"}}]},
        "broken": {"$value": {"color": {"$ref": "#/gradient/$value/1/color"}}},
        "badIndex": {"$value": {"color": {"$ref": "#/gradient/$value/00/color"}}},
        "badEscape": {"$value": {"color": {"$ref": "#/gradient/$value/~2"}}},
    });
    let other_source = Path::new("other.tokens.json");
    let root_source = Path::new("root.tokens.json");
    let mut root = parse_str(r#"{"alias":{"$value":"{border}"}}"#, Some(root_source));
    parse_value_into(
        &mut document,
        Some(other_source),
        &mut root.graph,
        &mut root.diagnostics,
    );
    assert!(root.diagnostics.is_empty(), "{:?}", root.diagnostics);

    let resolved = resolve_graph(&root.graph, false);
    assert!(resolved.tokens.is_empty());
    for (name, code, source) in [
        ("alias", DiagnosticCode::CircularAlias, root_source),
        ("border", DiagnosticCode::CircularAlias, other_source),
        ("gradient", DiagnosticCode::CircularAlias, other_source),
        ("broken", DiagnosticCode::UnresolvedAlias, other_source),
        ("badIndex", DiagnosticCode::UnresolvedAlias, other_source),
        ("badEscape", DiagnosticCode::InvalidPath, other_source),
    ] {
        assert!(
            resolved.diagnostics.iter().any(|diagnostic| {
                diagnostic.code == code
                    && diagnostic.token_path.as_deref() == Some(name)
                    && diagnostic.source.as_deref() == Some(source)
            }),
            "{name}: {:?}",
            resolved.diagnostics
        );
    }
}

#[test]
fn extends_multiple_hops_with_root_inheritance_and_overrides() {
    let document = json!({
        "base/style": {
            "$type": "number",
            "$root": {"$value": 1},
            "nested": {"old": {"$value": 2}, "same": {"$value": 3}},
        },
        "middle": {
            "$extends": "#/base~1style",
            "$root": {"$value": 4},
            "nested": {"same": {"$value": 5}},
        },
        "top": {
            "$extends": "{middle}",
            "nested": {"new": {"$value": 6}},
            "alias": {"$value": {"$ref": "#/top/$root/$value"}},
        },
    });
    let parsed = parse_str(&document.to_string(), None);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);

    let resolved = resolve_graph(&parsed.graph, true);
    assert!(
        resolved.diagnostics.is_empty(),
        "{:?}",
        resolved.diagnostics
    );
    for (name, value) in [
        ("base/style.$root", 1),
        ("middle.$root", 4),
        ("top.$root", 4),
        ("top.alias", 4),
        ("top.nested.old", 2),
        ("top.nested.same", 5),
        ("top.nested.new", 6),
    ] {
        assert_eq!(resolved.tokens[&token_path(name)].value, value, "{name}");
    }
}

#[test]
fn reports_missing_targets_and_group_cycles() {
    let source = Path::new("cycles.tokens.json");
    let parsed = parse_str(
        r##"{
            "a": {"$extends": "{b}"},
            "b": {"$extends": "#/c"},
            "c": {"$extends": "{a}"},
            "self": {"$extends": "#/self"},
            "parent": {"child": {"$extends": "{parent}"}},
            "missing": {"$extends": "{absent}", "$root": {"$value": 1}}
        }"##,
        Some(source),
    );
    for path in ["a", "b", "c", "self", "parent.child"] {
        assert!(
            parsed.diagnostics.iter().any(|diagnostic| {
                diagnostic.code == DiagnosticCode::CircularExtends
                    && diagnostic.token_path.as_deref() == Some(path)
                    && diagnostic.source.as_deref() == Some(source)
            }),
            "{path}: {:?}",
            parsed.diagnostics
        );
    }
    assert!(parsed.diagnostics.iter().any(|diagnostic| {
        diagnostic.code == DiagnosticCode::InvalidExtends && diagnostic.message.contains("absent")
    }));
    assert!(parsed.graph.get(&token_path("missing.$root")).is_some());
}

fn nested_object(depth: usize) -> Value {
    (0..depth).fold(Value::Null, |child, _| {
        Value::Object(Map::from_iter([("child".to_owned(), child)]))
    })
}

#[test]
fn bounds_preparsed_json_merge_and_resolution_depth() {
    let mut document = nested_object(400);
    let mut graph = TokenGraph::new();
    let mut diagnostics = Vec::new();
    parse_value_into(&mut document, None, &mut graph, &mut diagnostics);
    assert!(has_code(&diagnostics, &DiagnosticCode::InvalidJson));

    let mut base = json!({"safe": {"$value": 1}});
    let diagnostic = merge_token_documents_checked(&mut base, &document).unwrap_err();
    assert_eq!(diagnostic.code, DiagnosticCode::InvalidJson);
    assert_eq!(base["safe"]["$value"], 1);

    let path = token_path("deep");
    graph.insert(TokenNode {
        path,
        token_type: None,
        custom_type: None,
        value: TokenValue::Raw(document),
        description: None,
        deprecated: None,
        extensions: BTreeMap::new(),
        source: None,
        span: None,
    });
    let resolved = resolve_graph(&graph, false);
    assert!(has_code(
        &resolved.diagnostics,
        &DiagnosticCode::InvalidValue
    ));
}

#[test]
fn bounds_flat_inheritance_and_reference_chains() {
    let mut tokens = Map::new();
    let mut links = Map::new();
    for index in 0..400 {
        tokens.insert(
            format!("group{index}"),
            json!({"$extends": format!("{{group{}}}", index + 1)}),
        );
        tokens.insert(
            format!("alias{index}"),
            json!({"$value": format!("{{alias{}}}", index + 1)}),
        );
        links.insert(
            format!("link{index}"),
            json!({"$ref": format!("#/links/link{}", index + 1)}),
        );
    }
    tokens.insert("group400".to_owned(), json!({"$root": {"$value": 42}}));
    tokens.insert("alias400".to_owned(), json!({"$value": 42}));
    links.insert("link400".to_owned(), json!({"last": {"$value": 42}}));

    let parsed = parse_str(&Value::Object(tokens).to_string(), None);
    assert!(has_code(
        &parsed.diagnostics,
        &DiagnosticCode::InvalidExtends
    ));
    let resolved = resolve_graph(&parsed.graph, false);
    assert!(has_code(
        &resolved.diagnostics,
        &DiagnosticCode::InvalidValue
    ));
    assert_eq!(resolved.tokens[&token_path("alias399")].value, 42);
    assert_eq!(resolved.tokens[&token_path("group399.$root")].value, 42);

    let resolver_document = json!({
        "version": "2025.10",
        "sets": {"main": {"sources": [{"$ref": "#/links/link0"}]}},
        "resolutionOrder": [{"$ref": "#/sets/main"}],
        "links": links,
    });
    let resolved = resolve_document_in_memory(
        &resolver_document.to_string(),
        &BTreeMap::new(),
        &BTreeMap::new(),
        false,
    );
    assert!(has_code(
        &resolved.diagnostics,
        &DiagnosticCode::InvalidResolver
    ));
}

#[test]
fn resolver_reports_bad_order_entries_unknown_contexts_and_malformed_json() {
    let resolver_document = json!({
        "version": "2025.10",
        "modifiers": {"theme": {"contexts": {"light": []}}},
        "resolutionOrder": [
            {"$ref": "#/sets/missing"},
            {"$ref": "#/modifiers/missing"},
            {"$ref": "#/modifiers/theme"},
            {"$ref": 7},
            {"type": "set", "sources": false},
        ],
    });
    let resolved = resolve_document_in_memory(
        &resolver_document.to_string(),
        &BTreeMap::new(),
        &BTreeMap::from([("theme".to_owned(), "ultraviolet".to_owned())]),
        false,
    );
    for name in ["#/sets/missing", "#/modifiers/missing"] {
        assert!(resolved.diagnostics.iter().any(|diagnostic| {
            diagnostic.code == DiagnosticCode::UnresolvedRef && diagnostic.message.contains(name)
        }));
    }
    assert!(has_code(
        &resolved.diagnostics,
        &DiagnosticCode::UnknownModifierContext
    ));
    assert!(has_code(
        &resolved.diagnostics,
        &DiagnosticCode::InvalidResolver
    ));
    assert!(resolved.active_contexts.is_empty());

    let malformed = resolve_document_in_memory(
        r#"{"version":"2025.10","resolutionOrder":["#,
        &BTreeMap::new(),
        &BTreeMap::new(),
        false,
    );
    assert!(has_code(
        &malformed.diagnostics,
        &DiagnosticCode::InvalidJson
    ));
}

#[test]
fn resolver_follows_internal_chains_and_rejects_cycles_and_invalid_sources() {
    let resolver_document = json!({
        "version": "2025.10",
        "sets": {
            "base": {"sources": [
                {"$ref": "#/data/link"},
                {"$ref": "#/data/a"},
                {"$ref": "#"},
                {"$ref": "#/sets/cycle"},
                {"$ref": "#/modifiers/theme"},
                {"$ref": "#/resolutionOrder/0"},
                {"$ref": "tokens.json#/missing"},
                {"$ref": "broken.json"},
                {"$ref": false},
            ]},
            "cycle": {"sources": [{"$ref": "#/sets/cycle"}]},
        },
        "modifiers": {"theme": {"contexts": {}}},
        "resolutionOrder": [{"$ref": "#/sets/base"}],
        "data": {
            "a": {"$ref": "#/data/b"},
            "b": {"$ref": "#/data/a"},
            "link": {"$ref": "#/data/tokens"},
            "tokens": {"width": {"$type": "number", "$value": 8}},
        },
    });
    let files = BTreeMap::from([
        (
            "tokens.json".to_owned(),
            r#"{"other":{"$value":9}}"#.to_owned(),
        ),
        ("broken.json".to_owned(), "{".to_owned()),
    ]);
    let resolved = resolve_document_in_memory(
        &resolver_document.to_string(),
        &files,
        &BTreeMap::new(),
        true,
    );
    assert_eq!(resolved.resolution.tokens[&token_path("width")].value, 8);
    assert_eq!(
        resolved
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code == DiagnosticCode::CircularRef)
            .count(),
        3,
    );
    assert!(has_code(
        &resolved.diagnostics,
        &DiagnosticCode::UnresolvedRef
    ));
    assert!(has_code(
        &resolved.diagnostics,
        &DiagnosticCode::InvalidResolver
    ));
    assert!(resolved.diagnostics.iter().any(|diagnostic| {
        diagnostic.code == DiagnosticCode::InvalidJson
            && diagnostic
                .source
                .as_deref()
                .and_then(Path::file_name)
                .is_some_and(|name| name == "broken.json")
    }));
}

fn arbitrary_text() -> Gen<String> {
    let unicode = r#gen::vec(r#gen::u32_range(0..=0x10_ffff), 0..=100)
        .map(|points| points.into_iter().filter_map(char::from_u32).collect());
    let syntax = r#gen::vec(r#gen::u8_range(0..=127), 0..=150)
        .map(|bytes| bytes.into_iter().map(char::from).collect());
    r#gen::one_of([unicode, syntax])
}

fn json_tree(depth: usize) -> Gen<Value> {
    let scalar = r#gen::one_of([
        r#gen::constant(Value::Null),
        r#gen::bool().map(Value::Bool),
        r#gen::i32_range(-100..=100).map(Value::from),
        arbitrary_text().map(Value::String),
        r#gen::one_of([
            r#gen::constant(json!({"$ref": "#/a/$value/color"})),
            r#gen::constant(json!({"$ref": "#/sets/fuzz"})),
            r#gen::constant(json!({"$ref": "#/data"})),
            r#gen::constant(json!({"$ref": "a.tokens.json"})),
            r#gen::constant(json!({"$ref": 1})),
        ]),
    ]);
    if depth == 0 {
        return scalar;
    }

    let key = r#gen::one_of([
        arbitrary_text(),
        r#gen::usize_range(0..=7).map(|index| {
            [
                "$value", "$type", "$ref", "$root", "$extends", "color", "0", "child",
            ][index]
                .to_owned()
        }),
    ]);
    r#gen::one_of([
        scalar,
        r#gen::vec(json_tree(depth - 1), 0..=3).map(Value::Array),
        r#gen::vec(r#gen::tuple((key, json_tree(depth - 1))), 0..=3)
            .map(|items| Value::Object(items.into_iter().collect())),
    ])
}

#[tear_pbt::test(runs = 200)]
fn arbitrary_token_json_terminates_without_panics() {
    property(
        (arbitrary_text(), json_tree(4), r#gen::bool()),
        |_cx, (text, value, strict)| {
            let tokens = json!({
                "a": {"$type": "shadow", "$value": {"color": {"$ref": "#/b/$value/color"}}},
                "b": {"$value": value},
                "c": {"$extends": text, "$root": {"$value": value}},
            });
            for input in [text, value.to_string(), tokens.to_string()] {
                let parsed = parse_str(&input, None);
                let resolved = resolve_graph(&parsed.graph, strict);
                prop_assert!(resolved.tokens.len() <= parsed.graph.len());
            }
        },
    )
    .check();
}

#[tear_pbt::test(runs = 200)]
fn arbitrary_resolver_json_and_virtual_files_terminate_without_panics() {
    property(
        (arbitrary_text(), json_tree(4), json_tree(3), r#gen::bool()),
        |_cx, (text, value, entry, strict)| {
            let resolver_document = json!({
                "version": "2025.10",
                "sets": {"fuzz": {"sources": [
                    {"$ref": "a.tokens.json"},
                    {"$ref": "b.tokens.json#/tokens"},
                    {"$ref": "#/data"},
                    {"$ref": text},
                    entry,
                ]}},
                "modifiers": {"theme": {"contexts": {"light": [entry]}}},
                "resolutionOrder": [{"$ref": "#/sets/fuzz"}, {"$ref": "#/modifiers/theme"}, entry],
                "data": value,
            });
            let files = BTreeMap::from([
                ("a.tokens.json".to_owned(), text.clone()),
                (
                    "b.tokens.json".to_owned(),
                    json!({"tokens": value}).to_string(),
                ),
            ]);
            let inputs = BTreeMap::from([("theme".to_owned(), text.clone())]);
            for input in [text, value.to_string(), resolver_document.to_string()] {
                let resolved = resolve_document_in_memory(&input, &files, &inputs, strict);
                prop_assert!(resolved.resolution.tokens.len() <= resolved.graph.len());
            }
        },
    )
    .check();
}
