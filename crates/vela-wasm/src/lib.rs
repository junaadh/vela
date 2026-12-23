//! Vela for a web page or a worker: a raw C interface, with no JavaScript glue.
//!
//! A program runs to its end or to a top-level `await` that waits. What it tells the page
//! are effects, recorded as it runs and given back as JSON when it stops; a function it
//! hands over stays callable by its id until it is released or another program runs. So a
//! promise can wait for the page, and a later call settles it.
//!
//! Text is UTF-8 in this module's memory, from [vela_alloc]. The README has the formats.

pub mod runtime;

use runtime::{Runtime, View};

/// The largest buffer [vela_alloc] gives.
const MOST: usize = 16 << 20;

/// A runtime, and what its last call gave.
pub struct Handle {
    runtime: Runtime,
    out: String,
}

/// `len` bytes for the caller to write, or null.
#[unsafe(no_mangle)]
pub extern "C" fn vela_alloc(len: usize) -> *mut u8 {
    if len > MOST {
        return std::ptr::null_mut();
    }
    let mut bytes: Vec<u8> = Vec::new();
    if bytes.try_reserve_exact(len.max(1)).is_err() {
        return std::ptr::null_mut();
    }
    bytes.resize(len.max(1), 0);
    Box::into_raw(bytes.into_boxed_slice()).cast()
}

/// # Safety
/// `ptr` is from [vela_alloc] with this `len`, and freed once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vela_dealloc(ptr: *mut u8, len: usize) {
    if !ptr.is_null() {
        // SAFETY: the caller's contract: this is the box `vela_alloc` made.
        drop(unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(ptr, len.max(1))) });
    }
}

/// # Safety
/// The `len` bytes at `ptr` stay as they are for the call.
unsafe fn text<'a>(ptr: *const u8, len: usize) -> std::borrow::Cow<'a, str> {
    if ptr.is_null() || len == 0 {
        return "".into();
    }
    // SAFETY: the caller's contract.
    String::from_utf8_lossy(unsafe { std::slice::from_raw_parts(ptr, len) })
}

/// A runtime with the configuration (JSON) at `ptr`, or null when it is not one.
///
/// # Safety
/// As for every text here: `len` bytes at `ptr`, unchanged during the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vela_new(ptr: *const u8, len: usize) -> *mut Handle {
    // SAFETY: the caller's contract.
    match Runtime::new(&unsafe { text(ptr, len) }) {
        Ok(runtime) => Box::into_raw(Box::new(Handle { runtime, out: String::new() })),
        Err(_) => std::ptr::null_mut(),
    }
}

/// # Safety
/// `handle` is from [vela_new], and freed once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vela_free(handle: *mut Handle) {
    if !handle.is_null() {
        // SAFETY: the caller's contract.
        drop(unsafe { Box::from_raw(handle) });
    }
}

impl Handle {
    fn give(&mut self, out: String) -> usize {
        self.out = out;
        self.out.len()
    }
}

/// Runs a program: the length of its result.
///
/// # Safety
/// `handle` is from [vela_new] and not freed; the texts are as for [vela_new].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vela_run(handle: *mut Handle, source: *const u8, source_len: usize, input: *const u8, input_len: usize) -> usize {
    // SAFETY: the caller's contract.
    let (handle, source, input) = unsafe { (&mut *handle, text(source, source_len), text(input, input_len)) };
    let out = handle.runtime.run(&source, &input);
    handle.give(out)
}

/// Calls a callback of the last program: the length of its result.
///
/// # Safety
/// As for [vela_run].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vela_dispatch(
    handle: *mut Handle,
    callback: u32,
    input: *const u8,
    input_len: usize,
    args: *const u8,
    args_len: usize,
) -> usize {
    // SAFETY: the caller's contract.
    let (handle, input, args) = unsafe { (&mut *handle, text(input, input_len), text(args, args_len)) };
    let out = handle.runtime.dispatch(callback, &input, if args.is_empty() { "[]" } else { &args });
    handle.give(out)
}

/// Forgets a callback.
///
/// # Safety
/// As for [vela_run].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vela_release(handle: *mut Handle, callback: u32) {
    // SAFETY: the caller's contract.
    unsafe { &mut *handle }.runtime.release(callback);
}

/// What a program compiles to: 0 its IR, 1 its bytecode, 2 its lints.
///
/// # Safety
/// As for [vela_run].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vela_inspect(handle: *mut Handle, source: *const u8, source_len: usize, view: u32) -> usize {
    // SAFETY: the caller's contract.
    let (handle, source) = unsafe { (&mut *handle, text(source, source_len)) };
    let view = match view {
        0 => View::Ir,
        1 => View::Bytecode,
        _ => View::Lints,
    };
    let out = handle.runtime.inspect(&source, view);
    handle.give(out)
}

/// Where the last result is, until the next call.
///
/// # Safety
/// As for [vela_run].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vela_out_ptr(handle: *const Handle) -> *const u8 {
    // SAFETY: the caller's contract.
    unsafe { &*handle }.out.as_ptr()
}
