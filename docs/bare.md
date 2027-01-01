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

What C gives a function is taken to be of its type, and a pointer to have the length that is given with it, of
2^33 elements at most, as in Node.

## In a package

`optimize.runtime` of `none` makes a package's library so. Its main file is the TypeScript that `exports` names, or
`library.main`:

```ts
export default defineBuild({
  optimize: { runtime: 'none' },
  library: { output: ['dist/libmath.a', 'dist/libmath.dylib'] },   // dist/lib<name>.a if not said
});
```

Other packages import it as any other (`import { mean } from '@acme/math'`). Run from source, that is its
TypeScript; an executable that `vela build` makes has its machine code in place of that, and is given its constants.
`any` in the importing code can give it what is not of its types: that is a `TypeError`.

## A program, or a kernel

With `sources`, `entry` or `target`, an executable is its TypeScript functions and C or assembly, which starts it and
calls them by the names they are exported by (`#include "program.h"` has them):

```ts
export default defineBuild({
  optimize: { runtime: 'none' },
  executables: {
    kernel: {
      main: 'src/kernel.ts',
      sources: ['boot/*.S'],
      entry: '_start',
      target: 'aarch64-none-elf',
      link: { script: 'boot/kernel.ld' },
      flags: ['-mgeneral-regs-only'],
    },
  },
});
```

With a `target` there is no operating system under it, and nothing is taken from one: not a header, not a library of
C. The compiler has to be one for other machines (clang), and the linker is `$LD`, `ld.lld`, or the one that Rust
brings along. A program that has only whole numbers has no instruction for fractions in it, which
`-mgeneral-regs-only` makes sure of: an `i32` is one, and a `let` that is given other values is a `number`, so a
fraction, unless its type says more.

```ts
import { bytes, register } from 'vela:ffi';
import type { u32 } from 'vela:ffi';

const DATA = register<u32>(0x09000000);     // a register of the hardware, by its address
DATA.value = 65;                            // written once, here
const hello = bytes('hello\n');            // a text, as a Uint8Array
```

Each read and write of a register's `value` is done, once and in its order. [examples/kernel](../examples/kernel)
boots, writes to the serial port and switches the machine off. Interrupts come in by assembly, which calls a
function.

## What there is

| | |
| --- | --- |
| Types | `number`, `boolean`, `void`; `f64`, `f32`, `i8` to `i32`, `u8` to `u32`, `usize` of `vela:ffi`; typed arrays but those of bigints; names for these (`type Id = u32`) |
| Functions | with the types of all parameters and of the result; also `const f = (a: number): number => ...`; of other files and packages, by `import` |
| Statements | `let`, `const`, `if`, `for`, `while`, `do`, `break`, `continue`, labels, `return` |
| `Math` | `sqrt`, `abs`, `floor`, `ceil`, `trunc`, `round`, `min`, `max`, `fround`, `imul`, `clz32`, and the constants |
| Memory | arrays that the caller gives; `new Float64Array(16)` of a known size and `bytes('text')`, on the stack, 64 KiB a function at most |

All else is refused with its place: `any`, strings, objects and classes, growing arrays, closures, `async`, errors,
modules of Node, and variables outside functions. Not there yet, and possible: `switch`, `Math.sin` and the like (they
have to give what Node gives), `**`, 64-bit integers, and classes with fields of fixed types.
