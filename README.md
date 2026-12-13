# Vela

Vela is an experimental JavaScript and TypeScript runtime for Rust applications. It compiles source with SWC into a bytecode VM. Type annotations and local inference select specialized operations when possible; runtime guards preserve JavaScript behavior when those assumptions fail.

Vela is a research prototype. See the [language guide](docs/language.md) for supported features and known differences from JavaScript.

## One example: a three-part check of π with a Rust host

This example checks π three independent ways and records each claim in a ledger kept by a Rust class:

1. **Machin = Størmer.** TypeScript evaluates Machin's formula, `π = 16·atan(1/5) − 4·atan(1/239)`, in exact fixed-point `BigInt` arithmetic. Rust evaluates Størmer's four-term formula, `π/4 = 44·atan(1/57) + 7·atan(1/239) − 12·atan(1/682) + 24·atan(1/12943)`, with `vela::BigInt` on a worker thread. The two agree to 60 digits.
2. **Simpson converges at order 6.** Rust samples `4 / (1 + x²)` on worker threads and returns `Float64Array`s; a Rust function applies Simpson's weights in place through a `&mut [f64]`; an async generator streams the estimates. Halving the step divides the error by 2⁶ = 64, not the textbook 2⁴ = 16, because the integrand's third derivative vanishes at both endpoints and the leading error term cancels.
3. **The 60 digits round to `Math.PI`.**

The program's last statements run under top-level `await`: the BigInt series, Størmer's digits and the Simpson refinement run together under one `Promise.all`.

The TypeScript program is [examples/pi.ts](examples/pi.ts):

```ts
import { applySimpsonWeights, Ledger, simpsonSamples, stormerDigits } from "proof";

// Three independent checks of π, each recorded as a claim in a Rust ledger.
//
// 1. Machin's formula, π = 16·atan(1/5) − 4·atan(1/239), evaluated here in exact
//    fixed-point BigInt arithmetic, agrees to 60 digits with Størmer's four-term formula,
//    π/4 = 44·atan(1/57) + 7·atan(1/239) − 12·atan(1/682) + 24·atan(1/12943), which
//    Rust evaluates on a worker thread.
// 2. Composite Simpson integration of 4 / (1 + x²) on [0, 1] converges at order 6, not
//    the textbook 4: the integrand's third derivative vanishes at both endpoints, so the
//    leading error term cancels and halving the step divides the error by 2⁶ = 64.
// 3. The 60-digit value, cut to 16 significant digits, is the double `Math.PI`.

const DIGITS = 60;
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

/** ⌊π · 10^digits⌋ by Machin's formula. */
async function machinDigits(digits: number): Promise<bigint> {
  const one = 10n ** BigInt(digits + GUARD);
  const pi = 16n * atanInverse(5n, one) - 4n * atanInverse(239n, one);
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
const [machin, stormer, estimates] = await Promise.all([
  machinDigits(DIGITS),
  stormerDigits(DIGITS),
  collect(refine(8, 4)),
]);

const ledger = new Ledger();

ledger.record({
  statement: `Machin = Størmer to ${DIGITS} digits`,
  holds: machin === stormer,
  evidence: digitsText(machin),
});

const orders = estimates.slice(1).map((estimate, i) => Math.log2(estimates[i].error / estimate.error));
ledger.record({
  statement: "Simpson converges at order 6",
  holds: orders.every((order) => Math.abs(order - 6) < 0.05),
  evidence: orders.map((order) => order.toFixed(3)).join(", "),
});

const rounded = Number(machin / 10n ** BigInt(DIGITS - 15)) / 1e15;
ledger.record({
  statement: "the BigInt value rounds to Math.PI",
  holds: rounded === Math.PI,
  evidence: `${rounded}`,
});

ledger.report();
```

The Rust runner is [crates/vela/examples/pi.rs](crates/vela/examples/pi.rs). It registers the `proof` host module: two async host functions that settle their promises from the worker pool (`Resolver::spawn_blocking`), a typed-array slice function, a `#[vela::object]` struct that crosses as a plain object, and a `#[vela::class]` whose objects carry a Rust value. It runs the program with and without type evidence and checks that both give the same report:

