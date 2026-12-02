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

The prototype supports primitive values, `let` and `const`, assignment, arithmetic and comparisons, `if`, `while`, calls, and closures over function locals. Closures share captured bindings within one execution. First class function values are scoped to that execution. Module imports support named function exports and named host imports. The current subset excludes top-level lexical captures by exported function declarations, shadowing, objects, exceptions, async, and cyclic imports. Unsupported syntax produces an error with its source location. Function coercion is a runtime error in this prototype.

`Program::new` verifies the IR and lowers it once to flat bytecode: registers and locals get dense frame slots, block arguments become sequentialized moves, and calls and jumps are resolved to indices. Locals that no closure captures live in the frame; only captured locals get cells. Values are 16-byte `Copy` data with no reference counting: strings, cells and closures are indices into per-execution arenas. A `Vm` keeps its register stack, frame stack and arenas between calls, so a warmed-up runtime executes numeric, call, closure and host-call code without allocating (`tests/alloc.rs` enforces this). Calls use an explicit frame stack bounded by `Limits::call_depth`; the step budget is charged per call and per backward jump.

Arenas are cleared after each top-level call rather than collected, so one long execution that creates many strings or closures grows until it returns. Garbage collection, a stable C ABI, and a wider JavaScript subset are future work.

## Tests and benchmark

```sh
cargo test --workspace
cargo run --release -p vela-bench             # throughput against QuickJS and node --jitless
cargo run --release -p vela-bench -- fib      # only workloads whose name contains "fib"
cargo run --release -p vela --example fib     # startup and host-call cost
```

`vela-bench` runs each workload (`crates/vela-bench/workloads`) as one call of 10^6 to 10^7 iterations and reports the best of five runs, in ns per iteration. Vela runs in three configurations: no types, types, and wrong types, where a parameter annotation is edited to be wrong without changing what the program computes. QuickJS runs embedded through `rquickjs`, and `node --jitless` (V8's interpreter) runs when `node` is on the PATH. Every engine must return the same result. One more run with counting on prints per-iteration counters: instructions, typed and generic operations, guards, calls, and the total of guard failures.

Counting is off by default. `Vm::set_counting` (or `Rt::set_counting`) switches to a separately compiled copy of the interpreter loop, so code that is not counted runs exactly as it would without counters. `Vm::stats` returns the counters of the last call.

Typical results on an Apple Silicon laptop (ns per iteration, noisy to about ±10%):

| Workload | No types | Types | Wrong types | QuickJS | node --jitless |
|---|---|---|---|---|---|
| `num_loop` | 13.1 | 5.9 | 13.6 | 13.6 | 7.9 |
| `fib_rec` (per call) | 17.6 | 16.1 | 18.9 | 16.7 | 14.5 |
| `closure_call` | 21.8 | 17.9 | 19.6 | 20.7 | 13.1 |
| `str_concat` | 41.9 | 32.4 | 41.7 | 41.8 | 17.4 |
| `ts_calls_js` | 25.0 | 19.7 | 25.1 | 24.3 | 16.7 |

A wrong annotation falls back once at entry and then runs the same instructions as untyped code, because resume points that no guard targets are merged away. The exception is a function whose parameter annotation is wrong on every call (`fib_rec`, `closure_call`): each call pays for one failed guard. `tests/typed.rs` checks that annotated loops run without guards or generic operations. It also checks that wrong annotations, at entry, in the middle of a loop and in the middle of a statement, produce the same results as untyped execution.
