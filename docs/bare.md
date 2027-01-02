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

So that the C compiler can do many elements at once, a loop that counts to what stays the same (`i < n`) is two in C:
first as far as all arrays that it has `[i]` of have an element, where nothing is checked, and then the rest. So is the
innermost of several for an index that goes up evenly with its counter, as `pixels[(y * w + x) * 4 + 1]`, also by way of
a `const` in the loop: the first and the last are looked at once, before it. The array and the numbers can be fields of
an object, `this.pixels[y * this.width + x]`, if neither the loop nor a function that it calls gives a field of that
name another value (one of C's may). A function or a method that is one expression, or an `if` and a few `const`s before
one, is put in the place of its calls first, so `this.at(x, y)` costs no more than what it does. With
`f32`s, JavaScript counts in 64 bits and rounds what is stored, which is slower than 32 bits all along. Where that is
enough, `Math.fround` around each step says so, and gives the same in Node:

```ts
for (let i = 0; i < out.length; i++) out[i] = out[i]! + Math.fround(x[i]! * k);
```

A loop from `Math.floor(x)` counts in fractions, as that can be `NaN`. `Math.floor(x) | 0` is a whole number, and an index
made of it too.

What C gives a function is taken to be of its type, and a pointer to have the length that is given with it, of
2^33 elements at most, as in Node.

## Arrays

An array is a typed array, of a size that is known when it is built, or with what is in it:

```ts
const PRIMES = new Uint8Array([2, 3, 5, 7]);     // in the program's file

export function weigh(values: Float64Array): number {
  const [first, second] = values;                // values[0] and values[1]
  let total = first! - second!;
  for (const value of values) total += value;    // counts, and nothing is made for it
  for (const row of new Uint8Array([1, 2])) total += sum(values.subarray(row * 8, (row + 1) * 8));
  return total + sum(new Float64Array([0.5, total]));
}
```

`values.subarray(from, to)` is the same memory by another name, with its own length: a row of a picture, or the part of a
buffer that is filled. What is made where it is given to a function needs no name, as in `print(bytes('hello\n'))`. If the
function does not write to it and its values are known, it is in the program's file and costs nothing. Outside functions
all values are written there, as no code runs for them before the program starts.

## Objects

A class whose fields have types that are known is a structure of C, its fields in their order:

```ts
import { objects } from 'vela:ffi';
import type { u16, u32 } from 'vela:ffi';

export class Page {
  address: u32 = 0;
  owner: u16 = 0;
  used = false;
  marks = new Uint8Array(16);      // in the object itself, and so is `new Point()`

  take(owner: u16): void { this.owner = owner; this.used = true; }
}

const pages = objects(Page, 256);  // 256 of them, one after another in memory

export function first(): u32 { return pages[0]!.address; }
export function clear(page: Page): void { page.used = false; }   // void clear(Page *page);
```

As in JavaScript, a name is of the object and not of a copy: `const page = pages[3]!` changes the one in the table.
What is not there in JavaScript would throw, and here the program stops (`pages[256]!.used`).

Nothing keeps objects, so they stay where they are made. `new Page()` and `new Uint32Array(16)` in a function are on its
stack, and outside functions they are there from the start and for good. What has only zeros at first takes no room in the
file, and an object with one other value is there with all of its arrays. `[new Point(), new Point(3)]` is a table too, and
`const { x, y } = point` and `for (const point of points)` read one. An object
cannot be returned, put into another, or named anew by `let`: fill one that the caller gives. A table that `objects`
makes is of a class without a constructor, and so is an object outside functions, since nothing runs there when a program starts. Classes
that extend others, getters, static and private members are not there.

In Node a program that imports values of `vela:ffi` (`objects`, `bytes`) does not run; in Vela it does.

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

With `optimize.runtime` of `none`, the executables of the package have no runtime either. One can be all TypeScript: it
starts at the `main` that its main file exports. What the system's library of C has is declared, and called:

```ts
import { bytes } from 'vela:ffi';
import type { i32 } from 'vela:ffi';

declare function write(file: i32, text: Uint8Array): void;   // of C: an array goes with its length

export function main(): i32 {
  write(1, bytes('hello\n'));
  return 0;
}
```

```ts
export default defineBuild({
  optimize: { runtime: 'none' },
  executables: { hello: { main: 'src/main.ts' } },   // dist/hello
});
```

[examples/cube](../examples/cube) is such a program, which draws a cube that turns. It is 50 KB, and what it prints is to
the last byte what Node prints for the same files.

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
C. The compiler has to be one for other machines: `cc` or `clang` when that is clang, or what `CC` names, such as
`aarch64-none-elf-gcc`. For ARM a kernel that has not mapped its memory needs `-mstrict-align` among its `flags`. The linker is `$LD`, `ld.lld`, or the one that Rust
brings along. A program that has only whole numbers has no instruction for fractions in it, which
`-mgeneral-regs-only` makes sure of: an `i32` is one, and a `let` that is given other values is a `number`, so a
fraction, unless its type says more. With such a flag, the build refuses a program that has fractions, and shows where they come from.

```ts
import { bytes, register } from 'vela:ffi';
import type { u32 } from 'vela:ffi';

const DATA = register<u32>(0x09000000);     // a register of the hardware, by its address
DATA.value = 65;                            // written once, here
const hello = bytes('hello\n');            // a text, as a Uint8Array
```

Each read and write of a register's `value` is done, once and in its order. 

What C or assembly has is declared, and linked with the program by its name; `program.h` has what TypeScript exports to
them. What an interrupt changes while other code looks is `shared`, outside functions: as with a register, each read and
write is done.

```ts
declare function wait(): void;              // in boot.S: wfi, ret
const ticks = shared<u32>(0);

export function interrupt(): void { ticks.value = (ticks.value + 1) >>> 0; }   // called by boot.S
export function sleep(until: u32): void { while (ticks.value < until) wait(); }
```

An array or an object is not so: code that loops until an interrupt changes one may loop for ever. Assembly keeps the
registers around a call for an interrupt.

One program for several machines is an executable for each, with `conditions`, and `imports` in `package.json` for
what differs:

```json
"imports": { "#machine": { "x86": "./src/x86.ts", "default": "./src/arm.ts" } }
```

With `conditions: ['x86']`, `import { put } from '#machine'` is of `src/x86.ts`, and the other file is not in it.

[examples/kernel](../examples/kernel) has all of this, for 64-bit ARM and for a PC: it boots, writes to the serial port,
keeps a table of pages, is woken by the clock, and switches the machine off.

## What there is

| | |
| --- | --- |
| Types | `number`, `boolean`, `void`; `f64`, `f32`, `i8` to `i64`, `u8` to `u64`, `usize` of `vela:ffi`; typed arrays; names for these (`type Id = u32`) |
| Functions | with the types of all parameters and of the result; also `const f = (a: number): number => ...`; of other files and packages, by `import` |
| Statements | `let`, `const`, `if`, `for`, `while`, `do`, `for...of` over arrays and tables, `switch` over numbers, `break`, `continue`, labels, `return`; `const [a, b] = values` and `const { x, y } = point` |
| Classes | fields of numbers, `boolean`, typed arrays of a known size and other objects; a constructor; methods |
| `Math` | all but `random`, and `**`: as in Node to the last bit, also `sin`, `exp` and the like (below) |
| Memory | arrays that the caller gives, and parts of them by `subarray`; `new Float64Array(16)` of a known size, `new Uint8Array([1, 2])`, `bytes('text')`, objects and tables of them: on the stack, 64 KiB a function at most, or outside functions |

All else is refused with its place: `any`, strings, objects that are not of a class, growing arrays, closures, `async`,
errors, modules of Node, and `let` outside functions.

**64 bits.** An `i64` and a `u64` are `bigint`s, as in C libraries ([ffi.md](ffi.md)), and here one integer of the
processor. A `bigint` in JavaScript has as many bits as it needs, so the code says where it has 64:

```ts
import type { u64 } from 'vela:ffi';

export function hash(bytes: Uint8Array): u64 {
  let sum: u64 = 0xcbf29ce484222325n;
  for (let i = 0; i < bytes.length; i++) sum = BigInt.asUintN(64, (sum ^ BigInt(bytes[i]!)) * 0x100000001b3n);
  return sum;
}
```

`BigInt.asUintN(64, ...)` and `BigInt.asIntN(64, ...)` keep the last 64 bits, and cost nothing. Without them
`total += 1n` is for a `u64` too: when 64 bits do not hold what one `+`, `-` or `*` gives, the program stops, where
JavaScript would go on with more bits. It stops too for a `/` or `%` by `0n`, and for an element that is read where
an array of bigints has none, as JavaScript throws for these. A longer expression that may need more bits is refused.
`Number(...)` and `BigInt(...)` make one of the other; `Number(x & 0xffffffffn)` is a whole number.

**`Math`.** `sin`, `exp`, `log` and the others are V8's own functions, in C, and only those that are used are in the
library. For `**` and `Math.pow` Node asks the system's library of C, and so does the library made here: link it with
`-lm` where the system needs that. With a `target` there is none, and `**` gives the nearest number, which can be
another than Node's in the last bit.
