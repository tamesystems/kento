//! DTCG 2025.10 Format Module conformance tests.

use kento_core::{
    DiagnosticCode, DimensionUnit, DurationUnit, FontWeightKeyword, FontWeightValue, LineCap,
    StrokeStyleKeyword, StrokeStyleValue, TokenDeprecation, TokenPath, TokenType, TypedValue,
};
use kento_parser::parse_str;
use kento_resolver::resolve_graph;

#[test]
#[allow(clippy::too_many_lines)]
fn validates_all_thirteen_dtcg_2025_10_token_types() {
    let doc = r##"{
        "c": {
            "$type": "color",
            "$value": { "colorSpace": "srgb", "components": [0.2, 0.4, 0.8], "hex": "#3366cc" }
        },
        "dim": {
            "$type": "dimension",
            "$value": { "value": 1.5, "unit": "rem" }
        },
        "ff": {
            "$type": "fontFamily",
            "$value": ["Inter", "sans-serif"]
        },
        "fw": {
            "$type": "fontWeight",
            "$value": "semi-bold"
        },
        "dur": {
            "$type": "duration",
            "$value": { "value": 250, "unit": "ms" }
        },
        "ease": {
            "$type": "cubicBezier",
            "$value": [0.25, 0.1, 0.25, 1.0]
        },
        "num": {
            "$type": "number",
            "$value": 1.5
        },
        "strokeKw": {
            "$type": "strokeStyle",
            "$value": "dashed"
        },
        "strokeObj": {
            "$type": "strokeStyle",
            "$value": {
                "dashArray": [
                    { "value": 4, "unit": "px" },
                    { "value": 2, "unit": "px" }
                ],
                "lineCap": "round"
            }
        },
        "border": {
            "$type": "border",
            "$value": {
                "color": "{c}",
                "width": "{dim}",
                "style": "{strokeKw}"
            }
        },
        "transition": {
            "$type": "transition",
            "$value": {
                "duration": "{dur}",
                "delay": { "value": 0, "unit": "s" },
                "timingFunction": "{ease}"
            }
        },
        "shadow": {
            "$type": "shadow",
            "$value": [
                {
                    "color": "{c}",
                    "offsetX": { "value": 0, "unit": "px" },
                    "offsetY": { "value": 4, "unit": "px" },
                    "blur": { "value": 12, "unit": "px" },
                    "spread": { "value": 0, "unit": "px" },
                    "inset": true
                }
            ]
        },
        "gradient": {
            "$type": "gradient",
            "$value": [
                { "color": "{c}", "position": 0.0 },
                { "color": "{c}", "position": 1.0 }
            ]
        },
        "typo": {
            "$type": "typography",
            "$value": {
                "fontFamily": "{ff}",
                "fontSize": "{dim}",
                "fontWeight": "{fw}",
                "letterSpacing": { "value": 0, "unit": "px" },
                "lineHeight": "{num}"
            }
        }
    }"##;

    let parsed = parse_str(doc, None);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);

    let resolved = resolve_graph(&parsed.graph, true);
    assert!(
        resolved.diagnostics.is_empty(),
        "{:?}",
        resolved.diagnostics
    );
    assert_eq!(resolved.tokens.len(), 14);

    // Spot-check parsed typed representations.
    let dim = resolved.tokens[&TokenPath::parse("dim").unwrap()]
        .typed
        .as_ref()
        .unwrap();
    assert!(matches!(dim, TypedValue::Dimension(d) if d.unit == DimensionUnit::Rem));

    let dur = resolved.tokens[&TokenPath::parse("dur").unwrap()]
        .typed
        .as_ref()
        .unwrap();
    assert!(matches!(dur, TypedValue::Duration(d) if d.unit == DurationUnit::Ms));

    let fw = resolved.tokens[&TokenPath::parse("fw").unwrap()]
        .typed
        .as_ref()
        .unwrap();
    assert_eq!(
        *fw,
        TypedValue::FontWeight(FontWeightValue::Named(FontWeightKeyword::SemiBold))
    );

    let stroke = resolved.tokens[&TokenPath::parse("strokeObj").unwrap()]
        .typed
        .as_ref()
        .unwrap();
    assert!(matches!(
        stroke,
        TypedValue::StrokeStyle(StrokeStyleValue::Object {
            line_cap: LineCap::Round,
            ..
        })
    ));

    let border = resolved.tokens[&TokenPath::parse("border").unwrap()]
        .typed
        .as_ref()
        .unwrap();
    assert!(matches!(
        border,
        TypedValue::Border(b) if b.style == StrokeStyleValue::Keyword(StrokeStyleKeyword::Dashed)
    ));

    // Verify graph tracked composite sub-property dependencies on `c`.
    let c_path = TokenPath::parse("c").unwrap();
    let c_deps = parsed.graph.transitive_dependents(&c_path);
    assert!(c_deps.contains(&TokenPath::parse("border").unwrap()));
    assert!(c_deps.contains(&TokenPath::parse("shadow").unwrap()));
    assert!(c_deps.contains(&TokenPath::parse("gradient").unwrap()));
}

