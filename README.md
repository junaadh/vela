# Vela

Vela is an experimental embeddable JavaScript and TypeScript VM. SWC parses both languages and Vela lowers their ASTs directly to a shared IR. TypeScript annotations and simple local inference let the VM keep locals in typed slots and run number and string operations without checking types. A runtime guard protects every place where a value enters a typed slot. If the guard fails, execution continues in a generic copy of the function that follows JavaScript's rules.

## Run a program

Save this as `main.ts`.

```ts
function add(a: number, b: number) {
    return a + b;
}

add("release ", 2);
```

```sh
cargo run -p vela -- run main.ts
cargo run -p vela -- emit-ir main.ts > main.vir
cargo run -p vela -- run-ir main.vir
cargo run -p vela -- run --no-types main.ts
```

All three execution commands print `release 2`. The CLI displays the value of a final top-level expression statement. Named relative imports load explicit `.js` and `.ts` paths. Acyclic source modules initialize in dependency order.

## Embed in Rust

```rust
use vela::Rt;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut rt = Rt::new();
    rt.module("hello").function("hello", |name: &str| println!("{name}"))?;

    let declaration = rt.declaration("hello").unwrap();
    std::fs::write("hello.d.ts", declaration)?;
    rt.run("main.ts")?;
    Ok(())
}
```

```ts
import { hello } from "hello";
hello("ngb");
```

The prototype host adapter accepts one JavaScript string and converts it to a Rust `&str`. It reports failed conversions to the caller. The generated declaration reflects the registered callback's signature.

## IR and scope

The assembly (`vela-ir 2`) uses numbered registers and blocks. Registers are local to their block, and the arguments on a branch carry values to the destination. A guard refines its checked arguments only on its success edge. Every concrete type (`number`, `string`, `boolean`) is assignable to `value`, so a typed register can flow into a generic operation or a value parameter without boxing. Some generic operations have a proven result type: `js_sub`, `js_mul`, `js_div` and `js_neg` produce a number, `js_less` and `truthy` produce a boolean, and `js_add` with a string operand produces a string. `typed_get` and `typed_set` access a local that holds a concrete type, without TDZ or tag checks. The verifier rejects them on a captured local. The verifier checks the version, register use, calls, and the number and types of arguments on every edge. Type slots record evidence and have no authority to change an operand's IR type.

## Type evidence

With type evidence enabled (the default), the front end lowers each function twice into one IR function. The two copies share the frame's local slots.

- **The typed copy is the entry.** It checks annotated parameters once, at entry. A local holds a concrete type when it is annotated, or when its initializer's type is known (`let i = 0`), and no closure captures it. Reads of such a local are `typed_get`, and arithmetic and comparisons on them are `number_*` operations.
- **Writes are where guards go.** A write of a value whose type is already proven needs no guard. Any other write to a typed slot is guarded.
- **The generic copy is the fallback.** Before every local write, the generic copy starts a resume block whose parameters are the values the statement has computed so far. Both copies push exactly one value per evaluated expression, so a failed guard can jump to the matching resume block. It passes the typed copy's values in the same positions. A failed parameter guard jumps to the generic entry. Once a call has fallen back, it stays in the generic copy until it returns.

If a function ends up with no typed slot, it is lowered once more, without resume points. Closures capture only the enclosing bindings their body mentions.

The bytecode loader then removes the remaining overhead from typed code:

- It hoists constants out of loops.
- It maps a `typed_get` onto the local's own slot when the value is used before the local is next written.
- It folds an operation into the `typed_set` that consumes it.
- It fuses a comparison with the branch that consumes it.
- It gives a block with one predecessor its arguments' slots, so a guard's success edge needs no moves.

Every number instruction still checks its operands' tags. A violation is reported as an error, never as undefined behaviour, so the VM remains safe Rust.

The prototype supports primitive values, `let` and `const`, assignment and compound assignment (`+=`, `-=`, `*=`, `/=`, `%=`), `++` and `--`, arithmetic including `%`, unary `+`, `-`, `!`, `typeof` and `void`, relational and equality operators (`<`, `>`, `<=`, `>=`, `==`, `!=`, `===`, `!==`), `&&`, `||`, `??` and `?:`, `if`, `while`, `do...while`, `for` (a `let` in its head is a new binding in each iteration), unlabeled `break` and `continue`, calls, and closures over function locals. Closures share captured bindings within one execution. First class function values are scoped to that execution. Module imports support named function exports and named host imports. The current subset excludes top-level lexical captures by exported function declarations, shadowing, objects, exceptions, async, and cyclic imports. Unsupported syntax produces an error with its source location. [docs/language.md](docs/language.md) tracks every feature: supported, partial or missing. Function coercion is a runtime error in this prototype.

`Program::new` verifies the IR and lowers it once to flat bytecode: registers and locals get dense frame slots, block arguments become sequentialized moves, and calls and jumps are resolved to indices. Locals that no closure captures live in the frame; only captured locals get cells. Values are 16-byte `Copy` data with no reference counting: strings, cells and closures are indices into per-execution arenas. A `Vm` keeps its register stack, frame stack and arenas between calls, so a warmed-up runtime executes numeric, call, closure and host-call code without allocating (`tests/alloc.rs` enforces this). Calls use an explicit frame stack bounded by `Limits::call_depth`; the step budget is charged per call and per backward jump.

Arenas are cleared after each top-level call rather than collected, so one long execution that creates many strings or closures grows until it returns. Garbage collection, a stable C ABI, and a wider JavaScript subset are future work.

## Tests and benchmark

