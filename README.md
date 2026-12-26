# Vela

Vela is an experimental JavaScript and TypeScript runtime written in Rust. It compiles JS, TS, JSX, and TSX with SWC into a bytecode VM where type annotations and local inference select specialized operations when possible, with runtime guards preserving JavaScript semantics when assumptions fail.

Vela can be used as an **embedded scripting runtime** for Rust applications or as a **standalone CLI and interactive REPL** with a growing port of Node.js 26's standard library.

> Vela is a research prototype. See the [language guide](docs/language.md) for feature-by-feature status and known differences from JavaScript, and the [embedding guide](docs/embedding.md) for the Rust host API.

---

## Quick start

```sh
# Install the CLI (requires the pinned nightly toolchain in rust-toolchain.toml).
# On macOS the binary needs macOS 12 or later. For an older one, set MACOSX_DEPLOYMENT_TARGET
# (such as 11.0) when building: it then starts a little slower.
cargo install --path crates/vela

# Run TypeScript, JavaScript, TSX, or JSX directly
vela run app.ts
vela app.js arg1 arg2

# Node runtime options work in both forms
vela --trace-warnings app.js --verbose
vela run --trace-warnings app.js -- --verbose

# Run a package.json script or an installed binary
vela run dev -- --port 5173
vela dev
vela x vite --version
velax vite --version

# Node-style one-liners and preloads
vela -e "console.log(process.versions.vela)"
vela -p "1 + 2"
vela -r ./setup.js app.js

# Start the interactive REPL
vela repl

# Inspect compiler lints, IR, or bytecode
vela lints
vela emit-ir app.ts
vela dis app.ts
```

For a Vite project with `"scripts": { "dev": "vite" }` and dependencies already installed, run `vela run dev`. Vela finds the nearest `package.json` and runs the script with `/bin/sh` in that directory. Existing files take precedence over script names. Use the explicit `run` form for scripts named after CLI commands. Arguments after the script name are forwarded, with an optional `--` separator.

`vela x` and its alias `velax` look for an executable in `node_modules/.bin` from the current directory up through its parents. Both scripts and binaries get a private `PATH` where `node` invokes Vela, including for `#!/usr/bin/env node` executables. These commands do not install packages or download missing tools.

Compiler diagnostics are lints (like Clippy), never hard refusals: `-A`, `-W`, and `-D` configure lint levels (`-D warnings`). `--node <range>` and `--typescript <range>` select target semantics (also read from `package.json`), and `--conditions` / `--preserve-symlinks` mirror Node's package resolution flags.

---

## Interactive REPL (`vela repl`)

`vela repl` is a TypeScript- and JavaScript-aware terminal editor backed by a persistent VM session:

- **Live-value completion without side effects:** `[].ma` suggests `map`, `"hello".to` suggests `toUpperCase`, and session variables inspect their own properties and prototypes without ever invoking getters or user functions.
- **Fuzzy matching & JSDoc summaries:** Abbreviation matching (e.g. `rdfl` → `readFile`), inline call signatures following the innermost open `(` (e.g. `path.join(`), type-position completion, and JSDoc summaries for the highlighted suggestion.
- **Import completion:** Completes `node:` built-ins, installed `node_modules` packages (respecting `exports` subpaths), relative paths one segment at a time, and exported names inside `import { }`.
- **Live previews & background execution:** Side-effect-free expressions preview their result beneath the prompt before you press Enter. Timers and promises keep running between keystrokes; `_` holds the last result and `_error` holds the last uncaught value.
- **Non-destructive Ctrl-C:** Pressing `Ctrl-C` interrupts infinite loops (e.g. `while (true) {}`), cancels pending `await`s, or clears the current input without losing session bindings or exiting the REPL. Press `Ctrl-C` twice at an empty prompt or `Ctrl-D` to exit.
- **Editing & dot commands:** Syntax highlighting, auto-closing brackets/quotes, multi-line indentation, `Ctrl-R` incremental history search (`~/.vela_repl_history`, configurable via `VELA_REPL_HISTORY`), and `.help`, `.editor`, `.inspect`, `.time`, `.load`, `.save`, `.clear`, `.exit`.

---

## Embedding in Rust

Vela exposes a typed Rust host API (`#[vela::function]`, `#[vela::object]`, `#[vela::class]`, `#[vela::methods]`) with async worker-pool functions (`Resolver::spawn_blocking`), typed-array slice borrows (`&mut [f64]`), `BigInt` interop, execution limits (steps, call depth, heap bytes), generated `.d.ts` host declarations, and a step-by-step embedder-driven event loop.

```rust
use vela::prelude::*;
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
    rt.module("host")
        .functions(vela::functions![greet])?
        .class::<Counter>()?;
    let value = rt.eval(r#"
        import { greet, Counter } from "host";
        const c = new Counter(41);
        `${greet("Vela")} (${c.inc()})`;
    "#)?;
    assert_eq!(value, Value::from("Hello, Vela! (42)"));
    Ok(())
}
```