#[test]
fn supports_group_root_token_and_aliasing() {
    let doc = r##"{
        "color": {
            "$type": "color",
            "accent": {
                "$root": {
                    "$value": {
                        "colorSpace": "srgb",
                        "components": [0.1, 0.2, 0.9],
                        "hex": "#1a33e6"
                    }
                },
                "muted": {
                    "$value": "{color.accent.$root}"
                }
            }
        }
    }"##;

    let parsed = parse_str(doc, None);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);

    let resolved = resolve_graph(&parsed.graph, true);
    assert!(
        resolved.diagnostics.is_empty(),
        "{:?}",
        resolved.diagnostics
    );

    let root_path = TokenPath::parse("color.accent.$root").unwrap();
    let muted_path = TokenPath::parse("color.accent.muted").unwrap();
    assert!(root_path.is_root_token());
    assert_eq!(resolved.tokens[&muted_path].alias_chain, vec![root_path]);
}

#[test]
fn expands_group_extends_with_deep_merge_overrides() {
    let doc = r#"{
        "spacing": {
            "$type": "dimension",
            "base": {
                "sm": { "$value": { "value": 8, "unit": "px" } },
                "md": { "$value": { "value": 16, "unit": "px" } }
            },
            "compact": {
                "$extends": "{spacing.base}",
                "md": { "$value": { "value": 12, "unit": "px" } }
            }
        }
    }"#;

    let parsed = parse_str(doc, None);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);

    let resolved = resolve_graph(&parsed.graph, true);
    assert!(
        resolved.diagnostics.is_empty(),
        "{:?}",
        resolved.diagnostics
    );

    // Inherited sibling token `sm` is preserved; `md` is overridden.
    let compact_sm = &resolved.tokens[&TokenPath::parse("spacing.compact.sm").unwrap()];
    let compact_md = &resolved.tokens[&TokenPath::parse("spacing.compact.md").unwrap()];
    assert_eq!(compact_sm.value["value"], 8);
    assert_eq!(compact_md.value["value"], 12);
}

#[test]
fn detects_circular_group_extends() {
    let doc = r#"{
        "a": { "$extends": "{b}" },
        "b": { "$extends": "{a}" }
    }"#;

    let parsed = parse_str(doc, None);
    assert!(
        parsed
            .diagnostics
            .iter()
            .any(|d| d.code == DiagnosticCode::CircularExtends),
        "{:?}",
        parsed.diagnostics
    );
}

#[test]
fn supports_json_pointer_ref_aliases_and_deprecation_metadata() {
    let doc = r##"{
        "size": {
            "$type": "dimension",
            "base": {
                "$value": { "value": 16, "unit": "px" }
            },
            "legacy": {
                "$deprecated": "Use size.base instead",
                "$value": { "$ref": "#/size/base/$value" }
            }
        }
    }"##;

    let parsed = parse_str(doc, None);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);

    let resolved = resolve_graph(&parsed.graph, true);
    assert!(
        resolved.diagnostics.is_empty(),
        "{:?}",
        resolved.diagnostics
    );

    let legacy = &resolved.tokens[&TokenPath::parse("size.legacy").unwrap()];
    assert_eq!(legacy.token_type, Some(TokenType::Dimension));
    assert_eq!(legacy.value["value"], 16);
    assert_eq!(
        legacy.deprecated,
        Some(TokenDeprecation::Reason("Use size.base instead".to_owned()))
    );
}

#[test]
fn rejects_invalid_dimension_unit_and_cubic_bezier_bounds() {
    let doc = r#"{
        "badDim": {
            "$type": "dimension",
            "$value": { "value": 16, "unit": "em" }
        },
        "badEase": {
            "$type": "cubicBezier",
            "$value": [1.5, 0.0, 0.5, 1.0]
        },
        "badWeight": {
            "$type": "fontWeight",
            "$value": 1200
        }
    }"#;

    let parsed = parse_str(doc, None);
    let resolved = resolve_graph(&parsed.graph, true);
    let invalid_val_count = resolved
        .diagnostics
        .iter()
        .filter(|d| d.code == DiagnosticCode::InvalidValue)
        .count();
    assert_eq!(invalid_val_count, 3, "{:?}", resolved.diagnostics);
}

#[test]
fn detects_nested_circular_alias_inside_composite() {
    let doc = r#"{
        "a": {
            "$type": "border",
            "$value": {
                "color": "{b}",
                "width": { "value": 1, "unit": "px" },
                "style": "solid"
            }
        },
        "b": {
            "$type": "color",
            "$value": "{a}"
        }
    }"#;

    let parsed = parse_str(doc, None);
    let resolved = resolve_graph(&parsed.graph, true);
    assert!(
        resolved
            .diagnostics
            .iter()
            .any(|d| d.code == DiagnosticCode::CircularAlias),
        "{:?}",
        resolved.diagnostics
    );
}
