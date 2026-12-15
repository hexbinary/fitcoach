//! Reading values out of the sources' JSON.

use jiff::Timestamp;
use serde_json::Value;

/// A number above zero. The sources write 0 for "not measured".
pub(crate) fn positive(value: &Value) -> Option<f64> {
    value.as_f64().filter(|n| n.is_finite() && *n > 0.0)
}

/// A whole number above zero, for the same reason.
pub(crate) fn count(value: &Value) -> Option<i64> {
    value.as_i64().filter(|n| *n > 0)
}

/// Text that is not empty.
pub(crate) fn text(value: &Value) -> Option<String> {
    let text = value.as_str()?.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// A moment given in milliseconds, kept to the second.
pub(crate) fn moment_ms(value: &Value) -> Option<Timestamp> {
    Timestamp::from_second(value.as_i64()?.div_euclid(1000)).ok()
}
