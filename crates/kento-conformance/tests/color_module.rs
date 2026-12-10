//! DTCG 2025.10 Color Module conformance tests.

use kento_color::{ColorComponent, ColorError, ColorSpace, ColorValue, NoneKeyword};
use kento_core::DiagnosticCode;
use kento_parser::parse_str;
use kento_resolver::resolve_graph;

#[test]
fn parses_all_fourteen_color_spaces_and_none_keyword() {
    let spaces = [
        "srgb",
        "srgb-linear",
        "hsl",
        "hwb",
        "lab",
        "lch",
        "oklab",
        "oklch",
        "display-p3",
        "a98-rgb",
        "prophoto-rgb",
        "rec2020",
        "xyz-d50",
        "xyz-d65",
    ];

    for space in spaces {
        let json = format!(
            r#"{{ "colorSpace": "{space}", "components": ["none", 0.5, 0.5], "alpha": 0.75 }}"#
        );
        let parsed: ColorValue = serde_json::from_str(&json)
            .unwrap_or_else(|e| panic!("failed to parse colorSpace '{space}': {e}"));
        assert!(parsed.validate().is_ok());
        assert!(parsed.components[0].is_none());
    }
}

#[test]
fn validates_alpha_range_and_hex_fallback() {
    let bad_alpha = ColorValue {
        color_space: ColorSpace::Srgb,
        components: [
            ColorComponent::Number(0.0),
            ColorComponent::Number(0.0),
            ColorComponent::Number(0.0),
        ],
        alpha: 1.5,
        hex: None,
    };
    assert!(matches!(
        bad_alpha.validate(),
        Err(ColorError::AlphaOutOfRange(_))
    ));

    let bad_hex = ColorValue {
        color_space: ColorSpace::Srgb,
        components: [
            ColorComponent::Number(0.0),
            ColorComponent::Number(0.0),
            ColorComponent::Number(0.0),
        ],
        alpha: 1.0,
        hex: Some("#fff".to_owned()),
    };
    assert!(matches!(bad_hex.validate(), Err(ColorError::InvalidHex(_))));
}

#[test]
fn converts_srgb_to_oklch_and_back_accurately() {
    let original = ColorValue {
        color_space: ColorSpace::Srgb,
        components: [
            ColorComponent::Number(0.145),
            ColorComponent::Number(0.388),
            ColorComponent::Number(0.922),
        ],
        alpha: 1.0,
        hex: None,
    };

    let oklch = original.to_oklch().unwrap();
    let roundtrip = ColorValue {
        color_space: ColorSpace::Oklch,
        components: [
            ColorComponent::Number(oklch[0]),
            ColorComponent::Number(oklch[1]),
            ColorComponent::Number(oklch[2]),
        ],
        alpha: 1.0,
        hex: None,
    };

    let srgb_back = roundtrip.to_srgb().unwrap();
    for i in 0..3 {
        let orig_c = original.components[i].as_f64_or_zero();
        assert!(
            (srgb_back[i] - orig_c).abs() < 1e-4,
            "channel {i} mismatch: expected {orig_c}, got {}",
            srgb_back[i]
        );
    }
    assert_eq!(original.to_hex().unwrap(), "#2563eb");
}

#[test]
fn formats_hsl_with_none_and_oklch_to_css_color_4() {
    let white_hsl = ColorValue {
        color_space: ColorSpace::Hsl,
        components: [
            ColorComponent::None(NoneKeyword::None),
            ColorComponent::Number(0.0),
            ColorComponent::Number(100.0),
        ],
        alpha: 1.0,
        hex: Some("#ffffff".to_owned()),
    };
    assert_eq!(white_hsl.to_css(), "hsl(none 0% 100%)");
    let srgb = white_hsl.to_srgb().unwrap();
    assert!((srgb[0] - 1.0).abs() < 1e-6);

    let oklch = ColorValue {
        color_space: ColorSpace::Oklch,
        components: [
            ColorComponent::Number(0.62),
            ColorComponent::Number(0.18),
            ColorComponent::Number(255.0),
        ],
        alpha: 0.5,
        hex: None,
    };
    assert_eq!(oklch.to_css(), "oklch(0.62 0.18 255 / 0.5)");
}

#[test]
fn emits_invalid_color_diagnostic_for_legacy_hex_string() {
    let doc = r##"{
        "brand": {
            "$type": "color",
            "$value": "#2563EB"
        }
    }"##;
    let parsed = parse_str(doc, None);
    let resolved = resolve_graph(&parsed.graph, true);
    assert!(
        resolved
            .diagnostics
            .iter()
            .any(|d| d.code == DiagnosticCode::InvalidColor),
        "{:?}",
        resolved.diagnostics
    );
}
