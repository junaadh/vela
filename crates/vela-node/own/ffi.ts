// `vela:ffi`: the C types that a .d.ts of C functions says, where `number` is not enough, and what
// programs without a runtime have of the machine (docs/bare.md).

import { TextEncoder } from 'node:internal/encoding';

const { ArrayPrototypePush, Error } = primordials;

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

/** A register of the hardware: each read and write of its value is done, once and in its place. */
export interface Register<T extends number | bigint> {
  value: T;
}

/** The register at an address: `register<u32>(0x09000000)`. There is one only in a program without a runtime. */
export function register<T extends number | bigint>(address: number | bigint): Register<T> {
  throw new Error(`register(${address}): only a program without a runtime can have the hardware to itself`);
}

/** The bytes of a text, in UTF-8. */
export function bytes(text: string): Uint8Array {
  return new TextEncoder().encode(text);
}

/** So many new objects of a class without a constructor, as `objects(Page, 256)`: in a program without a runtime
 * one after another in memory. */
export function objects<T>(of: new () => T, count: number): readonly T[] {
  const made: T[] = [];
  for (let i = 0; i < count; i++) ArrayPrototypePush(made, new of());
  return made;
}

/** A value that others change too, as what handles an interrupt: each read and write of it is done. */
export function shared<T extends number | bigint>(first: T): Register<T> {
  return { value: first };
}

const exported = { register, bytes, objects, shared };
export { exported as 'module.exports' };
export default exported;
