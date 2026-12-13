# Vela

Vela is an experimental JavaScript and TypeScript runtime for Rust applications. It compiles source with SWC into a bytecode VM. Type annotations and local inference select specialized operations when possible; runtime guards preserve JavaScript behavior when those assumptions fail.

Vela is a research prototype. See the [language guide](docs/language.md) for supported features and known differences from JavaScript.

## One example: a five-part check of π with a Rust host

This example checks π five independent ways. A Rust class keeps the ledger of claims and a TSX component writes the report:

1. **Machin = Størmer.** TypeScript reads Machin's formula, `π = 16·atan(1/5) − 4·atan(1/239)`, from a JSON import and evaluates it in exact fixed-point `BigInt` arithmetic. Rust evaluates Størmer's four-term formula, `π/4 = 44·atan(1/57) + 7·atan(1/239) − 12·atan(1/682) + 24·atan(1/12943)`, with `vela::BigInt` on a worker thread. The two agree to 60 digits.
2. **Simpson converges at order 6.** Rust samples `4 / (1 + x²)` on worker threads and returns `Float64Array`s; a Rust function applies Simpson's weights in place through a `&mut [f64]`; an async generator streams the estimates. Halving the step divides the error by 2⁶ = 64, not the textbook 2⁴ = 16, because the integrand's third derivative vanishes at both endpoints and the leading error term cancels.
3. **The 60 digits round to `Math.PI`.**
4. **The Feynman point.** Over 800 digits, a regular expression with a named group, a backreference and the `d` flag finds six 9s starting at decimal 762.
5. **The formulas' dates.** `Date.parse` reads the publication years from the JSON file, and the gap comes out at 190 years.

The program's last statements run under top-level `await`: the BigInt series, Størmer's digits and the Simpson refinement run together under one `Promise.all`.

The TypeScript program is [examples/pi.ts](examples/pi.ts):