For a full end-to-end showcase—combining TypeScript, TSX ([examples/report.tsx](examples/report.tsx)), JSON imports ([examples/formulas.json](examples/formulas.json)), `BigInt`, `RegExp` match indices, async generators, worker-thread `Float64Array` sampling, and `#[vela::class]`—run the π verification example ([examples/pi.ts](examples/pi.ts) + [crates/vela/examples/pi.rs](crates/vela/examples/pi.rs)):

```sh
cargo run -q -p vela --example pi
# ✓ 1. Machin = Størmer to 60 digits: 3.141592653589793238462643383279502884197169399375105820974944
# ✓ 2. Simpson converges at order 6: 5.998, 6.000, 5.999
# ✓ 3. the BigInt value rounds to Math.PI: 3.141592653589793
# ✓ 4. six 9s begin at decimal 762: 999999 at decimals 762–767
# ✓ 5. Størmer came 190 years after Machin: 1706-01-01 → 1896-01-01
# 5/5 claims hold ∎
# {"target":"π","claims":5,"proven":true,"digits":800}
```

`vela compile app.ts` makes one executable of a program and everything it loads, and `node:sea` and `--build-sea` are Node's: see [docs/sea.md](docs/sea.md).

See [docs/embedding.md](docs/embedding.md) for `Rt::compile_file`, `Program::new`, `Rt::call`, `Persistent` roots, and driving the event loop directly.

---

## Language & runtime support

| Area | Supported |
|---|---|
| **Values & expressions** | Primitives, arrays, objects, template literals, arithmetic, comparisons, bitwise operators, property access, optional chaining, nullish coalescing, logical assignments. |
| **Functions** | Declarations, arrows, closures, default/rest parameters, spread arguments, `this`, `arguments`, generators, async functions, async generators. |
| **Control flow** | `if`, loops, `for...of`, `for await`, `for...in`, `switch`, labels, `break`, `continue`, `try`/`catch`/`finally`. |
| **Objects & classes** | Computed properties, getters/setters, spread, prototype chains, class fields, inheritance, `super`, static members, `new`, `instanceof`. |
| **Standard library** | `Array`, `String`, `Object`, `Math`, `Number`, `BigInt`, `Symbol`, `Error` hierarchy, `RegExp` (all flags, named groups, lookbehind, `d` indices), `Date` (system timezone database), `JSON`, `Map`, `Set`, `WeakMap`, `Promise`, `ArrayBuffer`, typed arrays, `DataView`, `Reflect`, URI functions, plus web/Node globals (`Buffer`, `URL`, `URLSearchParams`, `TextEncoder`, `TextDecoder`, `EventTarget`, `AbortController`, `performance`, `crypto`, `console`, timers). |
| **TypeScript & JSX** | `.ts`, `.tsx`, `.jsx` with TypeScript's `jsx` settings; primitive type evidence with guarded fallback; interfaces, type aliases, type-only imports, enums, namespaces, parameter properties. |
| **Modules** | ES modules with top-level `await` and JSON imports (`with { type: "json" }`), CommonJS (`require`, `createRequire`), `node_modules` resolution, Node built-ins, and Rust host modules. |

Known gaps include `Intl`, `Proxy`, `WeakRef`, `SharedArrayBuffer`, `structuredClone`, and dynamic `import()` with runtime-only specifiers. See [docs/language.md](docs/language.md) for details.

---

## Node.js built-in modules

With the `node` feature (enabled by default), `node:*` modules are ported from Node.js 26.12.1 into strictly typed TypeScript in [crates/vela-node/lib](crates/vela-node/lib), backed by safe Rust host bindings in [crates/vela-node/src](crates/vela-node/src) and [crates/vela-sys](crates/vela-sys). `node:sqlite` has a SQLite of its own built in, the version Node has and with the same parts (`.cargo/config.toml` names them), which a C compiler builds.

