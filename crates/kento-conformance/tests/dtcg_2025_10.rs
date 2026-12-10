use kento_color::{ColorComponent, ColorSpace, ColorValue};
use kento_core::{DiagnosticCode, TokenPath, TokenType};
use kento_parser::parse_str;
use kento_resolver::resolve_graph;

#[test]
fn parses_and_inherits_group_type() {
    let doc = r##"{
        "color": {
            "$type": "color",
            "brand": {
                "primary": {
                    "$value": {
                        "colorSpace": "srgb",
                        "components": [0.145, 0.388, 0.922],
                        "hex": "#2563EB"
                    }
                }
            }
        }
    }"##;

    let parsed = parse_str(doc, None);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);

    let path = TokenPath::parse("color.brand.primary").unwrap();
    let token = parsed.graph.get(&path).expect("token should exist");
    assert_eq!(token.token_type, Some(TokenType::Color));
}

#[test]
fn resolves_alias_chain_and_tracks_dependents() {
    let doc = r##"{
        "color": {
            "$type": "color",
            "blue": {
                "600": {
                    "$value": {
                        "colorSpace": "srgb",
                        "components": [0.145, 0.388, 0.922],
                        "hex": "#2563EB"
                    }
                }
            },
            "button": {
                "primary": {
                    "background": {
                        "$value": "{color.blue.600}"
                    }
                }
            }
        }
    }"##;

    let parsed = parse_str(doc, None);
    let resolved = resolve_graph(&parsed.graph, true);
    assert!(
        resolved.diagnostics.is_empty(),
        "{:?}",
        resolved.diagnostics
    );

    let btn_path = TokenPath::parse("color.button.primary.background").unwrap();
    let blue_path = TokenPath::parse("color.blue.600").unwrap();

    let btn = &resolved.tokens[&btn_path];
    assert_eq!(btn.alias_chain, vec![blue_path.clone()]);

    let dependents = parsed.graph.transitive_dependents(&blue_path);
    assert!(dependents.contains(&btn_path));
}

#[test]
fn detects_circular_aliases() {
    let doc = r#"{
        "a": { "$type": "number", "$value": "{b}" },
        "b": { "$type": "number", "$value": "{a}" }
    }"#;

    let parsed = parse_str(doc, None);
    let resolved = resolve_graph(&parsed.graph, true);
    assert!(
        resolved
            .diagnostics
            .iter()
            .any(|d| d.code == DiagnosticCode::CircularAlias)
    );
}

#[test]
fn detects_unresolved_alias() {
    let doc = r#"{
        "a": { "$type": "number", "$value": "{does.not.exist}" }
    }"#;

    let parsed = parse_str(doc, None);
    let resolved = resolve_graph(&parsed.graph, true);
    assert!(
        resolved
            .diagnostics
            .iter()
            .any(|d| d.code == DiagnosticCode::UnresolvedAlias)
    );
}

#[test]
fn formats_dtcg_oklch_color_to_css() {
    let color = ColorValue {
        color_space: ColorSpace::Oklch,
        components: [
            ColorComponent::Number(0.62),
            ColorComponent::Number(0.18),
            ColorComponent::Number(255.0),
        ],
        alpha: 1.0,
        hex: None,
    };
    assert!(color.validate().is_ok());
    assert_eq!(color.to_css(), "oklch(0.62 0.18 255)");
}