```rust
//! Three independent checks of π: BigInt series in TypeScript against Størmer's formula
//! in Rust, Simpson integration's order of convergence over typed arrays sampled on Rust
//! worker threads, and the rounding of the exact digits to `Math.PI`. A Rust class keeps
//! the ledger of claims.

use std::convert::Infallible;
use vela::prelude::*;
use vela::{Options, Rt, Value};

const SOURCE: &str = include_str!("../../../examples/pi.ts");
const EXPECTED: &str = "\
✓ 1. Machin = Størmer to 60 digits: 3.141592653589793238462643383279502884197169399375105820974944
✓ 2. Simpson converges at order 6: 5.998, 6.000, 5.999
✓ 3. the BigInt value rounds to Math.PI: 3.141592653589793
3/3 claims hold ∎";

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

    /// One line per claim, then the verdict.
    pub fn report(&self) -> String {
        let mut lines: Vec<String> = self
            .claims
            .iter()
            .enumerate()
            .map(|(i, claim)| {
                let mark = if claim.holds { "✓" } else { "✗" };
                format!("{mark} {}. {}: {}", i + 1, claim.statement, claim.evidence)
            })
            .collect();
        let held = self.claims.iter().filter(|claim| claim.holds).count();
        let verdict = if self.proven() { "∎" } else { "not proven" };
        lines.push(format!(
            "{held}/{} claims hold {verdict}",
            self.claims.len()
        ));
        lines.join("\n")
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
    rt.run_source("examples/pi.ts", SOURCE)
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
# 3/3 claims hold ∎
```

The example exercises:

- **TypeScript:** interfaces, generics, annotations and a JSDoc comment.
- **BigInt:** exponentiation, division and `toString`.
- **Async code:** async functions, an async generator with `for await`, `Promise.all` and top-level `await`.
- **Other language features:** typed arrays iterated with `for...of`, destructuring, template literals and arrow callbacks.
- **The host side:**
  - async host functions completed on Rust worker threads;
  - `vela::BigInt` and `Typed<f64>` results;
  - an in-place `&mut [f64]` borrow of a `Float64Array`;
  - a `#[vela::object]` argument;
  - a `#[vela::class]` with a constructor, methods and a getter.

For repeated calls into compiled code, use `Rt::compile_file`, `Program::new`, and `Rt::call`. The embedding API also supports generated TypeScript declarations, execution limits, runtime counters, handles, `Persistent` roots, and an event loop a host can drive a turn at a time; see [docs/embedding.md](docs/embedding.md). The standalone `vela` CLI can run source files that do not require a registered host module.

## What is implemented

Vela supports a growing subset of JavaScript and TypeScript. The π example covers many of the main language paths. The table below summarizes the broader supported surface:

| Area | Supported examples |
|---|---|
| Values and expressions | Primitives, arrays, objects, template literals, arithmetic, comparisons, bitwise operators, property access, optional chaining, nullish coalescing, and short-circuit and logical assignments. |
| Functions | Declarations, arrows, closures, recursion, default and rest parameters, spread arguments, `this`, `arguments`, generators, and async functions and generators. |
| Control flow | `if`, loops, `for...of`, `for await`, `for...in`, `switch`, labels, `break`, `continue`, and `try`/`catch`/`finally` with thrown values and catchable runtime errors. |
| Objects and classes | Computed properties, getters and setters, spread, prototype lookup, class fields, inheritance, `super`, static members, `new`, and `instanceof`. |
| Standard library | Common array and string methods, `Object` utilities, `Math`, numeric conversions, error classes, `Symbol`, `RegExp` (every flag, named groups, lookbehind), `Date` (local time from the system's zone database), `JSON`, `Map`, `Set`, `WeakMap`, `Promise`, timers, `BigInt`, `ArrayBuffer`, typed arrays, and `DataView`. |
| TypeScript and JSX | `.tsx` and `.jsx` (which Node cannot run) with TypeScript's `jsx` settings; primitive type evidence with guarded fallback, interfaces and type aliases erased at compile time, destructuring, enums, namespaces, and parameter properties. |
| Modules and hosting | ES modules with top-level `await` and JSON imports, CommonJS, packages from `node_modules`, host modules with functions, async functions and classes, generated host declarations, typed-array and BigInt interop, and values returned to Rust. |

Current gaps include `Intl`, `import()` and `import.meta`. Some supported features differ from JavaScript in edge cases. See [docs/language.md](docs/language.md) for the feature-by-feature status before relying on a particular behavior.

The VM provides configurable limits for steps, call depth, and live heap size. Its execution heap is garbage collected; each top-level call starts with fresh module state. Host values are copied across the boundary, so retained JavaScript object identity is not available through the public API.

## Development and benchmarks

```sh
cargo test --workspace
cargo test --workspace --no-default-features
cargo run --release -p vela-bench
cargo bench -p vela-bench
```

The default build uses the threaded interpreter and the pinned nightly Rust toolchain. `--no-default-features` selects the reference `match` dispatch loop. `vela-bench` compares workloads with embedded QuickJS and, when available, Node.js with `--jitless`; the Criterion suite measures Vela configurations. These are prototype measurements, not compatibility tests.