| Module | Highlights |
|---|---|
| `assert`, `assert/strict` | Deep equality, `AssertionError` diffs, `rejects`/`doesNotReject`. |
| `async_hooks` | `AsyncLocalStorage`, `AsyncResource`, timer/immediate context propagation. |
| `buffer` | `Buffer`, `atob`, `btoa`, Rust-backed encoding, search, and comparison. |
| `child_process` | `spawn`, `spawnSync`, `exec`, `execSync`, `execFile`, `execFileSync`, `fork`. |
| `console` | Global `console`: groups, tables, timers, counters, `%` formatting. |
| `crypto` | `createHash`/`hash` (MD5, SHA-1, SHA-224/256/384/512), `createHmac`, `pbkdf2`, `hkdf`, `randomBytes`, `randomFill`, `randomUUID`, `randomInt`, `timingSafeEqual`, `webcrypto`. |
| `dgram` | UDP IPv4/IPv6 sockets (`createSocket`, `bind`, `send`, `connect`, multicast/broadcast/TTL). |
| `diagnostics_channel`, `events` | `EventEmitter`, `EventTarget`, `AbortController`, `AbortSignal`. |
| `dns`, `dns/promises` | `lookup`, `lookupService`. |
| `domain` | `Domain`, `create`, `run`, `bind`, `intercept`, `process.domain`. |
| `fs`, `fs/promises` | Sync, callback, and promise APIs, `FileHandle`, `ReadStream`, `WriteStream`, `rimraf`. |
| `http` (`_http_*`) | `Server`, `ClientRequest`, `IncomingMessage`, `ServerResponse`, pooling `Agent`, keep-alive. |
| `module` | `builtinModules`, `isBuiltin`, `createRequire`. |
| `net` | TCP and Unix domain sockets (`Server`, `Socket`, `createServer`, `connect`, `BlockList`). |
| `os` | Full OS info, CPUs, memory, interfaces, user info, priorities, signals/errno. |
| `path` | POSIX and Win32 path operations. |
| `perf_hooks` | `performance` (`now`, `mark`, `measure`, `timeOrigin`), `PerformanceObserver`. |
| `process` | `EventEmitter`, `exit`, `beforeExit`, `uncaughtException`, `unhandledRejection`, `argv`, `env`, `hrtime`, `stdout`/`stderr`. |
| `querystring`, `url` | WHATWG `URL`/`URLSearchParams`, legacy `parse`/`format`, `fileURLToPath`, `pathToFileURL`. |
| `readline`, `readline/promises` | `Interface`, `createInterface`, `Readline`, `emitKeypressEvents`, cursor helpers. |
| `sqlite` | `Database`, `Statement`, functions, aggregates and tables in JavaScript, sessions, tag stores, `backup`. |
| `stream`, `stream/promises`, `stream/consumers` | `Readable`, `Writable`, `Duplex`, `Transform`, `PassThrough`, `pipeline`, `finished`, `compose`, `duplexPair`, operators. |
| `string_decoder` | `StringDecoder` (UTF-8, UTF-16LE, base64, latin1, hex). |
| `test`, `test/reporters` | `test`, `describe`, `it`, `before`/`after`, subtests, mocking, TAP/spec/dot/junit reporters. |
| `timers`, `timers/promises` | `setTimeout`, `setInterval`, `setImmediate`, `scheduler`, abortable promise timers. |
| `util`, `util/types` | `inspect`, `format`, `promisify`, `getCallSites`, runtime type checks. |
| `zlib` | `Deflate`, `Inflate`, `Gzip`, `Gunzip`, `DeflateRaw`, `InflateRaw`, `Unzip` (streams + sync/async one-shots), `crc32`, `constants`, `codes`. |

### Node.js test suite progress

The [regression list](tests/node/passing.txt) covers **1,823 of 5,179** files from
Node 26.12.1’s parallel and sequential suites. The [last full report](tests/node/status.md)
predates the [Node CLI options](docs/language.md#node-command-line-options) work.
The harness forwards supported `// Flags:` directives and reports missing options.

- Run the regression list with `cargo test --release -p vela --test node_suite`.
- Measure the files enabled by the flag work with `VELA_NODE_SUITE=flags cargo test --release -p vela --test node_suite -- --nocapture`. This prints results without changing the list.
- Regenerate the full report and list with `VELA_NODE_SUITE=report cargo test --release -p vela --test node_suite -- --nocapture`.

---

## Workspace layout

| Crate | Role |
|---|---|
| `crates/vela` | Public embedding API (`Rt`, `Program`, `Session`), event loop, CLI, and interactive REPL. |
| `crates/vela-front` | SWC-based JS/TS/JSX/TSX frontend, type evidence, module resolver, lints, and REPL analyzer. |
| `crates/vela-ir` | Intermediate representation and bytecode format. |
| `crates/vela-vm` | Garbage-collected bytecode VM (threaded interpreter + reference `match` loop). |
| `crates/vela-host` | Host function/class registry, value conversion, and async `Resolver`. |
| `crates/vela-macros` | Procedural macros (`#[vela::function]`, `#[vela::object]`, `#[vela::class]`, `#[vela::methods]`). |
| `crates/vela-node` | Ported `node:*` TypeScript standard library and safe Rust host bindings. |
| `crates/vela-sys` | Isolated low-level OS syscall wrappers (the only crate permitted to use `unsafe`). |
| `crates/vela-napi` | Experimental Node-API compatibility layer. |
| `crates/vela-bench` | Microbenchmarks and Criterion suite. |

---

## Development & benchmarks

```sh
# Run the full test suite (threaded interpreter and reference match loop)
cargo test --workspace
cargo test --workspace --no-default-features

# Typecheck the ported Node.js TypeScript library
npx tsc -p crates/vela-node/tsconfig.json --noEmit

# Lint the workspace
cargo clippy --no-deps --workspace --all-targets -- -D warnings

# Run benchmarks
cargo run --release -p vela-bench
cargo bench -p vela-bench
```

The default build uses the threaded interpreter on the pinned nightly toolchain; `--no-default-features` selects the reference `match` dispatch loop. `vela-bench` compares workloads against embedded QuickJS and (when available) Node.js with `--jitless`.
