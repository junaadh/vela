//! `libvela_runtime.a`: all of Vela with a C `main`, for a linker that puts a program's own objects,
//! C libraries and frameworks beside it.
#![feature(exitcode_exit_method)]

use std::ffi::{c_char, c_int};

/// The arguments are read from the system, as Rust's own start does.
#[unsafe(no_mangle)]
extern "C" fn main(_count: c_int, _values: *const *const c_char) -> c_int {
    vela::cli::main().exit_process()
}