```sh
cargo test --workspace                          # threaded interpreter (the default)
cargo test --workspace --no-default-features    # the `match` loop, the reference
cargo run --release -p vela-bench             # throughput against QuickJS and node --jitless
cargo run --release -p vela-bench -- fib      # only workloads whose name contains "fib"
cargo bench -p vela-bench                       # Criterion: Vela's configurations and QuickJS
cargo bench -p vela-bench -- --save-baseline before   # then, after a change:
cargo bench -p vela-bench -- --baseline before        # what changed, with confidence intervals
cargo run --release -p vela --example fib     # startup and host-call cost
```

The interpreter dispatches by tail calls between instruction handlers (`become`, so the pinned nightly toolchain is required). The `match` loop it replaced stays as the reference: every test runs on both, and `--no-default-features` selects it, for tests and for `vela-bench`.

Use the Criterion bench to judge a change: it samples each workload many times, reports confidence intervals, and compares against a saved baseline. Its times are per entry call; divide by the workload's iteration count (the `count` in `crates/vela-bench/src/lib.rs`) for time per iteration. The `vela-bench` binary gives the cross-engine table and the counters.

`vela-bench` reports the best of five timed runs in nanoseconds per iteration, or per call for recursive Fibonacci. It checks that each Vela configuration, embedded QuickJS, and `node --jitless` return the same result. The Node comparison runs when `node` is on the PATH. A separate run collects instruction, operation, guard, and call counts.

| Vela configuration | What runs |
|---|---|
| No types | Original source with specialization disabled |
| Inferred | Primitive annotations removed from the benchmark source, with specialization enabled |
| Types | Original annotations with specialization enabled |
| Wrong types | A deliberately incorrect parameter annotation with specialization enabled |

Counting is off by default. `Vm::set_counting` (or `Rt::set_counting`) switches to a separately compiled copy of the interpreter loop, so code that is not counted runs exactly as it would without counters. `Vm::stats` returns the counters of the last call.

Example release run on Apple Silicon, in ns per iteration. The differences on recursive Fibonacci varied between reruns.

| Workload | No types | Inferred | Types | Wrong types | QuickJS | Node `--jitless` |
|---|---:|---:|---:|---:|---:|---:|
| `num_loop` | 13.57 | 6.17 | 5.78 | 13.18 | 14.21 | 8.03 |
| `fib_rec` (per call) | 16.57 | 16.77 | 16.48 | 18.88 | 16.98 | 14.11 |
| `closure_call` | 21.48 | 19.82 | 18.27 | 19.59 | 21.10 | 12.72 |
| `str_concat` | 41.52 | 33.77 | 32.31 | 41.96 | 39.76 | 16.57 |
| `ts_calls_js` | 24.57 | 21.30 | 19.84 | 25.09 | 26.08 | 16.15 |

Node `--jitless` was faster than annotated Vela on four of the five workloads. Its largest lead was in string concatenation, where it took 16.57 ns per iteration versus Vela's 32.31 ns. Vela led on the numeric loop at 5.78 ns versus Node's 8.03 ns. These figures measure steady throughput with Node's JIT disabled.

Across seven runs of the smaller iterative Fibonacci example, median execution went from 1.204 µs without specialization to 0.474 µs with it, a 2.54× speedup. Median compile and verify time rose from 10.26 µs to 18.70 µs. The toy host call took 53 ns end to end, versus 26 ns for its expression baseline. That comparison includes VM entry and the work in each program.

### Telemetry host workload

[The host application benchmark](crates/vela-bench/examples/host_app.rs) processes 10,000 batches of 32 telemetry samples. A TypeScript loop asks a Rust host module for each batch's threshold and calls a JavaScript scorer for each sample. Embedded QuickJS loads the same modules with the TypeScript annotations removed and the same Rust callback. Every result must match an independent Rust checksum.

```sh
cargo build --release -p vela-bench --example host_app
for mode in vela-generic vela-inferred vela-typed quickjs; do
  target/release/examples/host_app "$mode"
done
```

Run each mode in a fresh process to compare peak RSS. Startup includes runtime setup, file loading, compilation, and module initialization. Throughput uses the median of five calls after warmup. Peak RSS covers the whole process and is reported on macOS and Linux.

| Mode | Startup | Batch workload | Peak RSS |
|---|---:|---:|---:|
| Vela generic | 267 µs | 11.86 ms | 3.14 MiB |
| Vela inferred | 267 µs | 10.08 ms | 3.28 MiB |
| Vela typed | 271 µs | 9.78 ms | 3.30 MiB |
| QuickJS | 194 µs | 12.69 ms | 3.00 MiB |

These are medians from five fresh processes per mode on Apple Silicon. All runs returned the checksum `586682`. Typed Vela completed the workload sooner, and QuickJS started sooner and used less process memory. Inference captured most of the observed throughput gain. A runtime feedback baseline is still pending.

## Feasibility

Typed execution is viable for the current subset. In the annotated numeric loop, the interpreter goes from 12 instructions per iteration to 5, with no guard in the loop body. A wrong entry annotation falls back once and runs near generic speed. Recursive Fibonacci and the closure workload exercise the case where a guard can fail on every call. [The typed execution tests](crates/vela/tests/typed.rs) also check fallback at entry, during a loop, and partway through an expression.

Local inference accounts for most of the observed gains. The numeric loop reached 6.17 ns with inference alone and 5.78 ns with annotations.

The Rust host API and generated declarations give the current subset a concrete embedding use case. A general purpose runtime needs broader JavaScript semantics and a way to reclaim memory during long calls. Decide how hosts root values and how long handles remain valid before stabilizing the C ABI. The benchmark suite does not measure compatibility with real applications or demand for the product.

I’d continue with one representative host application. Measure startup, throughput, and peak memory against QuickJS, and use the same workload to test how much annotations add beyond inference and runtime feedback.
