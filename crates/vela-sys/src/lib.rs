//! The system calls behind Node's `os` module, made as libuv makes them (`uv_cpu_info`,
//! `uv_get_free_memory`, `uv_interface_addresses`, ...), so what a program sees is what
//! Node shows on the same machine. Safe functions over `libc`: the FFI stays in this
//! crate, as the VM's crates have none.
//!
//! Errors are `std::io::Error`s carrying the system's errno, as libuv's `UV__ERR(errno)`.
//!
//! On WebAssembly there is no system: what the VM needs of one (memory that grows, clocks,
//! a seed) comes from the module's own memory and from what its host gives it ([clock]).

mod atomics;
pub mod clock;
#[cfg(not(target_family = "wasm"))]
pub mod compress;
#[cfg(not(target_family = "wasm"))]
pub mod embedded;
#[cfg(not(target_family = "wasm"))]
pub mod errors;
#[cfg(not(target_family = "wasm"))]
pub mod executable;
#[cfg(not(target_family = "wasm"))]
pub mod fs;
#[cfg(not(target_family = "wasm"))]
pub mod library;
#[cfg(not(target_family = "wasm"))]
mod os;
#[cfg(not(target_family = "wasm"))]
pub mod math;
pub mod native_table;
pub mod pages;
#[cfg_attr(target_family = "wasm", path = "poller_none.rs")]
pub mod poller;
#[cfg(not(target_family = "wasm"))]
pub mod process;
#[cfg(not(target_family = "wasm"))]
pub mod random;
#[cfg(not(target_family = "wasm"))]
pub mod reactor;
pub mod region;
#[cfg_attr(target_family = "wasm", path = "shared_none.rs")]
pub mod shared;
#[cfg(not(target_family = "wasm"))]
pub mod signal;
#[cfg(not(target_family = "wasm"))]
pub mod socket;
#[cfg(not(target_family = "wasm"))]
pub mod spawn;
pub mod stack;
#[cfg(not(target_family = "wasm"))]
pub mod sqlite;
#[cfg(not(target_family = "wasm"))]
pub mod tty;
#[cfg(not(target_family = "wasm"))]
pub mod watch;

#[cfg(not(target_family = "wasm"))]
pub use os::*;
