//! Unit conversions shared by the generators and the docs catalog.

use kento_core::{DimensionUnit, DimensionValue, DurationUnit, DurationValue};

/// Default root font size in device-independent pixels (dp) used for converting DTCG `rem` values.
pub const REM_TO_DP: f64 = 16.0;

/// Converts a DTCG 2025.10 [`DimensionValue`] into numeric density-independent points (dp).
#[must_use]
pub fn dimension_to_dp(dim: DimensionValue) -> f64 {
    dimension_to_dp_with_base(dim, REM_TO_DP)
}

/// Converts a dimension using the given root font size, falling back to 16 for invalid sizes.
#[must_use]
pub fn dimension_to_dp_with_base(dim: DimensionValue, rem_base: f64) -> f64 {
    let rem_base = if rem_base.is_finite() && rem_base > 0.0 {
        rem_base
    } else {
        REM_TO_DP
    };
    match dim.unit {
        DimensionUnit::Px => dim.value,
        DimensionUnit::Rem => dim.value * rem_base,
    }
}

/// Converts a DTCG 2025.10 [`DurationValue`] into numeric milliseconds.
#[must_use]
pub fn duration_to_ms(dur: DurationValue) -> f64 {
    match dur.unit {
        DurationUnit::Ms => dur.value,
        DurationUnit::S => dur.value * 1000.0,
    }
}
