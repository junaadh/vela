//! The unsafe part of WebAssembly: a store that calls nest in, the `Cx` that imports run
//! with, and memories that `ArrayBuffer`s show.
//!
//! What it relies on:
//! 1. One thread. A [Shared] and a [Calls] belong to a VM, which never leaves its thread.
//! 2. Turns. JavaScript and wasm code never run at once: wasm code runs inside
//!    [Calls::enter], and JavaScript inside that only through [Calls::with].
//! 3. No reference is kept across a turn. After a call that may run the other side, callers
//!    ask [Shared::get] again, or use the `Caller` wasmtime gave them.
//! 4. Memories never move: [Growable] reserves all of the room when it is made.

use std::cell::Cell;
use std::ptr::NonNull;
use std::sync::Arc;
use vela_sys::region::{Growable, Region};
use vela_vm::Cx;
use wasmtime::{LinearMemory, Memory, MemoryCreator, MemoryRequest, SharedMemory, Store};

thread_local! {
    static GREW: Cell<bool> = const { Cell::new(false) };
}

/// Whether a memory grew on this thread since the last time this was asked.
pub(super) fn grew() -> bool {
    GREW.replace(false)
}

pub(super) fn note_growth() {
    GREW.set(true);
}

/// A store that JavaScript called from wasm code can use again.
pub(super) struct Shared(NonNull<Store<()>>);

impl Shared {
    pub(super) fn new(store: Store<()>) -> Self {
        Self(NonNull::from(Box::leak(Box::new(store))))
    }

    #[expect(clippy::mut_from_ref, reason = "calls nest: see the module's invariants")]
    pub(super) fn get(&self) -> &mut Store<()> {
        // SAFETY: `new` made the store, and `drop` alone frees it. Invariants 1 to 3: no
        // other reference to it is used while this one is. wasmtime finds its own data
        // through pointers it keeps, not through the reference a call was made with.
        unsafe { &mut *self.0.as_ptr() }
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        // SAFETY: `new` leaked this box, and it is dropped once. No call is in progress: one
        // holds the state this is part of.
        drop(unsafe { Box::from_raw(self.0.as_ptr()) });
    }
}

/// The calls into wasm code in progress, one inside the other.
#[derive(Default)]
pub(super) struct Calls {
    /// The `&mut Cx` that the innermost was made with.
    cx: Cell<Option<NonNull<()>>>,
}

impl Calls {
    /// Whether no wasm code runs.
    pub(super) fn none(&self) -> bool {
        self.cx.get().is_none()
    }

    /// Runs `f`, which calls wasm code; its imports get `cx` from [Calls::with].
    pub(super) fn enter<R>(&self, cx: &mut Cx<'_>, f: impl FnOnce() -> R) -> R {
        struct Leave<'a>(&'a Calls, Option<NonNull<()>>);
        impl Drop for Leave<'_> {
            fn drop(&mut self) {
                self.0.cx.set(self.1);
            }
        }
        // `cx` stays borrowed until this returns, and `f` cannot name it.
        let _leave = Leave(self, self.cx.replace(Some(NonNull::from(cx).cast())));
        f()
    }

    /// Runs `f` with the `Cx` of the innermost call; `None` outside one.
    pub(super) fn with<R>(&self, f: impl FnOnce(&mut Cx<'_>) -> R) -> Option<R> {
        let cx = self.cx.get()?;
        // SAFETY: [Calls::enter] has it borrowed and does not use it while wasm code runs;
        // it takes the pointer back when it returns. A call made by `f` puts its own `Cx` in
        // place and this one back, so only the innermost is ever used.
        Some(f(unsafe { &mut *cx.as_ptr().cast::<Cx<'_>>() }))
    }
}

/// A memory of wasm code.
struct Linear(Arc<Growable>);

// SAFETY: invariant 4. [Growable] has the reservation and the guard asked for, its bytes
// past the length fault, and nobody else changes its length.
unsafe impl LinearMemory for Linear {
    fn byte_size(&self) -> usize {
        self.0.len()
    }

    fn byte_capacity(&self) -> usize {
        self.0.most()
    }

    fn grow_to(&mut self, new_size: usize) -> wasmtime::Result<()> {
        self.0.grow(new_size)?;
        note_growth();
        Ok(())
    }

    fn as_ptr(&self) -> *mut u8 {
        self.0.as_ptr()
    }
}

/// Makes the memories of every store.
pub(super) struct Memories;

// SAFETY: the memories are zero, as large as asked, and have the reservation and guard that
// the request names.
unsafe impl MemoryCreator for Memories {
    fn new_memory(&self, request: &MemoryRequest<'_>) -> wasmtime::Result<Box<dyn LinearMemory>> {
        let most = request.reserved_size_in_bytes().max(request.maximum().unwrap_or(0));
        let bytes = Growable::new(request.minimum(), most, request.guard_size_in_bytes())?;
        Ok(Box::new(Linear(Arc::new(bytes))))
    }
}

/// The bytes `memory` has now, for an `ArrayBuffer`.
pub(super) fn region(store: &Store<()>, memory: &Memory) -> Option<Region> {
    let linear = memory.linear_memory::<Linear, ()>(store)?;
    // SAFETY: invariant 2. A program uses the buffer in its turns, wasm code the memory in
    // its own.
    unsafe { linear.0.region() }
}

/// The bytes a shared memory has now.
pub(super) fn shared_region(memory: SharedMemory) -> Option<Region> {
    let (start, len) = (memory.data().as_ptr(), memory.data_size());
    // SAFETY: `memory`, the owner, keeps its bytes in place. Invariant 2 holds for it too:
    // only this thread has it, as a worker is another process and gets none of ours.
    unsafe { Region::new(start.cast_mut().cast(), len, Arc::new(memory)) }
}
