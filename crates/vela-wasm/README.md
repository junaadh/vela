# vela-wasm

Vela as one WebAssembly module with a C interface: no JavaScript glue, no file system, no Node library. For a page or a worker that runs people's scripts and applies what they ask for.

```sh
sh crates/vela-wasm/build.sh          # dist/vela.wasm, and its size
node crates/vela-wasm/tests/embed.mjs # drives it as a page does; the shortest example there is
```

## Imports (`env`)

| | |
|---|---|
| `vela_now() -> f64` | milliseconds, never going back |
| `vela_wall() -> f64` | milliseconds since 1970 |
| `vela_random() -> f64` | in [0, 1) |

## Exports

Text is UTF-8 in `memory`, given as a pointer and a length (`u32`), in a buffer from `vela_alloc`. Functions that give `outLen` leave JSON at `vela_out_ptr(handle)`, there until the next call. Take `memory.buffer` anew after every call: memory may have grown.

| | |
|---|---|
| `vela_alloc(len) -> ptr`, `vela_dealloc(ptr, len)` | 0 when refused (over 16 MB) |
| `vela_new(config, len) -> handle`, `vela_free(handle)` | 0 for a bad configuration |
| `vela_run(handle, src, srcLen, input, inputLen) -> outLen` | runs a program in a new realm; the one before and its callbacks are gone |
| `vela_dispatch(handle, callback, input, inputLen, args, argsLen) -> outLen` | calls a callback; `args` is a JSON array |
| `vela_release(handle, callback)` | forgets a callback |
| `vela_inspect(handle, src, srcLen, view) -> outLen` | 0 IR, 1 bytecode, 2 lints, of the program alone |

Configuration, all of it optional:

```json
{ "modules": { "site": "export ... (TypeScript)" },
  "limits": { "steps": 10000000, "heapBytes": 16777216, "callDepth": 5000,
              "effects": 10000, "effectBytes": 1048576, "callbacks": 1024 } }
```

A run or a call gives `{ "outcome", "report", "effects" }`, an inspection `{ "ok", "text" }`. The outcomes:

- `ok`: it ended, or a top-level `await` waits. A later call may settle that.
- `compile`: it does not compile. `report` says why.
- `fault`: something was thrown or rejected and not caught, or a limit was passed. The handle works on.
- `stale`: there is no such callback any more.
- `error`: the host's input or arguments are not JSON.

`report` has ANSI colours, and lints even when all is well. Effects from before a fault are given too.

## `vela:host`

```ts
emit(fn: string, ...args: unknown[]): void // an effect: { fn, args, callback? }
input(): unknown                           // the JSON given to this run or call
```

`args` are copied as JSON. One of them may be a function: it is left out of `args`, kept, and its id is `callback`. `console.log`, `info`, `warn`, `error` and `debug` are effects named so, with the formatted line.

Modules are found by their exact name in `modules`. One whose name ends in `.tsx` may have JSX, which imports `react/jsx-runtime`: give that as a module too.

## What to know

- **Memory** never shrinks in WebAssembly. An instance starts at 9 MB; a program that fills its heap can take about five times `heapBytes`.
- **An exception from a call** (code nested hundreds deep, past the host's own stack; no memory left) leaves the instance unusable: make a new one from the same `WebAssembly.Module`, some 10 ms.
- **A regular expression** spends `steps` as it matches, one for each part of the pattern tried and each character a repeat runs over, so one that backtracks without end is a "fault" like an endless loop. What it needs to backtrack with counts against `heapBytes`.
- **Not there:** timers, `Intl` (so `toLocaleString` is `toString`), `eval` and `new Function`, time zones but UTC, the word dictionaries of Chinese, Japanese, Thai and the like.