```ts
import { applySimpsonWeights, Ledger, simpsonSamples, stormerDigits } from "proof";
import table from "./formulas.json" with { type: "json" };
import { type ClaimView, Report } from "./report.tsx";

// Five independent checks of π, each recorded as a claim in a Rust ledger.
//
// 1. Machin's formula, π = 16·atan(1/5) − 4·atan(1/239), read from formulas.json and
//    evaluated here in exact fixed-point BigInt arithmetic, agrees to 60 digits with
//    Størmer's four-term formula,
//    π/4 = 44·atan(1/57) + 7·atan(1/239) − 12·atan(1/682) + 24·atan(1/12943), which
//    Rust evaluates on a worker thread.
// 2. Composite Simpson integration of 4 / (1 + x²) on [0, 1] converges at order 6, not
//    the textbook 4: the integrand's third derivative vanishes at both endpoints, so the
//    leading error term cancels and halving the step divides the error by 2⁶ = 64.
// 3. The 60-digit value, cut to 16 significant digits, is the double `Math.PI`.
// 4. Six 9s in a row begin at the 762nd decimal (the Feynman point), found by a regular
//    expression with a backreference over 800 digits.
// 5. The two formulas were published 190 years apart (dates from formulas.json).

const DIGITS = 60;
const MANY = 800; // digits for the Feynman point
const GUARD = 10; // extra digits that absorb the series' truncation errors

/** atan(1/x) · one, by its Taylor series: Σ (−1)ᵏ / ((2k + 1) · x^(2k+1)). */
function atanInverse(x: bigint, one: bigint): bigint {
  const xSquared = x * x;
  let power = one / x;
  let sum = power;
  for (let k = 1n; power !== 0n; k++) {
    power /= xSquared;
    const term = power / (2n * k + 1n);
    sum += k % 2n === 0n ? term : -term;
  }
  return sum;
}

interface Formula {
  name: string;
  published: string;
  terms: [number, number][]; // π = Σ coefficient · atan(1/x)
}

const [machinFormula, stormerFormula] = table.formulas as Formula[];

/** ⌊π · 10^digits⌋ by a formula's terms. */
async function formulaDigits(formula: Formula, digits: number): Promise<bigint> {
  const one = 10n ** BigInt(digits + GUARD);
  let pi = 0n;
  for (const [coefficient, x] of formula.terms) {
    pi += BigInt(coefficient) * atanInverse(BigInt(x), one);
  }
  return pi / 10n ** BigInt(GUARD);
}

interface Estimate {
  intervals: number;
  value: number;
  error: number;
}

/** Simpson estimates for intervals, 2·intervals, ...: one per round, as Rust samples them. */
async function* refine(intervals: number, rounds: number): AsyncGenerator<Estimate> {
  for (let round = 0; round < rounds; round++, intervals *= 2) {
    const samples: Float64Array = await simpsonSamples(intervals); // a worker thread's Float64Array
    applySimpsonWeights(samples); // 1, 4, 2, 4, ..., 4, 1, in place through a Rust &mut [f64]
    let sum = 0;
    for (const sample of samples) {
      sum += sample;
    }
    const value = sum / (3 * intervals);
    yield { intervals, value, error: Math.abs(value - Math.PI) };
  }
}

async function collect<T>(items: AsyncIterable<T>): Promise<T[]> {
  const out: T[] = [];
  for await (const item of items) {
    out.push(item);
  }
  return out;
}

const digitsText = (pi: bigint): string => {
  const text = pi.toString();
  return `${text[0]}.${text.slice(1)}`;
};

// Both Rust jobs run on the worker pool at once, while the BigInt series runs here.
const [many, stormer, estimates] = await Promise.all([
  formulaDigits(machinFormula, MANY),
  stormerDigits(DIGITS),
  collect(refine(8, 4)),
]);

const machin = many / 10n ** BigInt(MANY - DIGITS);
const ledger = new Ledger();
const claims: ClaimView[] = [];
const record = (claim: ClaimView): void => {
  ledger.record(claim);
  claims.push(claim);
};

record({
  statement: `Machin = Størmer to ${DIGITS} digits`,
  holds: machin === stormer,
  evidence: digitsText(machin),
});

const orders = estimates.slice(1).map((estimate, i) => Math.log2(estimates[i].error / estimate.error));
record({
  statement: "Simpson converges at order 6",
  holds: orders.every((order) => Math.abs(order - 6) < 0.05),
  evidence: orders.map((order) => order.toFixed(3)).join(", "),
});

const rounded = Number(machin / 10n ** BigInt(DIGITS - 15)) / 1e15;
record({
  statement: "the BigInt value rounds to Math.PI",
  holds: rounded === Math.PI,
  evidence: `${rounded}`,
});

// The Feynman point: a digit and five more of it, with the `d` flag's indices.
const decimals = digitsText(many).split(".")[1];
const run = /(?<digit>\d)\k<digit>{5}/d.exec(decimals);
const [start, end] = run?.indices?.[0] ?? [0, 0];
record({
  statement: "six 9s begin at decimal 762",
  holds: run?.groups?.digit === "9" && start + 1 === 762,
  evidence: `${run?.[0]} at decimals ${start + 1}–${end}`,
});

const year = (formula: Formula): Date => new Date(Date.parse(formula.published));
const [then, later] = [year(machinFormula), year(stormerFormula)];
const years = Math.round((later.getTime() - then.getTime()) / (365.2425 * 24 * 3600 * 1000));
record({
  statement: `${stormerFormula.name} came ${years} years after ${machinFormula.name}`,
  holds: years === later.getUTCFullYear() - then.getUTCFullYear() && years === 190,
  evidence: `${then.toISOString().slice(0, 10)} → ${later.toISOString().slice(0, 10)}`,
});

const summary = JSON.stringify({ target: table.target, claims: claims.length, proven: ledger.proven, digits: MANY });
// report.tsx's component, called as the function it is.
Report({ claims, proven: ledger.proven }) + "\n" + summary;
```

The report is [examples/report.tsx](examples/report.tsx). Node cannot run TSX; Vela compiles it the way TypeScript's `jsx` settings say. Here the pragmas pick the classic runtime with the file's own `h`, so no React is involved:

```tsx
// The ledger as text, written as JSX. The pragmas pick the classic runtime with this
// file's own `h`, so no React is needed: elements are strings, components functions.
/** @jsxRuntime classic */
/** @jsx h */
/** @jsxFrag Fragment */

type Child = string | number | boolean | null | undefined | Child[];
type Component<P> = (props: P & { children?: Child[] }) => string;

function h<P>(type: Component<P> | typeof Fragment, props: P | null, ...children: Child[]): string {
  if (type === Fragment) {
    return text(children);
  }
  return type({ ...(props as P), children });
}

const Fragment = Symbol("Fragment");

function text(children: Child[]): string {
  return children
    .flat(Infinity as 1)
    .filter((child) => child !== null && child !== undefined && child !== false && child !== true)
    .join("");
}

export interface ClaimView {
  statement: string;
  holds: boolean;
  evidence: string;
}

function Line({ n, claim }: { n: number; claim: ClaimView }): string {
  return (
    <>
      {claim.holds ? "✓" : "✗"} {n}. {claim.statement}: {claim.evidence}
    </>
  );
}

export function Report({ claims, proven }: { claims: ClaimView[]; proven: boolean }): string {
  const held = claims.filter((claim) => claim.holds).length;
  const lines = claims.map((claim, i) => <Line n={i + 1} claim={claim} />);
  return [...lines, <>{held}/{claims.length} claims hold {proven ? "∎" : "not proven"}</>].join("\n");
}
```

The formulas are [examples/formulas.json](examples/formulas.json), imported with `with { type: "json" }`:

```json
{
  "target": "π",
  "formulas": [
    { "name": "Machin", "published": "1706", "terms": [[16, 5], [-4, 239]] },
    { "name": "Størmer", "published": "1896", "terms": [[176, 57], [28, 239], [-48, 682], [96, 12943]] }
  ]
}
```

The Rust runner is [crates/vela/examples/pi.rs](crates/vela/examples/pi.rs). It registers the `proof` host module: two async host functions that settle their promises from the worker pool (`Resolver::spawn_blocking`), a typed-array slice function, a `#[vela::object]` struct that crosses as a plain object, and a `#[vela::class]` whose objects carry a Rust value. It runs the program from its file, so the JSON and TSX imports resolve beside it, with and without type evidence, and checks that both give the same report:

```rust
//! Five independent checks of π: BigInt series in TypeScript (from formulas in a JSON
//! import) against Størmer's formula in Rust, Simpson integration's order of convergence
//! over typed arrays sampled on Rust worker threads, the rounding of the exact digits to
//! `Math.PI`, the Feynman point found by a regular expression, and the formulas' dates.
//! A Rust class keeps the ledger of claims; a TSX component writes the report.

use std::convert::Infallible;
use vela::prelude::*;
use vela::{Options, Rt, Value};

const EXPECTED: &str = r#"✓ 1. Machin = Størmer to 60 digits: 3.141592653589793238462643383279502884197169399375105820974944
✓ 2. Simpson converges at order 6: 5.998, 6.000, 5.999
✓ 3. the BigInt value rounds to Math.PI: 3.141592653589793
✓ 4. six 9s begin at decimal 762: 999999 at decimals 762–767
✓ 5. Størmer came 190 years after Machin: 1706-01-01 → 1896-01-01
5/5 claims hold ∎
{"target":"π","claims":5,"proven":true,"digits":800}"#;

/// atan(1/x) · one, by its Taylor series.
fn atan_inverse(x: u32, one: &BigInt) -> BigInt {
    let x = BigInt::from(x);
    let x_squared = &x * &x;
    let zero = BigInt::from(0);
    let mut power = one / &x;
    let mut sum = power.clone();
    let mut k = 1u32;
    while power != zero {
        power /= &x_squared;
        let term = &power / BigInt::from(2 * k + 1);
        if k % 2 == 0 {
            sum += term;
        } else {
            sum -= term;
        }
        k += 1;
    }
    sum
}

/// ⌊π · 10^digits⌋ by Størmer's formula:
/// π/4 = 44·atan(1/57) + 7·atan(1/239) − 12·atan(1/682) + 24·atan(1/12943).
fn stormer(digits: u32) -> BigInt {
    const GUARD: u32 = 10;
    let one = BigInt::from(10).pow(digits + GUARD);
    let quarter = BigInt::from(44) * atan_inverse(57, &one)
        + BigInt::from(7) * atan_inverse(239, &one)
        - BigInt::from(12) * atan_inverse(682, &one)
        + BigInt::from(24) * atan_inverse(12943, &one);
    quarter * BigInt::from(4) / BigInt::from(10).pow(GUARD)
}

/// ⌊π · 10^digits⌋ from Størmer's formula, computed on a worker thread.
#[vela::function]
fn stormer_digits(digits: u32, resolver: Resolver<BigInt>) {
    resolver.spawn_blocking(move || Ok::<_, Infallible>(stormer(digits)));
}

/// 4 / (1 + x²) at the intervals + 1 points of [0, 1], sampled on a worker thread.
#[vela::function]
fn simpson_samples(intervals: u32, resolver: Resolver<Typed<f64>>) {
    resolver.spawn_blocking(move || {
        let step = 1.0 / f64::from(intervals);
        let samples = (0..=intervals).map(|i| {
            let x = f64::from(i) * step;
            4.0 / (1.0 + x * x)
        });
        Ok::<_, Infallible>(Typed(samples.collect()))
    });
}

/// Multiplies samples by Simpson's weights, 1, 4, 2, 4, ..., 2, 4, 1, in place.
#[vela::function]
fn apply_simpson_weights(samples: &mut [f64]) {
    let last = samples.len().saturating_sub(1);
    for (i, sample) in samples.iter_mut().enumerate() {
        let weight = match i {
            0 => 1.0,
            _ if i == last => 1.0,
            _ if i % 2 == 1 => 4.0,
            _ => 2.0,
        };
        *sample *= weight;
    }
}

/// A claim the program checked, and what it saw.
#[vela::object]
struct Claim {
    statement: String,
    holds: bool,
    evidence: String,
}

/// The claims, in the order they were checked.
#[vela::class]
struct Ledger {
    claims: Vec<Claim>,
}

#[vela::methods]
impl Ledger {
    #[vela(constructor)]
    pub fn new() -> Ledger {
        Ledger { claims: Vec::new() }
    }

    /// Records a claim; its number.
    pub fn record(&mut self, claim: Claim) -> u32 {
        self.claims.push(claim);
        self.claims.len() as u32
    }

    /// Whether every claim holds.
    #[vela(getter)]
    pub fn proven(&self) -> bool {
        self.claims.iter().all(|claim| claim.holds)
    }

}

fn run(use_type_evidence: bool) -> Result<Value, vela::Error> {
    let mut rt = Rt::new();
    rt.set_options(Options { use_type_evidence });
    rt.module("proof")
        .functions(vela::functions![
            stormer_digits,
            simpson_samples,
            apply_simpson_weights
        ])?
        .class::<Ledger>()?;
    // From the file, so its imports (formulas.json, report.tsx) resolve beside it.
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/pi.ts");
    rt.run(path)
}

fn main() -> Result<(), vela::Error> {
    let typed = run(true)?;
    let generic = run(false)?;
    assert_eq!(typed, generic);
    let Value::String(report) = &typed else {
        return Err(format!("unexpected result: {typed:?}").into());
    };
    let report = String::from_utf16_lossy(report);
    println!("{report}");
    assert_eq!(report, EXPECTED);
    Ok(())
}
```

Run the complete example from the repository root with the pinned Rust toolchain:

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

The example exercises:

