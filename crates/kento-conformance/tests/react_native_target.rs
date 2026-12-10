//! React Native `StyleSheet` target tests & Tear (`tear-pbt`) properties.

use kento_color::{ColorComponent, ColorSpace, ColorValue};
use kento_compiler::react_native::{
    REM_TO_DP, color_to_rn, dimension_to_dp, duration_to_ms, font_weight_to_rn, to_style_key,
};
use kento_compiler::{check_project, generate_targets};
use kento_core::{
    Config, DimensionUnit, DimensionValue, DurationUnit, DurationValue, FontWeightValue, TokenPath,
};
use kento_wasm::compile_react_native_json;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;
use tear_pbt::prelude::*;

#[tear_pbt::test(runs = 200)]
fn rn_color_always_emits_hex_or_rgba() {
    let gen_input = r#gen::tuple((
        r#gen::bool(),
        r#gen::u16_range(0..=1000),
        r#gen::u16_range(0..=1000),
        r#gen::u16_range(0..=1000),
        r#gen::u16_range(0..=1000),
    ));

    property(gen_input, |cx, (is_oklch, c0, c1, c2, alpha_milli)| {
        let alpha = f64::from(alpha_milli) / 1000.0;
        let color = if is_oklch {
            cx.collect("oklch");
            ColorValue {
                color_space: ColorSpace::Oklch,
                components: [
                    ColorComponent::Number(f64::from(c0) / 1000.0),
                    ColorComponent::Number(f64::from(c1) / 3000.0),
                    ColorComponent::Number(f64::from(c2) * 0.36),
                ],
                alpha,
                hex: None,
            }
        } else {
            cx.collect("srgb");
            ColorValue {
                color_space: ColorSpace::Srgb,
                components: [
                    ColorComponent::Number(f64::from(c0) / 1000.0),
                    ColorComponent::Number(f64::from(c1) / 1000.0),
                    ColorComponent::Number(f64::from(c2) / 1000.0),
                ],
                alpha,
                hex: None,
            }
        };

        let out = color_to_rn(&color);
        if alpha_milli == 1000 {
            prop_assert_eq!(out.len(), 7, "opaque RN color must be #rrggbb: {out}");
            prop_assert!(out.starts_with('#'));
            prop_assert!(out[1..].bytes().all(|b| b.is_ascii_hexdigit()));
        } else {
            prop_assert!(
                out.starts_with("rgba(") && out.ends_with(')'),
                "translucent RN color must be rgba(...): {out}"
            );
        }
    })
    .check();
}

#[tear_pbt::test(runs = 200)]
fn rn_font_weight_always_snaps_to_valid_literal() {
    let valid = [
        "100", "200", "300", "400", "500", "600", "700", "800", "900",
    ];
    property(r#gen::u16_range(1..=1000), |_cx, n| {
        let out = font_weight_to_rn(FontWeightValue::Numeric(n));
        prop_assert!(valid.contains(&out), "invalid RN fontWeight literal: {out}");
    })
    .check();
}

#[tear_pbt::test(runs = 200)]
fn rn_units_convert_linearly_to_dp_and_ms() {
    let input = r#gen::tuple((r#gen::i32_range(-100..=500), r#gen::u32_range(0..=5000)));
    property(input, |_cx, (px_val, ms_val)| {
        let px = DimensionValue {
            value: f64::from(px_val),
            unit: DimensionUnit::Px,
        };
        let rem = DimensionValue {
            value: f64::from(px_val),
            unit: DimensionUnit::Rem,
        };
        prop_assert!((dimension_to_dp(px) - f64::from(px_val)).abs() < 1e-9);
        prop_assert!((dimension_to_dp(rem) - f64::from(px_val) * REM_TO_DP).abs() < 1e-9);

        let ms = DurationValue {
            value: f64::from(ms_val),
            unit: DurationUnit::Ms,
        };
        let sec = DurationValue {
            value: f64::from(ms_val) / 1000.0,
            unit: DurationUnit::S,
        };
        prop_assert!((duration_to_ms(ms) - duration_to_ms(sec)).abs() < 1e-6);
    })
    .check();
}

#[test]
fn generates_multi_context_react_native_stylesheet_for_example_project() {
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
    let rn = files
        .iter()
        .find(|f| f.path.ends_with("react-native/tokens.ts"))
        .expect("React Native StyleSheet output");

    // Imports StyleSheet + RN types.
    assert!(
        rn.contents.contains(
            "import { StyleSheet, type TextStyle, type ViewStyle } from \"react-native\";"
        )
    );
    // Converts OKLCH color to hex (never emits raw `oklch(...)` to RN!).
    assert!(!rn.contents.contains("oklch("));
    // Converts translucent sRGB shadow color to `rgba(...)`.
    assert!(rn.contents.contains("rgba(0, 0, 0, 0.12)"));
    // Converts dimensions to unitless dp and durations to numeric ms.
    assert!(rn.contents.contains("\"spacing.md\": 16,"));
    assert!(rn.contents.contains("\"motion.duration.fast\": 150,"));
    // Converts typography lineHeight multiplier (14 * 1.4 = 19.6) to dp and fontWeight to string literal.
    assert!(rn.contents.contains("fontWeight: \"500\""));
    assert!(rn.contents.contains("lineHeight: 19.6"));
    // Emits multi-theme map and `StyleSheet.create` factory for `light` and `dark`.
    assert!(rn.contents.contains("export const themes = {"));
    assert!(rn.contents.contains("\"light\": {"));
    assert!(rn.contents.contains("\"dark\": {"));
    assert!(
        rn.contents
            .contains("export function createStyles(theme: ThemeName = \"light\")")
    );
    assert!(rn.contents.contains("return StyleSheet.create({"));
    assert!(
        rn.contents
            .contains("\"elevationCard\": t[\"elevation.card\"] satisfies ViewStyle,")
    );
    assert!(
        rn.contents
            .contains("\"typographyLabel\": t[\"typography.label\"] satisfies TextStyle,")
    );
}

#[test]
fn wasm_compile_react_native_and_style_keys() {
    assert_eq!(
        to_style_key(&TokenPath::parse("color.blue.$root").unwrap()),
        "colorBlue"
    );
    assert_eq!(
        to_style_key(&TokenPath::parse("typography.heading-lg").unwrap()),
        "typographyHeadingLg"
    );

    let doc = r##"{
        "border": {
            "$type": "border",
            "card": {
                "$value": {
                    "color": { "colorSpace": "srgb", "components": [0.2, 0.4, 0.8], "hex": "#3366cc" },
                    "width": { "value": 1, "unit": "px" },
                    "style": "solid"
                }
            }
        }
    }"##;

    let res: Value = serde_json::from_str(&compile_react_native_json(doc)).unwrap();
    assert_eq!(res["ok"], true);
    let code = res["output"].as_str().unwrap();
    assert!(code.contains("StyleSheet.create({"));
    assert!(code.contains("borderColor: \"#3366cc\", borderWidth: 1, borderStyle: \"solid\""));
    assert!(code.contains("\"borderCard\": tokens[\"border.card\"] satisfies ViewStyle,"));
}
