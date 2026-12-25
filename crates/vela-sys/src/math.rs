//! Functions of the C library's mathematics that Rust's standard library does not have.

mod c {
    unsafe extern "C" {
        // SAFETY: it takes and gives a number, and has no state.
        pub safe fn erfc(x: f64) -> f64;
        pub fn lgamma_r(x: f64, sign: *mut core::ffi::c_int) -> f64;
    }
}

/// The complementary error function.
pub fn erfc(x: f64) -> f64 {
    c::erfc(x)
}

/// The natural logarithm of the absolute value of the gamma function.
pub fn ln_gamma(x: f64) -> f64 {
    let mut sign = 0;
    // SAFETY: `sign` is live and writable for the call.
    unsafe { c::lgamma_r(x, &raw mut sign) }
}
