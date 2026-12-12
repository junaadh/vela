# Vela

Vela is an experimental, embeddable JavaScript and TypeScript runtime written in Rust. It parses source with SWC, compiles it to a shared intermediate representation, and runs it in a bytecode VM. Type annotations and local inference can select specialized operations; runtime guards fall back to JavaScript behavior when their assumptions do not hold.

Vela is a research prototype, not a drop-in replacement for Node.js or a browser engine. The supported language surface and its known differences are documented in [the language guide](docs/language.md).

## Quick start

The repository uses the Rust toolchain pinned in [`rust-toolchain.toml`](rust-toolchain.toml). From the repository root, save the following as `main.ts`:

```ts
function sumTo(limit: number): number {
  let total: number = 0;
  for (let i = 1; i <= limit; i++) {
    total += i;
  }
  return total;
}

sumTo(10);
```

```sh
cargo run -p vela -- run main.ts
# 55
```

The CLI prints the value of the last top-level expression statement. It also exposes the compiler output and accepts saved IR:

```sh
cargo run -p vela -- emit-ir main.ts > main.vir
cargo run -p vela -- run-ir main.vir
cargo run -p vela -- dis main.ts
```

Use `--no-types` with `run`, `emit-ir`, or `dis` to disable type evidence and local inference. Type annotations do not change JavaScript semantics: a failed guard transfers execution to generic code.

## A larger TypeScript example

Save this as `report.ts`. It combines TypeScript annotations, class inheritance and parameter properties, object and array spread, destructuring, optional chaining, closures, standard library methods, and exception handling:

```ts
interface Sample {
  sensor: string;
  value: number;
}

class Sensor {
  constructor(public name: string, public scale: number = 1) {}

  read(value: number): number {
    return value * this.scale;
  }
}

class CalibratedSensor extends Sensor {
  constructor(name: string, scale: number, public offset: number) {
    super(name, scale);
  }

  read(value: number): number {
    return super.read(value) + this.offset;
  }
}

function summarize(samples: Sample[], sensor: Sensor): string {
  const adjusted = samples.map(({ value }) => sensor.read(value));
  const total = adjusted.reduce((sum, value) => sum + value, 0);
  const metadata = { sensor: sensor.name, count: adjusted.length };
  const result = { ...metadata, total };
  return `${result.sensor}: ${result.total} across ${result.count} samples`;
}

const input = [{ sensor: "north", value: 2 }, { sensor: "north", value: 4 }];
const samples = [...input, { sensor: "north", value: 6 }];
const sensor = new CalibratedSensor(samples[0]?.sensor ?? "unknown", 2, 1);
let output = "";
try {
  if (samples.length === 0) throw new Error("no samples");
  output = summarize(samples, sensor);
} catch (error) {
  output = "failed: " + error.message;
}
output;
```

```sh
cargo run -p vela -- run report.ts
# north: 27 across 3 samples
```

Named imports work for local `.js` and `.ts` modules. For example, save these two files in the same directory:

```ts
// metrics.ts
export function average(values: number[]): number {
  let total = 0;
  for (const value of values) total += value;
  return total / values.length;
}
```

```ts
// use-metrics.ts
import { average } from "./metrics.ts";

const readings = [3, 6, 9];
`average: ${average(readings)}`;
```

```sh
cargo run -p vela -- run use-metrics.ts
# average: 6
```

## Embed Vela in a Rust host

Add the `vela` crate to a Rust project's dependencies. For a local checkout, point a path dependency at `crates/vela` in this repository:

```toml
[dependencies]
vela = { path = "/path/to/vela/crates/vela" }
```

The following program registers a host module, generates its TypeScript declaration, and runs TypeScript from a string:

```rust
use vela::{Rt, Value};

fn main() -> Result<(), vela::Error> {
    let mut rt = Rt::new();
    let mut host = rt.module("host");
    host.function("normalize", |text: &str| text.trim().to_uppercase())?;
    host.function("is_alert", |text: &str| text.starts_with("HIGH:"))?;

    let declaration = rt.declaration("host").expect("registered module");
    println!("{declaration}");

    let result = rt.run_source(
        "main.ts",
        r#"
            import { normalize, is_alert } from "host";
            const message = "HIGH: temperature";
            const status = is_alert(message) ? "ALERT" : "OK";
            `${status}: ${normalize(message)}`;
        "#,
    )?;
    assert_eq!(result, Value::from("ALERT: HIGH: TEMPERATURE"));
    println!("{result:?}");
    Ok(())
}
```

`Rt::run("main.ts")` runs a file instead. Compile once with `Rt::compile_file`, construct a `Program`, and use `Rt::call` when an application needs repeated calls into the same compiled code. The current host registration API accepts one JavaScript string argument and supports callbacks returning `()`, `f64`, `bool`, or `String`. Missing or non-string arguments produce an error. Generated declarations describe the registered callbacks.

## What is implemented

Vela supports a growing subset of JavaScript and TypeScript. The examples above cover common paths; these are the main feature groups available today:

| Area | Supported examples |
|---|---|
| Values and expressions | Primitives, arrays, objects, template literals, arithmetic, comparisons, bitwise operators, property access, optional chaining, nullish coalescing, and short-circuit and logical assignments. |
| Functions | Declarations, arrows, closures, recursion, default and rest parameters, spread arguments, `this`, and `arguments`. |
| Control flow | `if`, loops, `for...of`, `for...in`, `switch`, labels, `break`, `continue`, and `try`/`catch`/`finally` with thrown values and catchable runtime errors. |
| Objects and classes | Computed properties, getters and setters, spread, prototype lookup, class fields, inheritance, `super`, static members, `new`, and `instanceof`. |
| Standard library | Common array and string methods, `Object` utilities, `Math`, numeric conversions, and error classes. |
| TypeScript | Primitive type evidence with guarded fallback, interfaces and type aliases erased at compile time, destructuring, enums, namespaces, and parameter properties. |
| Modules and hosting | Top-level statements, named relative imports of exported functions, named host imports, generated host declarations, and values returned to Rust. |

Current gaps include asynchronous functions and promises, generators, regular expressions, `JSON`, `Map`, `Set`, `Date`, cyclic imports, and several module forms. Some supported features differ from JavaScript in edge cases. See [docs/language.md](docs/language.md) for the feature-by-feature status before relying on a particular behavior.

The VM provides configurable limits for steps, call depth, and live heap size. Its execution heap is garbage collected; each top-level call starts with fresh module state. Host values are copied across the boundary, so retained JavaScript object identity is not available through the public API.

## Development and benchmarks

```sh
cargo test --workspace
cargo test --workspace --no-default-features
cargo run --release -p vela-bench
cargo bench -p vela-bench
```

The default build uses the threaded interpreter and the pinned nightly Rust toolchain. `--no-default-features` selects the reference `match` dispatch loop. `vela-bench` compares workloads with embedded QuickJS and, when available, Node.js with `--jitless`; the Criterion suite measures Vela configurations. These are prototype measurements, not compatibility tests.

For an end-to-end embedding workload, see the [telemetry host example](crates/vela-bench/examples/host_app.rs). It loads TypeScript and JavaScript modules, calls a Rust host function, and checks the result against an independent Rust checksum.
