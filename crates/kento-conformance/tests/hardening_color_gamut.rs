//! Reference conversions and gamut-mapping properties for DTCG 2025.10 colors.

use kento_color::{ColorComponent, ColorSpace, ColorValue, NoneKeyword};
use tear_pbt::prelude::*;

const SPACES: [ColorSpace; 14] = [
    ColorSpace::Srgb,
    ColorSpace::SrgbLinear,
    ColorSpace::Hsl,
    ColorSpace::Hwb,
    ColorSpace::Lab,
    ColorSpace::Lch,
    ColorSpace::Oklab,
    ColorSpace::Oklch,
    ColorSpace::DisplayP3,
    ColorSpace::A98Rgb,
    ColorSpace::ProphotoRgb,
    ColorSpace::Rec2020,
    ColorSpace::XyzD50,
    ColorSpace::XyzD65,
];

fn color(color_space: ColorSpace, components: [f64; 3]) -> ColorValue {
    ColorValue {
        color_space,
        components: components.map(ColorComponent::Number),
        alpha: 1.0,
        hex: None,
    }
}

fn assert_rgb_close(actual: [f64; 3], expected: [f64; 3], epsilon: f64, space: ColorSpace) {
    for (index, (actual, expected)) in actual.into_iter().zip(expected).enumerate() {
        assert!(
            (actual - expected).abs() <= epsilon,
            "{space:?} channel {index}: expected {expected}, got {actual}"
        );
    }
}

#[test]
fn converts_css_color_4_reference_vectors_in_all_spaces() {
    // Reference vectors from the April 2025 CSS Color 4 sample conversion code.
    let vectors = [
        (ColorSpace::Srgb, [0.4, 0.5, 0.6], [0.4, 0.5, 0.6]),
        (
            ColorSpace::SrgbLinear,
            [0.4, 0.5, 0.6],
            [0.665_185_085, 0.735_356_983, 0.797_737_733],
        ),
        (ColorSpace::Hsl, [210.0, 20.0, 50.0], [0.4, 0.5, 0.6]),
        (ColorSpace::Hwb, [210.0, 40.0, 40.0], [0.4, 0.5, 0.6]),
        (
            ColorSpace::Lab,
            [60.0, 30.0, -20.0],
            [0.719_517_835, 0.490_715_212, 0.708_631_343],
        ),
        (ColorSpace::Lab, [100.0, 0.0, 0.0], [1.0; 3]),
        (
            ColorSpace::Lch,
            [60.0, 36.055_512_755, 326.309_932_474],
            [0.719_517_835, 0.490_715_212, 0.708_631_343],
        ),
        (
            ColorSpace::Oklab,
            [0.587_748_941, -0.017_876_793, -0.045_789_721],
            [0.4, 0.5, 0.6],
        ),
        (
            ColorSpace::Oklch,
            [0.587_748_941, 0.049_155_654, 248.673_799_202],
            [0.4, 0.5, 0.6],
        ),
        (
            ColorSpace::DisplayP3,
            [1.0, 0.0, 0.0],
            [1.093_066_362, -0.226_741_974, -0.150_134_581],
        ),
        (
            ColorSpace::A98Rgb,
            [0.4, 0.5, 0.6],
            [0.348_620_611, 0.503_992_896, 0.609_525_055],
        ),
        (
            ColorSpace::ProphotoRgb,
            [0.02, 0.5, 0.6],
            [-0.608_637_895, 0.628_052_046, 0.679_408_577],
        ),
        (
            ColorSpace::Rec2020,
            [0.05, 0.5, 0.6],
            [-0.437_690_980, 0.574_686_952, 0.652_338_845],
        ),
        (
            ColorSpace::Rec2020,
            [1.0, 0.0, 0.0],
            [1.248_219_828, -0.387_907_503, -0.143_514_393],
        ),
        (
            ColorSpace::Rec2020,
            [0.0, 1.0, 0.0],
            [-0.790_374_622, 1.056_302_437, -0.350_163_509],
        ),
        (
            ColorSpace::Rec2020,
            [0.0, 0.0, 1.0],
            [-0.299_212_950, -0.088_640_192, 1.050_489_461],
        ),
        (
            ColorSpace::XyzD50,
            [0.964_295_676, 1.0, 0.825_104_603],
            [1.0; 3],
        ),
        (
            ColorSpace::XyzD65,
            [0.950_455_927, 1.0, 1.089_057_751],
            [1.0; 3],
        ),
    ];

    for (space, components, expected) in vectors {
        let sample = color(space, components);
        assert_rgb_close(sample.to_srgb().unwrap(), expected, 1e-6, space);

        let round_trip = color(ColorSpace::Oklch, sample.to_oklch().unwrap());
        assert_rgb_close(round_trip.to_srgb().unwrap(), expected, 2e-6, space);
    }
}

