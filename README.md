# Vela

**TypeScript, from a script to a kernel.** Vela is a runtime written in Rust that runs TypeScript and JavaScript as Node.js does, and builds the same files into machine code, down to programs with no runtime in them at all.

- **Run it:** `vela app.ts` starts in 11 ms, with Node 26's built-in modules and your `node_modules`.
- **Ship it:** `vela build app.ts` makes one executable that needs nothing else.
- **Take the runtime away:** `vela build mean.ts --no-runtime` makes a C library of 936 bytes. The same way makes a 50 KB program, or a 10 KB kernel that boots in QEMU.

```ts
// notes.ts
import { DatabaseSync } from "node:sqlite";

const db = new DatabaseSync(":memory:");
db.exec("CREATE TABLE notes (id INTEGER PRIMARY KEY, text TEXT NOT NULL, stars INTEGER)");

const add = db.prepare("INSERT INTO notes (text, stars) VALUES (?, ?)");
add.run("Write the README", 5);
add.run("Take a break", 3);

db.function("shout", (text) => String(text).toUpperCase() + "!");
for (const row of db.prepare("SELECT shout(text) AS text FROM notes WHERE stars > ?").iterate(4)) {
  console.log(row.text);
}
```

```console
$ vela notes.ts
WRITE THE README!
$ vela build notes.ts -o notes && ./notes
WRITE THE README!
```

