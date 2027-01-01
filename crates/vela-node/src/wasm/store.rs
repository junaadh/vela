//! The unsafe part of WebAssembly: a store that calls nest in, and memories that
//! `ArrayBuffer`s show.
//!
//! What it relies on:
//! 1. One thread. A [Shared] belongs to a VM, which never leaves its thread.
//! 2. Turns. JavaScript and wasm code never run at once: wasm code runs inside
//!    [enter](crate::calls::Calls::enter), and JavaScript inside that only through
//!    [with](crate::calls::Calls::with).
//! 3. No reference is kept across a turn. After a call that may run the other side, callers
//!    ask [Shared::get] again, or use the `Caller` wasmtime gave them.
//! 4. Memories never move: [Growable] reserves all of the room when it is made.

use std::cell::Cell;
use std::mem::MaybeUninit;
use std::ptr::NonNull;
use std::sync::Arc;
use vela_sys::region::{Growable, Region};
use wasmtime::{Caller, Engine, Func, FuncType, LinearMemory, Memory, MemoryCreator, MemoryRequest, Module, SharedMemory, Store, ValRaw};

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

/// The module that `code` is, which `vela build` made.
pub(super) fn deserialize(engine: &Engine, code: &'static [u8]) -> wasmtime::Result<Module> {
    // SAFETY: `code` is machine code that is run as it is. Its one source is [super::ahead], which
    // takes it from the list of this executable's own application: our build wrote it there with
    // `Engine::precompile_module`, and what a program hands over is never looked at here. Who could
    // write other bytes into the file can write its machine code as well. wasmtime checks that the
    // version and the settings are those of this one.
    unsafe { Module::deserialize(engine, code) }
}

/// [Func::call] of a function whose parameters and results are numbers, with its arguments in
/// `values`, where its result is left.
pub(super) fn call_numbers(store: &mut Store<()>, func: &Func, values: &mut [ValRaw]) -> wasmtime::Result<()> {
    // SAFETY: the caller made `values` of the types that `func` says it has, with room for its
    // parameters and for its results. No value is a reference, so none has to be of this store.
    unsafe { func.call_unchecked(store, values) }
}

/// A function of the host for an import of type `ty`, whose parameters and results are numbers.
pub(super) fn host_numbers(
    store: &mut Store<()>,
    ty: FuncType,
    call: impl Fn(Caller<'_, ()>, &mut [MaybeUninit<ValRaw>]) -> wasmtime::Result<()> + Send + Sync + 'static,
) -> Func {
    // SAFETY: `call` is [super::import_numbers]'s, which reads the parameters and writes the
    // results as `ty` has them.
    unsafe { Func::new_unchecked(store, ty, call) }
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