- **TypeScript:** interfaces, generics, tuple types, type-only imports, annotations and a JSDoc comment.
- **JSX:** a `.tsx` module with components, fragments, props spreading and a custom factory chosen by pragmas.
- **Modules:** a JSON import with an import attribute, and a TSX import.
- **BigInt:** exponentiation, division and `toString`.
- **RegExp:** named groups, backreferences and the `d` flag's match indices.
- **Date and JSON:** `Date.parse`, `getTime`, `getUTCFullYear` and `toISOString`; `JSON.stringify`.
- **Async code:** async functions, an async generator with `for await`, `Promise.all` and top-level `await`.
- **Other language features:** typed arrays iterated with `for...of`, destructuring, rest and spread, optional chaining and `??`, template literals, `Array.prototype.flat` and arrow callbacks.
- **The host side:**
  - async host functions completed on Rust worker threads;
  - `vela::BigInt` and `Typed<f64>` results;
  - an in-place `&mut [f64]` borrow of a `Float64Array`;
  - a `#[vela::object]` argument;
  - a `#[vela::class]` with a constructor, methods and a getter.

For repeated calls into compiled code, use `Rt::compile_file`, `Program::new`, and `Rt::call`. The embedding API also supports generated TypeScript declarations, execution limits, runtime counters, handles, `Persistent` roots, and an event loop a host can drive a turn at a time; see [docs/embedding.md](docs/embedding.md). The standalone `vela` CLI (below) can run source files that do not require a registered host module.

## What is implemented

Vela supports a growing subset of JavaScript and TypeScript. The π example covers many of the main language paths. The table below summarizes the broader supported surface:

