//! For the tests of light that rays find, in this crate and in the ones that use it.

/// Whether a test of rays can go on. `missing` is why this computer cannot trace
/// them, if so: `QUILHA_REQUIRE_RAYS=1` then fails, and without it a message says
/// what is skipped.
pub fn can_trace(missing: Option<&str>) -> bool {
    let Some(reason) = missing else {
        return true;
    };
    let required = std::env::var("QUILHA_REQUIRE_RAYS").is_ok_and(|value| value == "1");
    assert!(!required, "QUILHA_REQUIRE_RAYS=1, but {reason}");
    eprintln!("SKIPPED: {reason}");
    false
}
