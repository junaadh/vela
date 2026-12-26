//! JavaScript called back from native code that a host call runs: wasm code, or SQLite. That
//! code knows nothing of the `Cx` it runs under, so it is kept aside for the callback.
//!
//! What it relies on: a VM never leaves its thread, and JavaScript and the native code never
//! run at once: native code runs inside [Calls::enter], JavaScript inside that only through
//! [Calls::with].

use std::cell::Cell;
use std::ptr::NonNull;
use vela_vm::Cx;

/// The calls into native code in progress, one inside the other.
pub(crate) struct Calls {
    /// The `&mut Cx` that the innermost was made with, unless JavaScript runs in it.
    cx: Cell<Option<NonNull<()>>>,
    count: Cell<u32>,
}

/// Puts back what was there before.
struct Restore<'a>(&'a Calls, Option<NonNull<()>>, u32);

impl Drop for Restore<'_> {
    fn drop(&mut self) {
        self.0.cx.set(self.1);
        self.0.count.set(self.2);
    }
}

impl Calls {
    pub(crate) const fn new() -> Self {
        Self { cx: Cell::new(None), count: Cell::new(0) }
    }

    /// Whether no native code runs.
    pub(crate) fn none(&self) -> bool {
        self.count.get() == 0
    }

    /// Runs `f`, which calls native code; what that calls back gets `cx` from [Calls::with].
    pub(crate) fn enter<R>(&self, cx: &mut Cx<'_>, f: impl FnOnce() -> R) -> R {
        let count = self.count.get();
        // `cx` stays borrowed until this returns, and `f` cannot name it.
        let _restore = Restore(self, self.cx.replace(Some(NonNull::from(cx).cast())), count);
        self.count.set(count + 1);
        f()
    }

    /// Runs `f` with the `Cx` of the innermost call. None outside one, and while `f` itself
    /// runs: what the collector lets go of there finds no JavaScript to run.
    pub(crate) fn with<R>(&self, f: impl FnOnce(&mut Cx<'_>) -> R) -> Option<R> {
        let cx = self.cx.take()?;
        let _restore = Restore(self, Some(cx), self.count.get());
        // SAFETY: [Calls::enter] has it borrowed and does not use it while native code runs;
        // it takes the pointer back when it returns. It was taken out here, so nothing else
        // gets it until `f` is done.
        Some(f(unsafe { &mut *cx.as_ptr().cast::<Cx<'_>>() }))
    }
}