#[test]
fn mapping_changes_wide_gamut_hex_and_preserves_explicit_fallback() {
    let mut red = color(ColorSpace::DisplayP3, [1.0, 0.0, 0.0]);
    assert!(!red.is_in_srgb_gamut().unwrap());
    let mapped = red.to_srgb_gamut_mapped().unwrap();
    assert!(mapped[1] > 0.02 && mapped[2] > 0.02);
    assert_eq!(red.to_hex().unwrap(), "#ff0b0c");
    let oklch_red = color(ColorSpace::Oklch, red.to_oklch().unwrap());
    assert_eq!(oklch_red.to_hex(), red.to_hex());
    assert_eq!(red.to_hex(), color(ColorSpace::Srgb, mapped).to_hex());
    let mapped_luminance = color(ColorSpace::Srgb, mapped)
        .relative_luminance()
        .unwrap();
    assert!((red.relative_luminance().unwrap() - mapped_luminance).abs() < 1e-12);

    red.hex = Some("#F01020".to_owned());
    assert_eq!(red.to_hex().unwrap(), "#F01020");
    assert_eq!(
        color(ColorSpace::Srgb, [0.4, 0.5, 0.6]).to_hex().unwrap(),
        "#668099"
    );
}

#[test]
fn maps_epsilon_and_handles_overflow_from_extreme_finite_components() {
    let red = color(ColorSpace::Srgb, [1.0 + 1e-12, -1e-12, 0.0]);
    assert_eq!(
        red.to_srgb_gamut_mapped().unwrap().map(f64::to_bits),
        [1.0_f64, 0.0, 0.0].map(f64::to_bits)
    );
    for space in SPACES {
        for components in [[f64::MAX; 3], [0.5, f64::MAX, -f64::MAX]] {
            let mapped = color(space, components).to_srgb_gamut_mapped().unwrap();
            assert!(mapped.into_iter().all(|c| (0.0..=1.0).contains(&c)));
        }
    }
}

fn extended_components() -> Gen<(f64, f64, f64)> {
    r#gen::tuple((
        r#gen::f64_range(-0.5..=1.5),
        r#gen::f64_range(-0.5..=1.5),
        r#gen::f64_range(-0.5..=1.5),
    ))
}

fn space_components(space: ColorSpace, (c0, c1, c2): (f64, f64, f64)) -> [f64; 3] {
    match space {
        ColorSpace::Hsl | ColorSpace::Hwb => [c0 * 720.0, c1 * 100.0, c2 * 100.0],
        ColorSpace::Lab => [c0 * 100.0, c1 * 160.0, c2 * 160.0],
        ColorSpace::Lch => [c0 * 100.0, c1 * 230.0, c2 * 720.0],
        ColorSpace::Oklch => [c0, c1, c2 * 720.0],
        _ => [c0, c1, c2],
    }
}

#[tear_pbt::test(runs = 200)]
fn gamut_mapping_is_bounded_and_preserves_in_gamut_channels() {
    let finite = || r#gen::f64_range(-f64::MAX..=f64::MAX);
    let arbitrary_finite = r#gen::tuple((finite(), finite(), finite()));
    property(
        (extended_components(), arbitrary_finite),
        |_, (extended, (x, y, z))| {
            for space in SPACES {
                for components in [space_components(space, extended), [x, y, z]] {
                    let sample = color(space, components);
                    let raw = sample.to_srgb().unwrap();
                    let mapped = sample.to_srgb_gamut_mapped().unwrap();

                    prop_assert!(mapped.into_iter().all(|ch| (0.0..=1.0).contains(&ch)));
                    let in_gamut = sample.is_in_srgb_gamut().unwrap();
                    prop_assert_eq!(
                        in_gamut,
                        raw.into_iter().all(|ch| (0.0..=1.0).contains(&ch))
                    );
                    if in_gamut {
                        prop_assert_eq!(mapped.map(f64::to_bits), raw.map(f64::to_bits));
                    }
                }
            }
        },
    )
    .check();
}

#[tear_pbt::test(runs = 200)]
fn missing_components_convert_as_zero_in_every_space() {
    property(extended_components(), |_, components| {
        for space in SPACES {
            let values = space_components(space, components);
            for mask in 1..8 {
                let mut missing = color(space, values);
                let mut zeroed = values;
                for (channel, zero) in zeroed.iter_mut().enumerate() {
                    if mask & (1 << channel) != 0 {
                        missing.components[channel] = ColorComponent::None(NoneKeyword::None);
                        *zero = 0.0;
                    }
                }
                let raw = missing.to_srgb().unwrap();
                let mapped = missing.to_srgb_gamut_mapped().unwrap();
                prop_assert!(raw.into_iter().all(f64::is_finite));
                prop_assert!(mapped.into_iter().all(|ch| (0.0..=1.0).contains(&ch)));
                prop_assert_eq!(
                    raw.map(f64::to_bits),
                    color(space, zeroed).to_srgb().unwrap().map(f64::to_bits)
                );
            }
        }
    })
    .check();
}

#[tear_pbt::test(runs = 200)]
fn contrast_is_symmetric_and_bounded_across_all_space_pairs() {
    property(
        (extended_components(), extended_components()),
        |_, (first, second)| {
            let first_colors = SPACES.map(|space| color(space, space_components(space, first)));
            let second_colors = SPACES.map(|space| color(space, space_components(space, second)));
            for a in &first_colors {
                for b in &second_colors {
                    let ratio = a.contrast_ratio(b).unwrap();
                    prop_assert!((1.0..=21.0).contains(&ratio));
                    prop_assert_eq!(ratio.to_bits(), b.contrast_ratio(a).unwrap().to_bits());
                }
            }
        },
    )
    .check();
}
