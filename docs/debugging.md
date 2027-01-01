# Debugging tools (design)

A plan for the `vela` command line's debugging features. Nothing here is built yet; each
part says what it needs from the compiler or the VM. Proposed 2026-12-12, to be taken up
after the current language work.

## What exists

- `vela dump ir <file>`: the IR as text; `vela run-ir` runs it back.
- `vela dump bytecode <file>`: the bytecode.
- `vela dump native <file>`: the functions that have no machine code for all they do, and which instructions in
  them have none. It looks at all files of the program, CommonJS ones too. A function that is not listed has
  machine code, and can still go back to the interpreter (see `--native=only` in [sea.md](sea.md)).
- Errors carry a stack (`file:line:column` per frame), from the VM's map of bytecode
  positions to source locations.
- `Rt::set_counting` and `Rt::stats`: execution counters, reachable only from Rust.
- `vela lints`, `-A`/`-W`/`-D`.

## Tier 1: seeing what happened (no VM changes)

### `vela resolve <specifier> --from <file> [--require] [--conditions <c>]`

Every step of one resolution, as Node takes it: the directories searched, the
`package.json` files read, the `exports` or `imports` key and condition that matched,
the candidates `require` tried, the symbolic links followed, and the result or Node's
error with its code. The resolver (`vela-front/src/packages.rs`) records the steps into
a trace when asked; resolving normally records nothing.

### `vela graph <file>`

The module graph from an entry: each module's path and kind (ES module, CommonJS,
JSON, host, types only), each specifier and what it resolved to, the export names Node's
lexer found for a CommonJS module, and cycles. Text by default, `--format json` and
`--format dot` for tools. The compiler already holds all of this after linking.

### `vela run --stats`

The counters `Rt::stats` gives, printed after the run: instructions, calls, guard
failures, allocations, collections.

### `vela run --trace <events>`

One line per event on stderr, `file:line:column` first. Events, comma-separated:

- `throws`: every `throw` and VM error, caught ones too, with the value thrown.
- `guards`: each time typed code falls back to the generic copy, with the guard that
  failed and the type it saw.
- `calls`: function entries and returns (with `--trace-filter <name>` to limit them).
- `gc`: each collection, with heap sizes before and after.
- `modules`: each module as it starts and finishes running, with `require` calls.

Needs a hook in the VM that costs nothing when tracing is off: a flag checked on the
slow paths (throw, guard failure, collection) and a separate dispatch for `calls`.

## Tier 2: interactive debugging

### `vela debug <file>`

A command-line debugger: `break file:line` (and `break function`), `run`, `continue`,
`step`, `next`, `finish`, `backtrace`, `frame n`, `locals`, `print <expression>`,
`catch` (stop on throws). Needs:

- breakpoints: a per-instruction check in a debug build of the dispatch loop, or patching
  the instruction at the breakpoint, using the existing position-to-source map;
- local variable names: the compiler's slot names (`Function::names`), kept in the
  program instead of dropped;
- `print`: compiling an expression against a frame's scope, read-only at first.

Best done after `async`/`await`, since stepping across `await` decides how the
debugger tracks frames.

### Inspector protocol

Later: the Chrome DevTools protocol (`--inspect`) on the same hooks, for VS Code and
Chrome.