| Area | Supported examples |
|---|---|
| Values and expressions | Primitives, arrays, objects, template literals, arithmetic, comparisons, bitwise operators, property access, optional chaining, nullish coalescing, and short-circuit and logical assignments. |
| Functions | Declarations, arrows, closures, recursion, default and rest parameters, spread arguments, `this`, `arguments`, generators, and async functions and generators. |
| Control flow | `if`, loops, `for...of`, `for await`, `for...in`, `switch`, labels, `break`, `continue`, and `try`/`catch`/`finally` with thrown values and catchable runtime errors. |
| Objects and classes | Computed properties, getters and setters, spread, prototype lookup, class fields, inheritance, `super`, static members, `new`, and `instanceof`. |
| Standard library | Common array and string methods, `Object` utilities, `Math`, numeric conversions, error classes, `Symbol`, `RegExp` (every flag, named groups, lookbehind), `Date` (local time from the system's zone database), `JSON`, `Map`, `Set`, `WeakMap`, `Promise`, timers, `BigInt`, `ArrayBuffer`, typed arrays, `DataView`, `Reflect`, and the URI functions (`encodeURIComponent`, ...). |
| TypeScript and JSX | `.tsx` and `.jsx` (which Node cannot run) with TypeScript's `jsx` settings; primitive type evidence with guarded fallback, interfaces and type aliases erased at compile time, destructuring, enums, namespaces, and parameter properties. |
| Modules and hosting | ES modules with top-level `await` and JSON imports, CommonJS (and `createRequire`), packages from `node_modules`, Node's built-in modules (below), host modules with functions, async functions and classes, generated host declarations, typed-array and BigInt interop, and values returned to Rust. |

Current gaps include `Intl`, `Proxy`, `WeakRef`, `SharedArrayBuffer`, and `import()` of a specifier only known at run time. Some supported features differ from JavaScript in edge cases. See [docs/language.md](docs/language.md) for the feature-by-feature status before relying on a particular behavior.

The VM provides configurable limits for steps, call depth, and live heap size. Its execution heap is garbage collected; each top-level call starts with fresh module state. Host values are copied across the boundary, so retained JavaScript object identity is not available through the public API.

## The command line

```sh
cargo install --path crates/vela   # or: cargo run --release -p vela -- <command>
vela run app.ts                    # compile and run; prints the last expression's value
vela repl                          # interactive TypeScript and JavaScript
vela lints                         # every lint and its default level
vela emit-ir app.ts / vela dis app.ts   # the IR and bytecode Vela makes
```

Problems the compiler can see are lints, as in Clippy, never refusals: `-A`, `-W` and `-D` set their levels (`-D warnings`). `--node 22` and `--typescript 5.4` pick which release's semantics to follow (also read from `package.json`), and `--conditions` and `--preserve-symlinks` resolve packages as Node's flags do.

`vela repl` is an editor that understands the code as you type it, without running it:

- **Completion from live values:** `[].ma` offers `map`, `"hello".to` offers `toUpperCase`, `new Date().get` offers `getFullYear`, and a session variable's members come from the object itself. Getters and functions are never called to find them.
- **Signatures while you type a call:** `path.join(` shows `join(...args: string[]): string`, from the function's own TypeScript source or the built-ins' declarations; it follows the innermost open call.
- **Imports:** `node:` built-ins, installed packages (their `exports` subpaths), relative files one folder at a time, and the names a module exports inside `import { }`.
- **Previews:** the value of a side-effect-free expression appears under the line before you press Enter.
- **Editing:** syntax highlighting, multi-line input that indents to its open brackets, ↑/↓ through the suggestion menu or the history, which is kept in `~/.vela_repl_history` (`VELA_REPL_HISTORY` moves or disables it). `_` is the last result; values print as Node's `util.inspect` prints them (maps, sets, promises, typed arrays).

## Node's built-in modules

With the `node` feature (on by default), `node:*` modules are Node 26's own library, ported to typed TypeScript in [crates/vela-node/lib](crates/vela-node/lib) with Node's structure kept (`primordials`, `internal/*`); where Node calls into C++, the port calls a Rust host function. Ported so far:

| Module | Notes |
|---|---|
| `assert`, `assert/strict` | Node's `AssertionError` diffs and deep equality. |
| `buffer` | `Buffer`, `atob`, `btoa` (also globals); encoding, search and comparison in Rust. |
| `console` | The global `console` too: groups, tables, timers, counters, `%` formats. |
| `diagnostics_channel`, `events` | As Node's, plus global `EventTarget`, `AbortController`, and `AbortSignal`. |
| `fs`, `fs/promises` | Core sync, callback, and promise APIs, `FileHandle`, `ReadStream`, `WriteStream`, and `rimraf`, backed by `vela-sys` (`vela:node/fs`). |
| `module` | `builtinModules`, `isBuiltin`, and `createRequire(import.meta.url)` in ES modules. |
| `os` | Every function, with the system calls in Rust (`vela-sys`). |
| `path` | All of it but `matchesGlob`. |
| `process` | An `EventEmitter` with `exit`, `beforeExit`, `uncaughtException`, `unhandledRejection`, `argv`, `env`, `hrtime`, `stdout`/`stderr`, and the rest of its core. |
| `querystring`, `url` | WHATWG `URL` and `URLSearchParams` (also globals), legacy `parse`/`format`, `fileURLToPath`, `pathToFileURL`. |
| `readline`, `readline/promises` | `Interface`, `createInterface`, `Readline`, `emitKeypressEvents`, and terminal cursor helpers. |
| `stream`, `stream/promises`, `stream/consumers` | `Readable`, `Writable`, `Duplex`, `Transform`, `PassThrough`, `pipeline`, `finished`, `compose`, `duplexPair`, and stream operators. |
| `string_decoder` | `StringDecoder` (UTF-8, UTF-16LE, base64, latin1, hex). |
| `timers`, `timers/promises` | `setTimeout`, `setInterval`, `setImmediate`, `scheduler`, and abortable promise timers. |
| `util`, `util/types` | Node's whole `inspect`, `format`, `getCallSites`, and type checks. |

Node's own test suite runs against Vela (`crates/vela/tests/node_suite.rs`, `VELA_NODE_SUITE=report`); 644 of Node 26.12.1's 5179 tests pass so far, with the list in [tests/node/passing.txt](tests/node/passing.txt) guarding against regressions. `child_process`, `http`, `net`, `worker_threads`, `vm` and `node:test` are next.

## Development and benchmarks

```sh
cargo test --workspace
cargo test --workspace --no-default-features
cargo run --release -p vela-bench
cargo bench -p vela-bench
```

The default build uses the threaded interpreter and the pinned nightly Rust toolchain. `--no-default-features` selects the reference `match` dispatch loop. `vela-bench` compares workloads with embedded QuickJS and, when available, Node.js with `--jitless`; the Criterion suite measures Vela configurations. These are prototype measurements, not compatibility tests.
