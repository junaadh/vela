# Vela

Vela is an experimental embeddable JavaScript and TypeScript VM. SWC parses both languages and Vela lowers their ASTs directly to a shared IR. TypeScript annotations and simple local inference can select a specialized operation after a runtime guard. If the guard fails, the interpreter uses JavaScript's rules for the supported values.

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

The assembly uses numbered registers and blocks. Registers are local to their block, and the arguments on a branch carry values to the destination. A guard refines its checked arguments only on its success edge. The verifier checks the version, register use, calls, and the number and types of arguments on every edge. Type slots record evidence and have no authority to change an operand's IR type.

The prototype supports primitive values, `let` and `const`, assignment, arithmetic and comparisons, `if`, `while`, calls, and closures over function locals. Closures share captured bindings within one execution. First class function values are scoped to that execution. Module imports support named function exports and named host imports. The current subset excludes top-level lexical captures by exported function declarations, shadowing, objects, exceptions, async, and cyclic imports. Unsupported syntax produces an error with its source location. Function coercion is a runtime error in this prototype.

`Program::new` verifies the IR and lowers it once to flat bytecode: registers and locals get dense frame slots, block arguments become sequentialized moves, and calls and jumps are resolved to indices. Locals that no closure captures live in the frame; only captured locals get cells. Values are 16-byte `Copy` data with no reference counting: strings, cells and closures are indices into per-execution arenas. A `Vm` keeps its register stack, frame stack and arenas between calls, so a warmed-up runtime executes numeric, call, closure and host-call code without allocating (`tests/alloc.rs` enforces this). Calls use an explicit frame stack bounded by `Limits::call_depth`; the step budget is charged per call and per backward jump.

Arenas are cleared after each top-level call rather than collected, so one long execution that creates many strings or closures grows until it returns. Garbage collection, a stable C ABI, and a wider JavaScript subset are future work.

## Tests and benchmark

```sh
cargo test --workspace
cargo run --release -p vela --example bench   # throughput, ns per iteration
cargo run --release -p vela --example fib     # startup and host-call cost
```

`bench` runs each workload long enough that per-call setup is noise and reports the best of five runs, with type evidence disabled and enabled. With evidence enabled the interpreter is currently slower: guards split blocks and every specialized result is boxed back into a local. Making evidence remove work is the next phase.