> [!NOTE]
> Vela is experimental, at version 0.1.0. It runs real tools and servers, but it is not a drop-in replacement for Node.js yet. Beating Node on speed is in progress: Vela starts faster, and code built without a runtime can already be faster, while Node still leads on long computations. See [Compatibility](#compatibility) and [Performance](#performance).

**Contents:** [The idea](#the-idea) · [Why Vela](#why-vela) · [Install](#install) · [Run programs](#run-programs) · [Examples](#examples) · [Errors and lints](#errors-and-lints) · [Single executables](#single-executables) · [Build files](#build-files) · [Without a runtime](#without-a-runtime) · [REPL](#repl) · [Embed in Rust](#embed-in-rust) · [Compatibility](#compatibility) · [Performance](#performance) · [How it works](#how-it-works) · [Development](#development) · [Documentation](#documentation)

## The idea

Languages make you choose early. A scripting language is quick to write, and its engine goes wherever the program goes. A systems language gives you small, fast programs, and you write everything in it, with a build before the first run. When a script outgrows the first kind, the slow part is rewritten in the second.

TypeScript already says most of what a compiler needs to know: this is a number, this is a `Float64Array`, this class has these fields. Most tools throw that away before the program runs. Vela keeps it, and lets you decide **how much runtime each part of a program carries**, late, one package at a time, and without rewriting it:

| Step | You write | What runs | For |
|---|---|---|---|
| **1. Script** | `vela app.ts` | The interpreter at once, and machine code of what gets hot | Developing, tools, servers |
| **2. Executable** | `vela build app.ts` | The same, in one file | Shipping |
| **3. Native** | `vela build app.ts --native` | Machine code from the start, and the interpreter for the rest | No warming up |
| **4. No runtime** | `vela build lib.ts --no-runtime` | Only your functions: no interpreter, no garbage collector | Hot loops, C libraries, small programs, kernels |

Here is one file on the first step and on the last. It turns a picture of 1920 by 1080 grey:

```ts
// grey.ts
import type { usize } from "vela:ffi";

export function grey(pixels: Uint8Array, count: usize): void {
  for (let i = 0; i < count; i++) {
    const light = (pixels[i * 4]! * 77 + pixels[i * 4 + 1]! * 150 + pixels[i * 4 + 2]! * 29) >> 8;
    pixels[i * 4] = light;
    pixels[i * 4 + 1] = light;
    pixels[i * 4 + 2] = light;
  }
}
```

| | First call | Best of 40 |
|---|---:|---:|
| Run from source by Vela | 11.2 ms | 7.4 ms |
| Run from source by Node 26 | 2.6 ms | 2.1 ms |
| **Built by Vela with no runtime**, called from a TypeScript program | **0.9 ms** | **0.8 ms** |

The picture is the same in all three, byte for byte. That is the rule on every step: **building changes the speed and the size, never the answer.** What the last step cannot compile, such as `any`, closures or `async`, it refuses with the place in your code. It does not quietly mean something else, so a file like this one stays ordinary TypeScript that Node runs too. ([The guide](docs/bare.md) names the one exception: the last bit of `**` on a machine with no operating system.)

The parts exist elsewhere. There are compilers that make native code of JavaScript or TypeScript, and runtimes that pack themselves into an executable. What Vela adds is the whole way in one tool: start as a script, keep npm and Node's modules, and take the runtime away from the parts that do not need it.

## Why Vela

- **TypeScript without a build step.** `.ts`, `.tsx` and `.jsx` run as they are, including enums, namespaces and parameter properties, which Node's type stripping refuses.
- **Node's library.** The `node:*` modules are ports of Node 26.12.1's own sources, and are checked against Node's own tests.
- **Types make code faster, never different.** Annotations and inference choose specialized instructions. Guards check them, so a wrong type costs speed and does not change the result.
- **No runtime where you want none.** A strict part of TypeScript compiles to C libraries and programs of a few KB, which are called from TypeScript, C, Python or a boot loader.
- **Problems are explained.** Errors show the source, and mistakes the compiler can see are lints in the style of Clippy.
- **One file to ship.** `vela build` puts a program, its dependencies, its bytecode and Vela itself in one executable.
- **Builds in TypeScript.** A `build.ts` has the options, steps and C libraries of a package, and Vela calls the C without an addon.
- **Made to be embedded.** Rust functions, structs and classes become JavaScript modules, with generated `.d.ts` files, execution limits and an event loop the host can drive.

## Install

Vela is built from source. You need [rustup](https://rustup.rs), which installs the nightly toolchain pinned in [rust-toolchain.toml](rust-toolchain.toml), and a C compiler, which builds the SQLite inside `node:sqlite` and the C libraries of your own build files.

```sh
git clone https://github.com/junaadh/vela.git
cd vela
cargo install --path crates/vela

vela --version
```

This installs `vela`, `velax` (short for `vela x`) and `velac` (short for `vela build`). Development happens on macOS on Apple silicon. Linux has code of its own for system calls and native addons, but gets less testing. The default macOS build needs macOS 12 or later; set `MACOSX_DEPLOYMENT_TARGET` when building for an older one.

For completions in your shell:

```sh
vela completions zsh > ~/.zfunc/_vela
```

## Run programs

| Command | What it does |
|---|---|
| `vela app.ts one two` | Runs a file; what follows it goes to the program |
| `vela run app.ts -- one two` | The same, with compiler lints shown |
| `vela run dev` | Runs the `dev` script of the nearest `package.json`. `vela dev` does too, where Vela has no command of that name: `vela build` is Vela's own, `vela run build` the script |
| `vela x vite --version` | Runs a binary from `node_modules/.bin` |
| `vela --test` | Runs test files with Node's test runner |
| `vela --watch server.ts` | Runs again when a loaded file changes |
| `vela -p "1 + 2"` | Evaluates code and prints the result |
| `vela build app.ts -o app` | Makes one executable; `velac app.ts -o app` for short |
| `vela build lib.ts --no-runtime` | Makes a library for C with nothing of Vela in it |
| `vela repl` | Starts an interactive session |

Vela does not install packages: use npm, pnpm, Yarn or Bun for that. In scripts and binaries that Vela starts, `node` is Vela, so tools with a `#!/usr/bin/env node` line run on it too.

Many of Node's options work as they do there, among them `--import`, `--require`, `--env-file`, `--conditions`, `--permission` and `--enable-source-maps`. `vela --help` lists them all, and the [language guide](docs/language.md#node-command-line-options) gives their limits.

### Choose the version to follow

Vela can follow an older Node or TypeScript. It takes the version from `package.json`:

```json
{
  "vela": { "node": "22", "typescript": "5.4" }
}
```

Without that it uses `engines.node` and the `typescript` dependency, then what the workspace's root `package.json` says, then the latest it knows. `vela run --node 18 app.ts` overrides them. An API that release did not have is then missing here too:

```console
$ vela run --node 18 app.ts
TypeError: Object.groupBy is not a function
```

## Examples

### An HTTP server

```ts
// server.ts
import { createServer } from "node:http";

const server = createServer(async (req, res) => {
  const url = new URL(req.url ?? "/", "http://localhost");
  if (url.pathname === "/hello") {
    res.setHeader("content-type", "application/json");
    res.end(JSON.stringify({ hello: url.searchParams.get("name") ?? "world" }));
    return;
  }
  res.writeHead(404).end("not found\n");
});

server.listen(3000, () => console.log("http://localhost:3000"));
```

```console
$ vela server.ts
http://localhost:3000
$ curl "localhost:3000/hello?name=Vela"
{"hello":"Vela"}
```

### Tests

```ts
// cart.ts
export const total = (prices: number[]): number => prices.reduce((sum, p) => sum + p, 0);
```

```ts
// cart.test.ts
import { describe, it } from "node:test";
import assert from "node:assert/strict";
import { total } from "./cart.ts";

describe("total", () => {
  it("adds prices", () => assert.equal(total([2, 3, 5]), 10));
  it("is zero for an empty cart", () => assert.equal(total([]), 0));
});
```

```console
$ vela --test cart.test.ts
▶ total
  ✔ adds prices (0.219291ms)
  ✔ is zero for an empty cart (0.068416ms)
✔ total (0.449041ms)
```

### Worker threads

```ts
// primes.ts
import { Worker, isMainThread, parentPort, workerData } from "node:worker_threads";

if (isMainThread) {
  const ranges = [[2, 50_000], [50_000, 100_000]];
  const counts = await Promise.all(ranges.map((range) => new Promise<number>((resolve, reject) => {
    const worker = new Worker(new URL(import.meta.url), { workerData: range });
    worker.once("message", resolve);
    worker.once("error", reject);
  })));
  console.log(counts, counts.reduce((a, b) => a + b));
} else {
  const [from, to] = workerData as [number, number];
  let count = 0;
  for (let n = from; n < to; n++) {
    let prime = true;
    for (let d = 2; d * d <= n; d++) if (n % d === 0) { prime = false; break; }
    if (prime) count++;
  }
  parentPort!.postMessage(count);
}
```

```console
$ vela primes.ts
[ 5133, 4459 ] 9592
```

Each worker is a process of its own. `SharedArrayBuffer`, `Atomics`, message ports and `BroadcastChannel` work between them.

### Streams, compression and hashing

```ts
// pipe.ts
import { createReadStream, createWriteStream } from "node:fs";
import { readFile, writeFile } from "node:fs/promises";
import { pipeline } from "node:stream/promises";
import { createGzip, gunzipSync } from "node:zlib";
import { createHash } from "node:crypto";

await writeFile("log.txt", "line\n".repeat(10_000));
await pipeline(createReadStream("log.txt"), createGzip(), createWriteStream("log.txt.gz"));

const packed = await readFile("log.txt.gz");
const digest = createHash("sha256").update(gunzipSync(packed)).digest("hex");
console.log(packed.length < 1_000, digest.slice(0, 16));
```

```console
$ vela pipe.ts
true 5f5f405775bdc97d
```

### JSX

JSX follows TypeScript's `jsx` settings in `tsconfig.json`, or the comments of a file:

```tsx
// page.tsx
/** @jsxRuntime classic */
/** @jsx h */
type Props = Record<string, unknown> | null;

function h(tag: string, props: Props, ...children: unknown[]): string {
  const attrs = Object.entries(props ?? {}).map(([k, v]) => ` ${k}="${v}"`).join("");
  return `<${tag}${attrs}>${children.flat().join("")}</${tag}>`;
}

const items = ["fast", "typed", "small"];
console.log(<ul class="list">{items.map((item) => <li>{item}</li>)}</ul>);
```

```console
$ vela page.tsx
<ul class="list"><li>fast</li><li>typed</li><li>small</li></ul>
```

### Native addons

`require` loads `.node` addons built for Node-API, whether they are written in C, C++ or Rust with napi-rs:

```js
const addon = require("./build/Release/addon.node");
```

[docs/napi.md](docs/napi.md) lists what is supported.

## Errors and lints

An uncaught error shows where it happened:

```console
$ vela crash.ts
TypeError: Cannot read properties of undefined (reading 'name')
 --> crash.ts:2:31
  |
1 | function parse(text: string) {
2 |   return JSON.parse(text).user.name;
  |                               ^^^^^
3 | }
  |
  = stack: at parse (crash.ts:2:31)
           at crash.ts:4:1
```

This is only the report: inside the program, `error.message` and `error.stack` read as they do in Node.

`vela run` also reports what the compiler can see before the code runs. These are lints: the program still starts unless you deny them.

```console
$ vela run -D warnings typo.ts
error[undeclared-name]: `totl` is not declared: a ReferenceError when this runs, unless `globalThis` has it by then
 --> typo.ts:2:13
  |
2 | console.log(totl + 1);
  |             ^^^^
  |
  = note: set by the lint settings (`-A`, `-W`, `-D`)
  = help: a similar name is in scope: `total`
```

Set levels for a project in `package.json`, or for one line in a comment:

```json
{ "vela": { "lints": { "pedantic": "warn", "loose-equality": "deny" } } }
```

```ts
// vela: allow(loose-equality)
if (input == 1) start();
```

`vela lints` prints every lint. See [docs/lints.md](docs/lints.md). Vela is not a type checker: keep `tsc` for that.

## Single executables

```console
$ vela build notes.ts -o notes
notes: 2 files, 1 KiB, and 3 KiB of bytecode
$ ./notes
WRITE THE README!
```

The executable needs neither Vela nor `node_modules` where it runs. Vela follows imports, `require`, workers made with `new URL("./worker.ts", import.meta.url)` and paths built from `import.meta.dirname`. Add anything else with `--include`:

```sh
vela build server.ts -o server --include ./public
```

An executable holds the whole runtime, so the smallest is about 60 MB. [Without a runtime](#without-a-runtime), a library can be under 1 KB and a program about 50. Node's own format works as well, with `vela --build-sea sea-config.json` and `node:sea`. [docs/sea.md](docs/sea.md) has the details and limits.

## Build files

A package can say what it builds in a `build.ts`, which `package.json` names. This one has an option, and a C library that the program imports with types:

```json
{
  "name": "stats",
  "type": "module",
  "imports": {
    "#options": "./.vela/gen/options.ts",
    "#mean": { "types": "./native/mean.d.ts", "default": "./.vela/gen/mean.js" }
  },
  "vela": { "build": "./build.ts" }
}
```

```ts
// build.ts
import { defineBuild } from "vela:build";

export default defineBuild({
  options: { trace: false },
  native: {
    "#mean": { header: "native/mean.h", sources: ["native/mean.c"] },
  },
  executables: {
    stats: { main: "src/main.ts" },
  },
});
```

```ts
// native/mean.d.ts
import type { usize } from "vela:ffi";

export function mean(values: Float64Array, count: usize): number;
```

```ts
// src/main.ts
import { trace } from "#options";
import { mean } from "#mean";

const values = new Float64Array([2, 3, 7]);
if (trace) console.log("values", values);
console.log(mean(values, values.length));
```

`native/mean.h` and `native/mean.c` are plain C: `double mean(const double *values, size_t count)`.

```console
$ vela build --release
dist/stats: 6 files, 18 KiB, and 1 KiB of bytecode
11 functions and loops as machine code, 100 KiB
$ ./dist/stats
4
```

A build file can also have:

- **Steps** that run a command or a function, and run again only when what they read has changed.
- **Generated modules**, made from files when the program is built.
- **System libraries**, macOS frameworks and linker scripts for the C.
- **Dependencies:** the packages of a workspace build in the order they need each other.

With `--release`, options are constants: code behind an option that is off is left out, with the modules only it loads. `vela build --prepare` writes the types for your editor. [docs/build.md](docs/build.md) has all of it, [docs/ffi.md](docs/ffi.md) the C types, and [examples/native-app](examples/native-app) is a complete program.

### Machine code ahead of time

`vela build app.ts --native` makes the machine code when you build, and so does `--release` with a build file. Nothing has to get hot first. For a file with one recursive function:

```console
$ vela build fib.js --native -o fib
fib: 2 files, 1 KiB, and 6 KiB of bytecode
14 functions and loops as machine code, 58 KiB
```

The executable still has the interpreter, which runs what has no machine code yet; `vela dump native app.ts` lists that. `--native=only` refuses to build a program that is not all machine code. No program passes yet, because Vela's own library does not.

## Without a runtime

This is the last step of [the idea](#the-idea): TypeScript in, machine code out, and nothing of Vela in the result. It takes a strict part of the language: functions with types, numbers and `bigint`s of 64 bits, typed arrays, classes with plain fields, and all of `Math` but `random`. The system's C compiler does the last part of the work.

### A C library from a TypeScript file

```ts
// mean.ts
import type { usize } from "vela:ffi";

/** The mean of `values`. */
export function mean(values: Float64Array, count: usize): number {
  let total = 0;
  for (let i = 0; i < count; i++) total += values[i]!;
  return total / count;
}
```

```console
$ vela build mean.ts --no-runtime
libmean.a: mean for C, 936 bytes, and mean.h
```

The header says what it is in C, and a program uses it like any other library:

```c
#include <stdio.h>
#include "mean.h" /* double mean(const double *values, size_t values_length, size_t count); */

int main(void) {
  double values[] = {2, 3, 7};
  printf("%g\n", mean(values, 3, 3));
}
```

```console
$ cc main.c libmean.a -o main && ./main
4
```

### Called from Python

A shared library works with everything that can call C:

```ts
// image.ts
import type { u32 } from "vela:ffi";

/** FNV-1a, 32 bits. */
export function hash(data: Uint8Array): u32 {
  let h = 2166136261;
  for (const byte of data) h = Math.imul(h ^ byte, 16777619);
  return h >>> 0;
}
```

```python
# use.py, after: vela build image.ts --no-runtime -o libimage.dylib
import ctypes

image = ctypes.CDLL("./libimage.dylib")
image.hash.argtypes = [ctypes.c_char_p, ctypes.c_size_t]
image.hash.restype = ctypes.c_uint32

data = b"the same bits everywhere"
print(image.hash(data, len(data)))
```

```console
$ python3 use.py
1648938804
$ vela -p 'import("./image.ts").then((m) => console.log(m.hash(new TextEncoder().encode("the same bits everywhere")))); ""'
1648938804
```

### A fast package inside an ordinary program

Most programs want this for one package and not for the whole. In a workspace, the package says it has no runtime:

```json
{
  "name": "@acme/pixels",
  "type": "module",
  "exports": "./src/index.ts",
  "vela": { "build": "./build.ts" }
}
```

```ts
// packages/pixels/build.ts
import { defineBuild } from "vela:build";

export default defineBuild({ optimize: { runtime: "none" } });
```

The app imports it as it imports any package, and knows nothing of this:

```ts
// packages/app/src/main.ts
import { grey } from "@acme/pixels";

const count = 1920 * 1080;
const picture = new Uint8Array(4 * count);
grey(picture, count);
```

With `vela packages/app/src/main.ts` both run from source, and there is nothing to build. `vela build -p @acme/app --release` puts the machine code of the package into the executable, and that call takes 0.8 ms where it took 7.4. Arrays cross without a copy, and a value that is not of the type it says is a `TypeError`.

### A whole program of 50 KB

With a `main`, it is a program. What the system has is declared and called, and a class is a structure in memory. `package.json` names the build file, as above:

```ts
// src/main.ts
import { bytes, objects } from "vela:ffi";
import type { i32, u32 } from "vela:ffi";

declare function write(file: i32, text: Uint8Array): void; // the system's own

class Star {
  x: u32 = 0;
  y: u32 = 0;
}

const stars = objects(Star, 12); // a table in memory, and no allocation
const line = bytes("                        \n");

export function main(): i32 {
  let seed: u32 = 7;
  for (const star of stars) {
    seed = (Math.imul(seed, 1103515245) + 12345) >>> 0;
    star.x = (seed >>> 16) % 24;
    star.y = (seed >>> 8) % 4;
  }
  for (let y = 0; y < 4; y++) {
    for (let x = 0; x < 24; x++) line[x] = 32;
    for (const star of stars) if (star.y === y) line[star.x] = 42;
    write(1, line);
  }
  return 0;
}
```

```ts
// build.ts
import { defineBuild } from "vela:build";

export default defineBuild({
  optimize: { runtime: "none" },
  executables: { stars: { main: "src/main.ts" } },
  steps: { run: { needs: ["stars"], run: ["dist/stars"] } },
});
```

```console
$ vela build run
dist/stars: 49992 bytes, without a runtime
     *     * **   * *   
 *          *     *     
   *             *      
              *         
```

[examples/cube](examples/cube) goes further in the same 50 KB: a cube with light and a texture that turns in your terminal, drawn triangle by triangle, all TypeScript.

### A kernel

Give an executable a `target`, and there is no operating system under it either. Registers of the hardware are values with an address:

```ts
import { bytes, register } from "vela:ffi";
import type { u32 } from "vela:ffi";

const DATA = register<u32>(0x09000000); // the serial port

export function kmain(): void {
  const hello = bytes("hello from TypeScript\n");
  for (let i = 0; i < hello.length; i++) DATA.value = hello[i]!;
}
```

```ts
// in build.ts
executables: {
  kernel: {
    main: "src/kernel.ts",
    sources: ["boot/arm.S"], // sets up a stack and calls kmain
    entry: "_start",
    target: "aarch64-none-elf",
    link: { script: "boot/arm.ld" },
    flags: ["-mgeneral-regs-only", "-mstrict-align"],
  },
},
```

[examples/kernel](examples/kernel) is a complete one, for 64-bit ARM and for a PC from the same files. It hands out pages of memory, sleeps until the clock wakes it, and is 10 KB for the PC:

```console
$ vela build run-x86
hello from TypeScript, with no runtime
pages in use: 100
the last is at: 17182720
given back by 1: 33
pages in use: 67
the last is at: 16781312
tenths of a second: 2
tenths of a second: 4
tenths of a second: 6
```

It has run in QEMU, and not on real hardware yet.

### What it refuses

Strings, `any`, closures, growing arrays, `async`, errors and Node's modules need a runtime, so the build stops there and shows the place. [docs/bare.md](docs/bare.md) lists what there is, and how to write loops that the C compiler can do many elements of at once.

## REPL

`vela repl` is an editor for TypeScript and JavaScript on a live session:

- **Completion** from live values, imports, installed packages and types, without running getters or your functions.
- **Previews** of expressions that have no side effects, before you press Enter.
- **A session that goes on:** timers and promises keep running while you type, and Ctrl-C stops a loop without losing your variables.
- **Commands** such as `.editor`, `.inspect`, `.time`, `.load` and `.save`; `.help` lists them. Ctrl-R searches the history.

## Embed in Rust

Vela is not on crates.io, so take it from Git. It uses a patched copy of the `regress` crate, which your project has to name too:

```toml
[dependencies]
vela = { git = "https://github.com/junaadh/vela.git" }

[patch.crates-io]
regress = { git = "https://github.com/junaadh/vela.git" }
```

Then copy two files from this repository into your project: [rust-toolchain.toml](rust-toolchain.toml), for the nightly compiler, and [.cargo/config.toml](.cargo/config.toml), for the parts of SQLite that `node:sqlite` uses.

### Give JavaScript a Rust module

```rust
use vela::{Rt, Value};

#[vela::function]
fn greet(name: String) -> String {
    format!("Hello, {name}!")
}

#[vela::class]
struct Counter {
    value: i64,
}

#[vela::methods]
impl Counter {
    #[vela(constructor)]
    pub fn new(start: i64) -> Self {
        Self { value: start }
    }

    pub fn inc(&mut self) -> i64 {
        self.value += 1;
        self.value
    }
}

fn main() -> Result<(), vela::Error> {
    let mut rt = Rt::new();
    rt.module("host").functions(vela::functions![greet])?.class::<Counter>()?;

    let value = rt.run_source("main.ts", r#"
        import { greet, Counter } from "host";
        const counter = new Counter(41);
        `${greet("Vela")} (${counter.inc()})`;
    "#)?;
    assert_eq!(value, Value::from("Hello, Vela! (42)"));
    Ok(())
}
```

`rt.run("main.ts")` runs a file in the same way.

### Share data, and get the types

Structs cross as plain objects, and typed arrays are borrowed without a copy:

```rust
use vela::prelude::*;

#[vela::object]
struct User {
    id: u32,
    display_name: String,
    email: Option<String>,
}

/// Finds a user by id.
#[vela::function]
fn find_user(id: u32) -> Option<User> {
    (id == 7).then(|| User { id, display_name: "Ada".into(), email: None })
}

/// Scales samples in place, without a copy.
#[vela::function]
fn scale(cx: &mut Cx, samples: TypedArray<f32>, by: f32) -> Result<(), Throw> {
    for sample in cx.slice_mut(samples)? {
        *sample *= by;
    }
    Ok(())
}
```

After `rt.module("app").functions(vela::functions![find_user, scale])?`, `rt.declaration("app")` writes the TypeScript side:

```ts
declare module "app" {
  export interface User {
    id: number;
    displayName: string;
    email?: string;
  }
  /** Finds a user by id. */
  export function findUser(id: number): User | undefined;
  /** Scales samples in place, without a copy. */
  export function scale(samples: Float32Array, by: number): void;
}
```

### Do slow work on other threads

The caller gets a promise, and the closure runs on a worker pool:

```rust
rt.module("files").async_function("read", |path: String, resolver: Resolver<String>| {
    resolver.spawn_blocking(move || std::fs::read_to_string(path))
})?;
```

```ts
import { read } from "files";
const text = await read("Cargo.toml");
```

### Limit what a program may use

```rust
use vela::Limits;

rt.set_limits(Limits { steps: 1_000_000, call_depth: 500, heap_bytes: 64 << 20 });
let error = rt.run_source("main.ts", "while (true) {}").unwrap_err();
assert_eq!(error.to_string(), "execution step limit exceeded");
```

These limits stop runaway programs. They do not make a sandbox for hostile code.

### Drive the event loop yourself

```rust
let program = rt.load("main.ts")?;
let mut run = rt.start(&program)?;
loop {
    match run.poll()? {                     // one turn; never sleeps
        Poll::Idle => break,
        Poll::Ready => {}
        Poll::Wait(until) => wait(until),   // your own loop goes on until then
    }
}
```

[docs/embedding.md](docs/embedding.md) covers handles, callbacks, async Rust functions, whole modules from a Rust `mod`, and the rest of the API. For a complete program, run `cargo run --release -p vela --example pi`: it checks facts about π with TypeScript, TSX, BigInt and Rust worker threads.

## Compatibility

Vela is tested with the suites of the projects it follows. The numbers are the tests that must pass before a change lands:

| Suite | Passing | Of |
|---|---:|---:|
| Node 26.12.1, `test/parallel` and `test/sequential` | 4,057 | 5,179 (78%) |
| Node 26.12.1, `test/es-module` | 217 | 248 (88%) |
| Node 26.12.1, `test/module-hooks` | 112 | 112 |
| [test262](https://github.com/tc39/test262), the ECMAScript suite | 45,656 | 52,505 (87%) |

Some of the tests that do not pass need features Vela leaves out, such as QUIC.

### Node modules

| Area | Modules |
|---|---|
| Files and system | `fs`, `path`, `os`, `process`, `child_process`, `cluster`, `tty` |
| Network | `net`, `http`, `https`, `http2`, `tls`, `dgram`, `dns`, `url`, `querystring` |
| Data | `buffer`, `stream`, `string_decoder`, `zlib`, `crypto`, `sqlite` |
| Program structure | `events`, `timers`, `async_hooks`, `diagnostics_channel`, `domain`, `module`, `vm`, `worker_threads` |
| Tools | `test`, `assert`, `util`, `readline`, `repl`, `console`, `perf_hooks`, `trace_events`, `inspector`, `v8`, `sea` |

A module that loads can still lack some of its methods or options. The web APIs include `fetch`, `WebSocket`, `URL`, `URLPattern`, streams, `structuredClone`, `crypto.subtle`, `BroadcastChannel` and `WebAssembly`.

### Known gaps

- **Modules:** `node:wasi`, `node:quic` and `node:ffi` are missing.
- **`Intl`** exists, but formats everything as US English.
- **Inspector:** `node:inspector` loads, but a debugger cannot attach.
- **Workers** are processes, so sockets and file handles cannot be sent to them.
- **TLS** 1.0 and 1.1 connections are not supported.

The [language guide](docs/language.md) lists each feature with its status and differences.

## Performance

Vela starts every program in its interpreter at once. Functions and loops that get hot become machine code while the program runs, and the hottest are compiled a second time, with the types they really had. That makes Vela quick to start and light on short programs.

**Beating Node is the goal, and in progress.** Vela is ahead in starting programs, and in the numeric loop below that is built without a runtime. Node is still ahead on long, hot computations, by 3.5 to 10 times in the real programs below. The machine code is new, from the last days of 2026, and already takes 30 to 75% off the interpreter's time. Most of the work goes into this now.

Measured on 2027-01-02 on Apple silicon, against Node 26.15.1, where nothing else is said.

**Starting a program**, median of 25 runs:

| | Vela | Node |
|---|---:|---:|
| `console.log("hello")` | 11 ms | 39 ms |
| The same, with `node:http` loaded | 13 ms | 40 ms |

**Real programs once they are warm**, best round in ms:

| | Interpreter only | Vela | Node |
|---|---:|---:|---:|
| TypeScript, parsing 3 MB | 640 | 295 | 83 |
| Acorn | 346 | 175 | 34 |
| Babel | 341 | 165 | 29 |
| Prettier | 234 | 148 | 42 |
| PostCSS | 148 | 102 | 22 |
| React, rendering to text | 143 | 91 | 13 |
| Ajv | 132 | 63 | 15 |
| Richards | 196 | 49 | 6 |
| Ray tracer | 247 | 88 | 9 |

**A numeric loop built without a runtime** is the other way round: the picture of [the idea](#the-idea) takes 0.8 ms, and 2.1 ms in Node.

**`node:sqlite`**, in ns (2026-12-26, against Node 26.12.1):

| | Vela | Node |
|---|---:|---:|
| `get` by id | 345 | 431 |
| `all`, per row | 136 | 200 |
| `prepare` | 991 | 1,319 |
| Insert | 265 | 255 |
| Calling a JavaScript function from SQL | 72 | 55 |

**Interpreters compared**, in ns per iteration (2026-12-26). Node runs with `--jitless` here, so this compares interpreters and not what Node reaches with its JIT:

| Workload | Vela | Node `--jitless` | QuickJS |
|---|---:|---:|---:|
| Number loop | 2.7 | 7.7 | 13.2 |
| Recursive calls | 7.1 | 13.0 | 16.7 |
| Closures | 2.3 | 11.2 | 20.4 |
| Objects | 17.7 | 20.1 | 67.9 |
| Classes | 31.8 | 65.1 | 137.6 |
| Building strings | 6.0 | 7.7 | 69.3 |
| Joining strings | 18.9 | 15.9 | 39.8 |

Calls were the slowest part of hot code: `fib(32)`, called recursively, took 23 ms the day before, takes 14 ms now, and 10 in Node.

Vela keeps compiled code between runs, machine code included, so the second start of a large program is faster than the first. `VELA_CODE_CACHE=0` turns that off, and [the language guide](docs/language.md#compiled-code-kept-between-runs) says where it is kept.

## How it works

```text
 .ts .tsx .js .jsx
        │
        ▼
   vela-front     parse (SWC), resolve modules, gather types, lint
        │
        ▼
    vela-ir       typed intermediate code, with guards where a type is only likely
        │
        ▼
    vela-vm       bytecode, interpreter, garbage collector
        │
        ├── vela-jit     machine code of what is hot, or of all of it when you build
        ├── vela-host    Rust functions and classes seen from JavaScript
        ├── vela-node    Node's library, in TypeScript and Rust
        └── vela-napi    native addons
```

`--no-runtime` leaves that road after the front end: the TypeScript becomes C, and your C compiler does the rest.

You can look at each step:

```sh
vela dump ir app.ts          # the intermediate code
vela dump bytecode app.ts    # the bytecode
vela dump native app.ts      # what has no machine code yet
```

| Crate | Role |
|---|---|
| [`vela`](crates/vela) | The embedding API, the event loop, the command line and the REPL |
| [`vela-front`](crates/vela-front) | The compiler's front end, module resolution, lints and the JavaScript built-ins |
| [`vela-ir`](crates/vela-ir) | The intermediate code |
| [`vela-vm`](crates/vela-vm) | The bytecode interpreter and the garbage collector |
| [`vela-jit`](crates/vela-jit) | Machine code for functions and hot loops, while a program runs or ahead of time |
| [`vela-host`](crates/vela-host) | Conversion of values, classes and async functions between Rust and JavaScript |
| [`vela-object`](crates/vela-object) | Machine code as an object file, for the system's linker |
| [`vela-runtime`](crates/vela-runtime) | Vela as a static library, for linking a whole program |
| [`vela-macros`](crates/vela-macros) | `#[vela::function]`, `#[vela::class]` and the other macros |
| [`vela-node`](crates/vela-node) | The `node:*` modules |
| [`vela-napi`](crates/vela-napi) | Node-API, for native addons |
| [`vela-sys`](crates/vela-sys) | System calls, SQLite and other C interfaces, behind safe Rust |
| [`vela-wasm`](crates/vela-wasm) | The compiler and VM built for WebAssembly |
| [`vela-bench`](crates/vela-bench) | Benchmarks |

The `vela` crate has these features, all on by default:

| Feature | Adds |
|---|---|
| `cli` | The `vela`, `velax` and `velac` commands |
| `node` | The `node:*` modules |
| `napi` | Native addons |
| `threaded` | The faster interpreter loop; without it, a plain `match` loop runs |
| `jit` | Machine code for functions and hot loops; without it, the interpreter runs everything |
| `ffi` | C libraries that a `build.ts` declares |

## Development

```sh
cargo build --release -p vela                    # target/release/vela
cargo test --release --workspace                 # Vela's own tests
cargo clippy --no-deps --workspace --all-targets -- -D warnings
```

The suites of Node and TC39 are fetched once, and then run against the lists of tests that must pass ([Node's](tests/node/passing.txt), [test262's](tests/test262/passing.txt)):

```sh
sh tests/node/fetch.sh
cargo test --release -p vela --test node_suite -- --nocapture

sh tests/test262/fetch.sh
VELA_TEST262=built-ins/Promise cargo test --release -p vela --test test262 -- --nocapture
```

To compare one workload with QuickJS and `node --jitless`:

```sh
cargo run --release -p vela-bench -- objects
```

When you change behaviour, compare it with real Node, add a test with Node's output, and update the feature's row in [docs/language.md](docs/language.md).

## Documentation

| Guide | About |
|---|---|
| [Language](docs/language.md) | Every language and Node feature, its status and its differences |
| [Embedding](docs/embedding.md) | The Rust API |
| [Lints](docs/lints.md) | Every lint, and how to set levels |
| [Single executables](docs/sea.md) | `vela build`, `vela:sea` and `node:sea` |
| [Build files](docs/build.md) | `build.ts`, its options, and Vela as a static library |
| [C functions](docs/ffi.md) | The C types a program can use, and what they are in TypeScript |
| [Without a runtime](docs/bare.md) | The TypeScript that compiles to C libraries, programs and kernels, and how to make it fast |
| [Ahead of time](docs/aot.md) | How machine code gets into an executable |
| [Native addons](docs/napi.md) | Node-API support |
| [Async](docs/async.md) | Generators, promises and the event loop |
| [Performance ledger](docs/ledger.md) | Techniques, measurements and what is next |
