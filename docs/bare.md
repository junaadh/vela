# Without a runtime

`vela build kernels.ts --no-runtime` makes a library for C of what a file exports. There is nothing of Vela in
it: no collector, no interpreter, no Node. Added 2027-01-01.

```ts
// mean.ts
import type { usize } from 'vela:ffi';

export function mean(values: Float64Array, count: usize): number {
  let total = 0;
  for (let i = 0; i < count; i++) total += values[i]!;
  return total / count;
}
```

```sh
vela build mean.ts --no-runtime     # libmean.a and mean.h
```

```c
double mean(const double *values, size_t values_length, size_t count);
```

`--output` says what is made by its end: `.a`, `.o`, `.so` or `.dylib`, or `.c` for the C itself. The header is beside
it. The system's C compiler does the work (`$CC`, or `cc`), and on Linux a program that uses the library is linked
with `-lm`.

## The same results

The same file runs in Vela and in Node, and a function gives the same there, to the last bit. So:

- A `number` is an `f64`. What is a whole number in a known range (a loop's counter, a length, an `i32`) is kept as
  an integer, where that gives the same.
- An element that is not there reads as `NaN`, and as 0 after `| 0`; a write to it does nothing. An array goes with its
  length, and every index is checked, unless the loop shows that it is there (`i < values.length`).
- A number becomes an `i32`, `u32` or `u8` only where the code says how: `(a + b) | 0`, `>>> 0`, `& 255`. An `f32` is
  made by `Math.fround`.

What C gives a function is taken to be of its type, and a pointer to have the length that is given with it.

## What there is

| | |
| --- | --- |
| Types | `number`, `boolean`, `void`; `f64`, `f32`, `i8` to `i32`, `u8` to `u32`, `usize` of `vela:ffi`; typed arrays but those of bigints; names for these (`type Id = u32`) |
| Functions | with the types of all parameters and of the result; also `const f = (a: number): number => ...`; of other files and packages, by `import` |
| Statements | `let`, `const`, `if`, `for`, `while`, `do`, `break`, `continue`, labels, `return` |
| `Math` | `sqrt`, `abs`, `floor`, `ceil`, `trunc`, `round`, `min`, `max`, `fround`, `imul`, `clz32`, and the constants |
| Memory | arrays that the caller gives; `new Float64Array(16)` of a known size, on the stack, 64 KiB a function at most |

All else is refused with its place: `any`, strings, objects and classes, growing arrays, closures, `async`, errors,
modules of Node, and variables outside functions. Not there yet, and possible: `switch`, `Math.sin` and the like (they
have to give what Node gives), `**`, 64-bit integers, classes with fields of fixed types, and a setting for it in
`build.ts`.
