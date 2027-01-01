# C functions

A `.d.ts` says in TypeScript what a package's C has. The C compiler checks it against the header, and
a wrong signature stops the build.

```ts
// native/gpu.d.ts
import type { f32, usize, Ptr } from 'vela:ffi';
export function open(): Ptr<'Device'> | null;
export function sum(device: Ptr<'Device'>, values: Float32Array, count: usize): f32;
```

## What the file may have

- `import type { ... } from 'vela:ffi'`, renamed with `as` if wanted.
- `export function name(a: T, b: T): R;`, also as `export declare function`. The name is the C function's.
- Comments.

Nothing else. Optional and rest parameters, generics, overloads, `async`, callbacks and objects are
refused, and all that is wrong is reported at once.

## Types

| TypeScript | C |
|---|---|
| `boolean` | `bool` |
| `number`, `f64` | `double` |
| `f32` | `float` |
| `i8`, `u8`, `i16`, `u16`, `i32`, `u32` | `int8_t` to `uint32_t` |
| `i64`, `u64` (`bigint`s) | `int64_t`, `uint64_t`, or `long` of the same sign |
| `isize`, `usize` | `ptrdiff_t` (`ssize_t`), `size_t` |
| `string` | `const char *`; a result may be `char *` too |
| `Uint8Array` and the other typed arrays, of a parameter | a pointer to the element or `void`, `const` or not; bytes also `char` |
| `Ptr<'Device'>` | `Device *` or `const Device *`; without a typedef `Device`, `struct Device` |
| `void`, of a result | `void` |

A C `enum` is the integer the compiler makes of it: `u32` if none of its values is negative, `i32` if
one is (and `u8` or another size where the header or a flag says so). The same size with the other sign is
refused.

`| null` can be added to a string, a typed array and a `Ptr`. `bigint` alone is refused: say `i64` or
`u64`. `Float16Array` has no C type here.

## The library

Each native module becomes one shared library that exports the functions of its `.d.ts`. A function
must be in it: in a source, in an object file or in a static library. One that only a shared library has
needs a small C function around it.

| Field | |
|---|---|
| `header` | what the `.d.ts` is checked against |
| `sources` | `.c`, `.m`, `.S` and `.s` files; a file's name can have `*` |
| `link` | `libraries`, `frameworks` (a name, or `{ name, path, weak }`), `pkgConfig`, `objects`, `searchPaths`, `script` (Linux only), `args` |
| `level` | `none` (`-O0`), `speed` (`-O3`) or `size` (`-Os`) |
| `lto`, `strip` | for the library |
| `flags` | more for the C compiler |
| `macos`, `linux` | the same fields for one system: lists are joined, the common part first, and of single values the system's wins |

The compiler is `$CC`, else `cc`; `pkg-config` is `$PKG_CONFIG`. A source is compiled again when it, a
header it read, a flag or the compiler's version has changed.
