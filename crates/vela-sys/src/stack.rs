//! How much native stack is left.

/// Bytes, or `None` when the system does not tell.
#[cfg(not(target_family = "wasm"))]
#[inline]
pub fn remaining() -> Option<usize> {
    stacker::remaining_stack()
}

/// Bytes. The stack is the first thing in a module's memory and grows down to address 0.
#[cfg(target_family = "wasm")]
#[inline(never)]
pub fn remaining() -> Option<usize> {
    let here = 0u8;
    Some(std::hint::black_box(&raw const here).addr())
}
