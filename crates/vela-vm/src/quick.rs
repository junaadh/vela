//! Machine code that does a call of a native function for the values it knows, before the function's
//! body is asked.

use crate::value::Val;
use crate::{RunError, api::ErrorKind};
use std::ffi::c_void;

/// Such code, for one native function ([crate::Cx::new_quick_method]).
#[derive(Clone, Copy)]
pub struct Quick {
    code: Code,
    /// What the code is given first.
    given: *const c_void,
}

/// It gets the arguments' bits ([crate::tier::bits]) and how many there are, and gives the result's, or
/// one of [Quick::NOT] and [Quick::TOO_LARGE].
pub type Code = unsafe extern "C" fn(*const c_void, *const u64, u64) -> u64;

impl Quick {
    /// Nothing was done: the body has to do the call.
    pub const NOT: u64 = Val::UNINIT.raw_bits();
    /// The call was done, and gave an integer that no number has exactly.
    pub const TOO_LARGE: u64 = Val::HOLE.raw_bits();
    /// What is said of such a call.
    pub const SAID_TOO_LARGE: &str = "the result is past Number.MAX_SAFE_INTEGER";

    /// # Safety
    ///
    /// For as long as the function's body is there, `code` can be called with `given`: it reads only the
    /// arguments, runs no JavaScript, does not touch the VM, and gives a number, a boolean, `null`,
    /// `undefined` or one of the above.
    pub unsafe fn new(code: Code, given: *const c_void) -> Self {
        Self { code, given }
    }

    #[inline(always)]
    pub(crate) fn call(self, args: &[Val]) -> Result<Option<Val>, RunError> {
        // SAFETY: as `new` was told; a [Val] is its bits.
        let bits = unsafe { (self.code)(self.given, args.as_ptr().cast(), args.len() as u64) };
        match bits {
            Self::NOT => Ok(None),
            Self::TOO_LARGE => Err(RunError::Thrown { kind: ErrorKind::RangeError, message: Self::SAID_TOO_LARGE.into() }),
            bits => Ok(Some(Val::from_raw(bits))),
        }
    }
}
