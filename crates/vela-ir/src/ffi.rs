//! C functions as a program declares them: what the front end reads from a `.d.ts`, what the C compiler
//! checks, and what a call is compiled from.

use serde::{Deserialize, Serialize};

/// A C type, by the TypeScript type that stands for it. Those in `vela:ffi` say more than `number`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Type {
    /// `void`, of a result alone.
    Void,
    /// `boolean`: C's `bool`.
    Bool,
    /// `i8` to `u32`, numbers. One that does not fit, or has a fraction, is a `RangeError`.
    I8,
    U8,
    I16,
    U16,
    I32,
    U32,
    /// `i64` and `u64`, which are `bigint`s.
    I64,
    U64,
    /// `isize` and `usize`, numbers: a safe integer going in, and coming out a `RangeError` if it is none.
    Isize,
    Usize,
    F32,
    /// `f64`, and plain `number`.
    F64,
    /// `string`: `const char *`, UTF-8 that ends with a zero, copied both ways. With `| null` it may be
    /// a null pointer. A string with a zero in it is a `TypeError`.
    Text { nullable: bool },
    /// A typed array: a pointer to its first element, lent for the call. Of a parameter alone.
    View { element: Element, nullable: bool },
    /// `Ptr<'Device'>`: `Device *`, which JavaScript can only pass back.
    Pointer { to: String, nullable: bool },
}

/// What a typed array has, by its class.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Element {
    I8,
    U8,
    /// `Uint8ClampedArray`, `uint8_t` too.
    U8Clamped,
    I16,
    U16,
    I32,
    U32,
    I64,
    U64,
    F32,
    F64,
}

/// `export function sum(values: Float32Array, count: usize): f32;`
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Signature {
    /// Its name, in C too.
    pub name: String,
    pub parameters: Vec<Parameter>,
    pub result: Type,
    /// The line of the declaration, from 1, for what is said of it.
    pub line: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Parameter {
    pub name: String,
    pub of: Type,
}
