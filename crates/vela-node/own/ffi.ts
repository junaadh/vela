// `vela:ffi`: the C types that a .d.ts of C functions says, where `number` is not enough. Types only.

export type i8 = number;
export type u8 = number;
export type i16 = number;
export type u16 = number;
export type i32 = number;
export type u32 = number;
export type i64 = bigint;
export type u64 = bigint;
export type isize = number;
export type usize = number;
export type f32 = number;
export type f64 = number;

declare const pointee: unique symbol;

/** A `Name *` of C, which JavaScript can only pass back: nothing else is one. */
export interface Ptr<Name extends string> {
  readonly [pointee]: Name;
}
