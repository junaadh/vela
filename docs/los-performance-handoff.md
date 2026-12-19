# LOS performance handoff

2026-12-19 · macOS · master at `2bfef26` plus uncommitted changes. The latest release executable has SHA-256 `1d6c644b5f0d61706d0611b7508ae581492d0fa3feb40c31bd0f6f3c29fa1122`; the first table below measured `7e7b211e719e315b3b29fe6943ffcb8fa01a6d74f9105933b1914e5fe770d4d1`, before the cache cleaned up after itself; the section "one way to call" measured `f4d887e61f917ebb5da48f92c61fda6cdfdf25c6e75049cde18827182e586567`; the one the sections from "Earlier update" on measured was `d62002153f03b001fd8b681d08beedf0358213a8d41f80d8fc72153498fec06b`. Preserve the working tree. Checking out HEAD alone loses the fixes.

## Latest update: compiled code kept between runs

The customer app on loopback, medians of 7 alternating runs (3 for the first start and for logins), every request answered 200:

| | Cache off | First start | Later starts | Node 22.23.1 |
|---|---:|---:|---:|---:|
| Ready, ms | 1,058 | 1,102 | 576 | 491 |
| Startup CPU, s | 1.06 | 1.10 | 0.58 | 0.65 |
| Startup and 60 logins, CPU s | 3.23 | not measured | 2.72 | 2.21 |
| Memory after 60 logins, MiB | 494 | not measured | 462 | 408 |

The logins with the cache off were measured on the build just before the cache. The first start after a new build of Vela took 1.8 to 1.9 s to be ready in both tries, with the same CPU time as other first starts; the cause was not looked into.

- [cache.rs](../crates/vela-front/src/lint/repl/cache.rs) keeps the IR of each file `require` loads and of the functions compiled when first called, 28 MB for this app. What it is checked against, where it is and how to turn it off: [language.md](language.md#compiled-code-kept-between-runs).
- `compile_eval` asks it first. A function that is not in it compiles its file again, then is added.
- It is written from another thread while the program waits for something, when at least 64 KiB is new and either 3 s have passed or the code doubled, and at the end of a run. Before, a server stopped by a signal compiled changed files again on every start until they came to as much as the saved code.
- Old files are removed without being asked (`sweep`): 14 days unused, or over 512 MiB together.
- Loading still lowers the IR to bytecode on every start. Keeping bytecode instead needs its ids relocated.

Against Bun 1.4.2, medians of 5 alternating runs, 300 logins each, every one answered 200, Vela with its cache filled:

| | Vela | Bun 1.4.2 | Node 22.23.1 |
|---|---:|---:|---:|
| Ready, ms | 582 | 533 | 498 |
| Startup CPU, s | 0.58 | 0.63 | 0.66 |
| First 60 logins, CPU s | 2.15 | 1.46 | 1.74 |
| Next 240 logins, CPU s | 8.54 | 5.10 | 5.78 |
| Next 240 logins, elapsed s (with `curl`) | 11.37 | 7.77 | 8.52 |
| Memory ready, MiB | 327 | 279 | 217 |
| Memory after 300 logins, MiB | 465 | 844 | 463 |

Calls from `node:` modules into Rust now pass their arguments in the caller's frame like all others. Their speed did not change (`process.uptime` 68 to 67 ns, `performance.now` 85 to 86).

Tests: [code_cache.rs](../crates/vela/tests/code_cache.rs). Full run: 691 pass, 1 old failure (`bare_vela_requires_a_subcommand`). Do not set `VELA_CODE_CACHE` for the whole run: a worker test checks that no `VELA_` variable is visible. The Node suite was not run.

## Earlier update: one way to call, and startup

60 logins, medians of 4 alternating runs, every login answered 200: 2.28 s before, 2.21 s now, Node 22.23.1 1.70 s. Startup 1.14 to 1.07 s of CPU, Node 0.64 s. Memory unchanged (495 MiB after 60 logins, Node 370). The measured build lacked only a later one-line fix to the REPL.

One calling convention, so that a later JIT only has to change what a function's entry points to:

- Every frame starts with the arguments, above the caller's frame. `Vm::open_frame` in [lib.rs](../crates/vela-vm/src/lib.rs) makes all of them.
- A built-in done in Rust has an entry of its own, `Leaf` in [direct.rs](../crates/vela-vm/src/heap/direct.rs): receiver and argument slice in, one value out. Call sites remember string and array methods as they do others.
- Addon functions take the same path, with no hidden JavaScript function or argument array between. Their arguments are still copied into a list of handles.

Nanoseconds per call from a required file, loop included:

| Call | Before | Now | Node 22, no JIT | Node 22 |
|---|---:|---:|---:|---:|
| JavaScript function | 10.5 | 10.4 | 11.7 | 0.2 |
| JavaScript method | 13.2 | 13.7 | 13.3 | 0.2 |
| `Array.isArray` | 27 | 12 | 10 | 0.5 |
| `hasOwnProperty` | 49 | 21 | 12 | 3 |
| `Map.get` | 49 | 23 | 12 | 1 |
| `charCodeAt` | 27 | 12 | 11 | 0.2 |
| `startsWith` | 32 | 18 | 13 | 1 |
| `slice` of a string | 23 | 21 | 15 | 3 |
| `performance.now` | 489 | 86 | 78 | 17 |
| addon (`bcrypt` `get_rounds`) | 355 | 103 | 78 | 64 |

Startup: the passes for `import()`, `import.meta` and literal `eval`, and for JSDoc types, run only for files that have them (1.10 to 1.07 s, 7 runs each, no overlap). Files are read into a buffer of their size: 2,780 files take 64 ms instead of 73 (Node 37), which did not measurably change startup.

Where startup goes now (about 960 ms of samples of the main thread, before those passes were skipped): compiling 387, running JavaScript 256, parsing 155, lowering to bytecode 82, file access 43. Node is ready after 495 ms for 0.66 s of CPU, so part of its work is on other threads; Vela does all of it on one (1,065 ms).

Fixed:

- A program that replaces `slice`, `indexOf`, `includes`, `push`, `pop` or `join` on a prototype was ignored.
- `Array.prototype` methods called on a string: `slice`, `indexOf`, `lastIndexOf`, `reduce` and `reduceRight` threw, and callbacks were given the string, not its wrapper. `reduce` of something without a length did not throw.
- `readFileSync(directory, "utf8")` blamed `open`, with a path; Node says `read`, without one.

Tests: `call_paths` and `read_file` in [parity](../crates/vela/tests/fixtures/parity) agree with Node 22 and 26. Full run: 684 pass, 1 old failure (`bare_vela_requires_a_subcommand`). The Node suite was not run.

Found, not fixed: `statSync` takes about 12 µs, Node 1 to 2; most of it is the ported TypeScript around the call.

## Earlier update: text, regular expression and date built-ins

60 logins, medians of 4 alternating runs, every login answered 200: 2.27 s, Node 22.23.1 1.72 s. Startup 1.16 s, Node 0.73 s. Two changes led here:

- The built-ins below gave about 3% (30 logins, medians of 3: 1.29 to 1.25 s, close to the noise).
- The heap may now grow 250% over its live size between collections, from 125% (`GROWTH_PERCENT` in [heap.rs](../crates/vela-vm/src/heap.rs)): 2.33 to 2.27 s in every round, for about 40 MiB more after 60 logins (456 to 497). 400% gave nothing more. A string-id guard in fact capped it at about 180% until 2026-12-19 (ledger §9).

The VM now does these itself, when a program could not notice: `match`, `replace` and `replaceAll` (a text, `$` patterns or a function), `split` with a string, regular expression literals, `new RegExp`, `new Date` with at most one argument, `Date.now`, `getTime`, `valueOf` and `toISOString`. Nanoseconds per call from a required file:

| Call | Before | Now | Node 22, no JIT | Node 22 |
|---|---:|---:|---:|---:|
| `match` with a capture | 1,162 | 230 | 47 | 32 |
| `replace` with a function | 1,203 | 365 | 169 | 131 |
| `new RegExp` | 590 | 63 | 49 | 39 |
| `new Date(n)` | 334 | 37 | 30 | 23 |
| `split("/")` | 326 | 119 | 28 | 17 |
| regular expression literal | 140 | 51 | 9 | 0 |

The JIT is not why LOS is slower: without it, Node took 0.83 s for 30 logins, against 0.97 s with it.

Where a login's time goes now (native samples of the main thread, before the change of budget): `JSON.parse` 16%, collection 12%, `JSON.stringify` 9%, regular expressions about 5%. The rest is the interpreter and property access, spread thin.

Tests: `native_text` (1,064 cases) agrees with Node 22 and 26. Full run: 682 pass, 1 old failure (`bare_vela_requires_a_subcommand`). The Node suite was not run.

Found, not fixed: a class as `replace`'s function does not throw; `new Date("5")` is invalid, where Node reads May 2001; Node 26 no longer looks up `Symbol.split` and `Symbol.replace` on strings, Vela and Node 22 do.

## Earlier update: signals and small built-ins

30 logins, medians of 3 alternating runs, every login answered 200: 1.45 s before, 1.29 s after, Node 22.23.1 1.00 s. Startup (1.25 s, Node 0.71 s) and memory (362 MiB ready, Node 229) unchanged.

Built-ins:

- The VM does 28 common built-ins itself ([direct.rs](../crates/vela-vm/src/heap/direct.rs)) when nothing a program could notice differs; otherwise the TypeScript one runs as before.
- `map`, `forEach`, `filter`, `some`, `every`, `find`, `findIndex` and `reduce` loop in the VM (`Vm::each_element` in [lib.rs](../crates/vela-vm/src/lib.rs)), so an element costs one call between programs instead of two. `reduce` does so only when given a first value.
- `TextEncoder.encode` makes its bytes in one native call.

Nanoseconds per call from a required file:

| Call | Before | Now | Node 22.23.1 |
|---|---:|---:|---:|
| `Array.isArray` | 70 | 29 | 1 |
| `hasOwnProperty` | 243 | 53 | 3 |
| `Object.keys` | 190 | 129 | 5 |
| `Object.assign` | 616 | 147 | 17 |
| `startsWith` | 187 | 34 | 6 |
| `Map.get` | 154 | 57 | 0 |
| `map`, 3 elements | 430 | 147 | 14 |
| `map`, 20 elements | 3,009 | 585 | 29 |
| `encode`, 14 characters | 805 | 258 | 138 |

Signals:

- `process.on("SIGINT", ...)` and the other signals reach their listeners, as in Node ([signal.ts](../crates/vela-node/lib/internal/process/signal.ts), [signal.rs](../crates/vela-sys/src/signal.rs)). LOS now shuts down gracefully and exits with 0.
- Vela resets signals ignored by the process that started it, as Node does.

Tests: `direct_calls`, `each_element` and the signal tests agree with Node. The last full run had 680 passes and 2 failures: `bare_vela_requires_a_subcommand`, from before, and `a_new_run_drops_the_futures_of_the_last`, a race in the test (1 failure in 60 runs). The race is fixed (0 in 300) and the affected suites pass; the product code did not change after the full run. The Node suite was not run.

Found, not fixed:

- Stack traces leave out built-ins such as `at Array.map (<anonymous>)`.
- In a sloppy `.cjs` function `this` is `undefined`, or a bare primitive, where Node gives `globalThis` or an object.
- `.call` on a class does not throw; `String.call(null, 5)` and `Array.call(null, 1, 2)` throw where Node works.

## Earlier update: regular expression calls

30 logins, medians of 3 alternating runs, every login answered 200: 1.53 s before, 1.41 s after, Node 22.23.1 0.93 s. Startup and memory unchanged.

- A login calls `exec` about 11,600 times, `replace` 6,100 and `test` 3,600. Each went through several functions of the built-ins.
- [Heap::regexp_call](../crates/vela-vm/src/heap/regexp.rs) does them itself when the pattern and `RegExp.prototype` are as Vela made them and the text is a string. The flags `y` and `d`, named groups, a replacement with `$` and anything a program changed still go to the built-ins.
- A pattern starting with `^` is tried only at the start, where it used to be tried at every position.
- Nanoseconds per call from a required file, before and after: `exec` without a match 439 and 53, `test` 481 and 53, `replace` without a match 468 and 68, with one 593 and 284.
- Code in the entry file is linked with the built-ins, and `exec` and `test` there do not take this path yet. Measure through `require`, as LOS runs.
- JSON and UTF-8 are not the gap: on a 0.8 MB text they take about as long as in Node.
- Tests: `regexp_calls` agrees with Node 22 and 26. In the last full run 675 passed and 3 failed: `bare_vela_requires_a_subcommand`, from before, and two tests since corrected, whose suites were run again. The product code did not change after that run.

Next, by samples in a login: `Array.map` and `Array.isArray` (17,000 calls, mostly Prisma), `TextEncoder.encode` (it scans the text twice and copies it), regular expression literals, `Object.assign` and `Object.keys`.

## Earlier update: startup

The direction is now speed only; memory work has stopped and `mimalloc` is not wanted.

Medians of 3 alternating runs, every login answered 200:

| | Startup CPU (s) | 30 logins CPU (s) | Ready (MiB) |
| --- | --- | --- | --- |
| Before | 1.71 | 1.53 | 365 |
| Now | 1.24 | 1.53 | 368 |
| Node 22.23.1 | 0.71 | 1.01 | 230 |

- [Files](../crates/vela-front/src/packages.rs) keeps what resolving found, as Node does: `package.json` files, real paths and `require` results. What was missing is looked for again. This gave the most: 1.72 to 1.44 s.
- One walk ([Special](../crates/vela-front/src/modules.rs)) finds decorators, `using`, regular expressions and `new.target`. Walks whose answer is known or cannot matter are skipped.
- Collecting a function's `var`s compared each with all before it, which was quadratic in a bundle.
- [Lines](../crates/vela-front/src/sources.rs) finds lines and columns. swc's lookup counted a file's wide characters from its start for every statement. Columns are UTF-16 units, as in Node.
- Tests: 676 pass, 1 fails (`bare_vela_requires_a_subcommand`, from before).
- Found, since fixed: `process.once("SIGINT", ...)` handlers did not run, so LOS skipped its graceful shutdown.

To measure startup, count instructions with `/usr/bin/time -l`, and check that the port is free before each run: a server left over from an earlier run answers in place of the new one.

## Earlier update: functions waiting to be compiled

Once a file's syntax tree is gone, its waiting functions are packed (`Packed` in [late.rs](../crates/vela-front/src/late.rs)): one text for all their names, one list for all they capture, and only the names they capture stay in the file's table. Medians of three alternating rounds, 30 logins each, all HTTP 200:

| Build | Ready MiB | After 30 logins MiB | Startup CPU s | Login CPU s |
|---|---:|---:|---:|---:|
| Before | 378 | 466 | 1.75 | 1.66 |
| Now | 367 | 453 | 1.75 | 1.60 |
| Node 22.23.1 | 230 | 299 | 0.80 | 1.05 |

The CPU difference is noise. When ready, live blocks up to 256 KiB now total 79 MiB, with 168 MiB resident for them. Tests: 674 pass, 1 old failure (`bare_vela_requires_a_subcommand`); the Node suite was not run.

## Earlier update: the string loop

60 million rounds of `"item" + i` and `s.length` were about 14% slower since the arenas. A string's `length` took the slow property path; the fast handler reads it now, as it does an array's. `+` also checks for an object operand inline, before the out-of-line lookup. Seconds of CPU, median of three alternating runs:

| Loop | Before the arenas | Before this change | Now | Node 22.23.1 |
|---|---:|---:|---:|---:|
| `"item" + i`, then `s.length` | 1.88 | 2.11 | 1.81 | 0.08 |
| `text[i] === "o"` up to `text.length` | 0.49 | 0.44 | 0.37 | 0.05 |

Logins did not change: 1.54 s of CPU, about 380 MiB ready and 467 after 30. Writing a number's digits as bytes, instead of narrowing them after, gave nothing by itself; it stays because it is less code.

## Earlier update: one table of built-in names

Each of the 1,146 files LOS loads kept its own copy of the built-in global names. They share one table now (`Prelude::seen_by` in [lib.rs](../crates/vela-front/src/lib.rs)). Medians of three alternating rounds, 30 logins each, all HTTP 200:

| Build | Ready MiB | After 30 logins MiB | Startup CPU s | Login CPU s |
|---|---:|---:|---:|---:|
| Before | 386 | 473 | 1.79 | 1.55 |
| Now | 379 | 466 | 1.70 | 1.55 |
| Node 22.23.1 | 229 | 295 | 0.71 | 1.03 |

## Earlier update: smaller structures and debug locations

Medians of three alternating rounds, 30 logins each, all HTTP 200:

| Build | Ready MiB | After 30 logins MiB | Startup CPU s | Login CPU s |
|---|---:|---:|---:|---:|
| Before | 407 | 503 | 1.79 | 1.56 |
| Structures | 401 | 490 | 1.76 | 1.56 |
| Structures and locations | 385 | 472 | 1.76 | 1.58 |
| Node 22.23.1 | 230 | 300 | 0.77 | 0.98 |

- An object structure keeps its one transition inline and has a table only from the second ([shape.rs](../crates/vela-vm/src/shape.rs)). Nearly every structure had a table for a single entry.
- Debug locations are stored as differences, with one run in 64 in full (`Locs` in [load.rs](../crates/vela-vm/src/load.rs)). 5,000 `stack` reads take 30.3 ms, before 30.0, Node 21.5.

Freed memory that stays resident is now the largest part of the gap: when ready, live blocks up to 256 KiB total 96 MiB and the allocator keeps about 182 MiB resident for them, plus 24 MiB of empty large blocks. Tried and dropped: `malloc_zone_pressure_relief` before the event loop sleeps (returns at once, frees nothing), and `mimalloc` (ready 388 to 381 MiB, after 30 logins 478 to 453, same CPU: not worth a dependency). Probably live per-file compiler data is spread among freed syntax trees, so keeping less of it is what would help.

Resident when ready, before this change: small native allocations 200 MiB, large ones 75, garbage-collected heap about 73, freed blocks the allocator keeps 21. Largest live owners still left: per-file compiler state (names, symbols, globals, functions waiting) about 48 MiB, source text up to 38, byte buffers 23.

## Earlier update: regular expression literals

Counting `===` by call site showed it was the prelude's own checks, not LOS's code. Each login evaluates about 8,600 regular expression literals (Remix's router has them in functions it runs per route), and each went through the whole `RegExp` constructor. Medians of three alternating rounds, 30 logins each, all HTTP 200:

| Build | Ready MiB | After 30 logins MiB | Startup CPU s | Login CPU s |
|---|---:|---:|---:|---:|
| Before | 404 | 497 | 1.86 | 1.84 |
| Now | 406 | 504 | 1.78 | 1.54 |
| Node 22.23.1 | 230 | 299 | 0.73 | 0.98 |

- A literal is made in one native step with the structure of a plain `RegExp` (`regexp_literal` in [regexp.rs](../crates/vela-vm/src/heap/regexp.rs)).
- `string.replace(pattern, text or function)` and `exec` go straight to the matcher while the pattern and `RegExp.prototype` are unchanged.
- The search for where a match can start also checks the plain text after the first character (`css-`, not only `c`).

50,000 times, ms, before, now and Node 22: a literal 35.0, 4.9, 0.1; a literal and `replace` 63.0, 27.1, 1.3; `test` 39.1, 34.6, 0.4; `new RegExp` 34.7, 32.0, 1.4.

Tried and dropped: parsing one-byte JSON text without widening it first. `JSON.parse` stayed at 1.0 ms (Node 0.8 ms) and login CPU went from 1.54 s to 1.57 s.

Also tried and dropped: building `RunError` values only on failure (`ok_or_else` for `ok_or`, 32 places). Symbol-key reads went from 5.5 to 4.7 ms for 300,000 (Node 0.1 ms), but logins did not move (1.56 s before, 1.62 s after, medians of 5, within noise) and clippy objects to it.

Largest shares of a login now: JSON parsing 12%, calls between programs and other slow method calls 14%, garbage collection 9%, `JSON.stringify` 7%, `===` 5%. A call between programs still starts a nested interpreter, but that machinery itself is only about 5% of a login, so moving it into the running loop can save no more than that.

## Earlier update: built-ins core-js leaves alone, text in runs, cheaper calls

Login CPU is down 21%. Memory and startup did not change much. Medians of three alternating rounds, 30 logins each, all HTTP 200:

| Build | Ready MiB | After 30 logins MiB | Startup CPU s | Login CPU s |
|---|---:|---:|---:|---:|
| Before | 405 | 502 | 1.84 | 2.25 |
| Now | 401 | 495 | 1.78 | 1.78 |
| Node 22.23.1 | 229 | 297 | 0.73 | 0.94 |
| Bun | 307 | 578 | 0.71 | 0.75 |

- The core-js bundled in `@googlemaps/js-api-loader` replaced `map`, `concat` and others with its own JavaScript, because Vela's array methods ignored `Symbol.species`. They follow it now, so the native ones stay.
- A pattern that must start with one of a few characters (`/[&><]/g`) skips to them without entering the regex engine ([regexp.rs](../crates/vela-vm/src/heap/regexp.rs), `Starts`).
- UTF-8, JSON quoting and JSON strings copy plain text in runs of 16 units.
- A call between programs (a required file calling another program's function) moves the caller's frames aside. It used to copy every call site on the stack, so its cost grew with depth.

Isolated, best of five, ms:

| Loop | Before | Now | Node 22 |
|---|---:|---:|---:|
| 300,000 calls between programs | 15.7 | 11.2 | 0.2 |
| The same, 50 calls deep | 23.5 | 11.3 | 0.2 |
| Escaping HTML with a regex | 26.9 | 2.4 | 2.8 |
| `TextEncoder.encode` | 22.6 | 1.4 | 0.6 |
| `JSON.stringify` | 1.1 | 0.8 | 0.5 |
| `JSON.parse` | 1.1 | 1.0 | 0.8 |
| `===` on short strings | 40.6 | 41.2 | 2.9 |

Login profile partway through (after the text and regex changes, before the cheaper calls), share of the busy main thread: method calls that miss the fast path 14% (mostly between programs), JSON parsing 10%, regex matching 7%, garbage collection 7%, `===` 6%, malloc 6%. No single cost dominates.

## Update: late functions are parsed alone

A file `require` loads no longer keeps a syntax tree at all, and is never parsed whole again. The first call of a stub parses only that function's text, at its own position in the file ([late.rs](../crates/vela-front/src/late.rs)). This replaces the 8 MiB limit described below (`TREES`). Files with `import()`, `import.meta`, decorators or `using` still keep their tree. Functions called where they are written, such as UMD wrappers, compile with the file.

Medians of three alternating rounds, 30 logins each, all HTTP 200:

| Build | Ready MiB | After 30 logins MiB | Startup CPU s | Login CPU s |
|---|---:|---:|---:|---:|
| Before | 480 | 578 | 2.10 | 2.43 |
| Functions parsed alone | 407 | 504 | 1.91 | 2.35 |
| Node 22.23.1 | 230 | 288 | 0.81 | 1.13 |

Check: 640,244 functions in 14,674 of LOS's dependency files compile to the same IR alone as with their file.

## Earlier update: syntax trees are released (superseded)

The 4.32 million allocations are traced. About 340 to 390 MiB of them were SWC syntax trees, which a file kept for as long as any of its functions had not been called. The VM now keeps the trees of at most 8 MiB of source text (`TREES` in [late.rs](../crates/vela-vm/src/late.rs)), least recently used first out. [LateUnit](../crates/vela-front/src/late.rs) parses a released file again when one of its stubs is called. Files with `import()` or `import.meta` keep their tree, because linking rewrites it.

Three alternating rounds in fresh processes, 30 logins each, all HTTP 200. Medians.

| Release | Ready MiB | After 30 MiB | Request seconds | Server CPU seconds, requests only |
|---|---:|---:|---:|---:|
| Node 22.23.1 | 229 | 307 | 1.10 | 0.97 |
| Vela before | 739 | 861 | 3.83 | 3.58 |
| Vela after | 520 | 642 | 3.85 | 3.61 |

Request speed did not change, and startup uses about 0.2 s more CPU. Other limits tried, one run each: 6 MiB gave 503 MiB ready but parsed the 4.7 MB app bundle 4 more times (263 ms), 2 MiB gave 476 MiB and parsed it 34 more times (2.2 s), 12 MiB gave 574 MiB.

Largest owners left at readiness, as allocated and not resident size: string storage 159 MiB in one UTF-16 buffer, syntax trees and names about 130 MiB, source text held by the compiler 67 MiB, debug locations 26 MiB. The 261 MiB of [Program::runtime](../crates/vela-vm/src/lib.rs) tables is reserved and mostly untouched.

The rest of this document was written before that change. Experiment 1 below is done.

## Before that change

**Start by tracing the 4.32 million allocations already present at server readiness.** The final Vela process used 731 MiB before the first login. Node used 223 MiB. That 508 MiB difference accounts for almost the whole 523 MiB gap after 30 logins. Reducing request allocations alone cannot close it.

## What the 62 MiB means

One process serving the existing customer Remix build in development mode. GET / until HTTP 302, then 30 sequential curl requests to /login, all HTTP 200. CPU is the server's process time delta. Wall time includes launching curl. RSS is resident memory from ps, measured at the indicated point.

| Release | Ready MiB | After 30 MiB | Wall seconds | Server CPU seconds |
|---|---:|---:|---:|---:|
| Node 22.23.1 | 223 | 331 | 1.312 | 0.82 |
| Vela after JSON work, before this pass | 759 | 916 | 4.075 | 3.58 |
| Vela with GC and compiler changes | 737 | 826 | 4.118 | 3.64 |
| Vela with those changes plus regexp and conversions | 731 | 854 | 3.998 | 3.47 |

62 MiB is a **6.8% reduction** in Vela RSS. It closed about 11% of the previous gap to Node. The intermediate build ended lower in this run, so repeat before attributing a memory increase to regexp changes. The 77 ms wall-time difference is small for one comparison. Vela still spent 4.2 times as much server CPU and took 3.0 times as long. This measures one login route, excluding compilation by the Remix dev server, file watchers, Prisma and the rest of the workspace.

## Memory evidence

A separate profile of the final build ran 40 requests. macOS `vmmap -summary` reported the following. Physical footprint, malloc regions and RSS overlap. Do not add the rows.

| Metric | Ready | After 40 | Change |
|---|---:|---:|---:|
| Physical footprint | 707.1 MiB | 829.4 MiB | +122.3 MiB |
| Malloc Small resident | 498.9 MiB | 516.1 MiB | +17.2 MiB |
| Malloc Large resident | 154.6 MiB | 253.0 MiB | +98.4 MiB |
| Malloc Large virtual | 585.7 MiB | 585.7 MiB | unchanged |
| Malloc zone allocation count | 4,317,751 | 4,319,049 | +1,298 |

- **Startup** is dominated by small allocations. The allocator categories do not identify their owners. Earlier GC instrumentation saw roughly 78 MiB of live VM data around the first requests on an older build. That counter excludes compiler and native storage and counts a different quantity from RSS.
- **Request growth** came mainly from large regions becoming resident. Stable virtual size is consistent with touching previously reserved pages. The snapshots cannot tell which buffers were reused. In a separate 100-request test of the GC/compiler build, RSS grew 144 KiB from request 30 to 100. This gives no evidence of sustained growth on that interval. Long-running dev mode and rebuilds remain untested for leaks.
- [LateUnit](../crates/vela-front/src/late.rs) retains a module's syntax tree, symbols, globals and names while any deferred node needs the tree. [Vm::compile_late](../crates/vela-vm/src/late.rs) now frees the file's state after the last stub compiles, including newly discovered nested stubs. A single never-called stub can still keep a large file alive. This is a candidate for allocation tracing, not a measured share of the 499 MiB.
- [Program::runtime and add](../crates/vela-vm/src/lib.rs) reserve large tables and append bytecode and debug metadata. [Dynamic loading](../crates/vela-vm/src/late.rs) roots string constants in interactive_cells. Inspect committed pages, retained debug names, constant duplication and root counts. Capacity alone overstates resident cost.

## CPU evidence

A four-second macOS `sample` run at 1 ms during login requests found these top-of-stack counts. Worker threads waiting on events are excluded here. Counts identify work to investigate. They are neither percentages nor numbers of calls.

| Work | Samples | Why it costs time |
|---|---:|---|
| memmove | 207 | Immediate callers included GC (50), UTF-8 encoding (40), string_into (26), concat_slow (26) and alloc_str (23). |
| Heap::collect | 201 | Tracing copies roots and reachable values onto a work list, then sweeps slabs. Short-lived allocation repeatedly incurs this cost. |
| Interpreter | 161 strict equality, 115 local loads, 94 calls, 86 branches | Many small instructions run per request. Identify the JS callers before changing handlers. |
| Regexp matching | 109 | The UCS-2 matcher tries candidate positions. Earlier instrumentation counted 11,754 exec calls on one login. |
| JSON | 73 quoting, 45 reading strings | Earlier instrumentation saw 162 parses and about 3.09 million UTF-16 input units per login. The same units may be processed repeatedly. |

[Heap::json_parse](../crates/vela-vm/src/heap/json.rs) still materializes input via to_units. Unescaped tokens borrow from that temporary input. [Heap::alloc_str and concat_slow](../crates/vela-vm/src/heap.rs) copy into backing storage. [utf8_encode](../crates/vela-node/src/buffer.rs) encodes one scalar into scratch space and appends it to a Vec. The CPU profile explains where copies occur. It cannot establish their byte volume.

## Next experiments in order

1. **Attribute startup allocations.** Launch the release executable under Instruments Allocations. Mark generations at process launch, the first 302, login 1 and login 30. Rank persistent bytes and allocation counts by allocation stack at the 302. Separate SWC ASTs and compiler tables, bytecode/debug metadata, native dependencies, VM slabs and string storage. Compare with the same build under `VELA_EAGER=1` and `VELA_EAGER=0` as diagnostics. Eager compilation trades AST retention for more bytecode, so inspect both categories. If deferred ASTs dominate, measure retained bytes per file and pending stub count before designing span-based reparsing. Preserve captures, error timing, stack locations and Function.prototype.toString.
2. **Count bytes per request.** Instrument [heap.rs](../crates/vela-vm/src/heap.rs), JSON input conversion and UTF-8 writes with aggregate counters. Record requested bytes, size-class capacity, free bytes, reused chunks, bytes copied and GC pause time. Compare before and after a forced collection in a diagnostic build. Distinguish live objects, reusable storage and allocator retention. Never log request bodies or credentials.
3. **Find the JS call sites.** Aggregate regexp, parse and opcode counts by function ID and source span. Separate the Remix development runtime from application code. Test the largest identified caller in isolation, then repeat the complete route. A previous strict-equality rewrite took 201 ms versus 197 ms before and 27 ms on Node in a mixed comparison loop. It was discarded.
4. **Validate under sustained load.** Run independent fresh processes in alternating order, report medians and ranges, and extend to 1,000 requests plus a separate dev watch/rebuild test. Track the full process tree for workspace measurements. Match status, response content and error behavior, including Unicode and partial writes. The internal app still warns about missing WASM SIMD for takumi-pdf.

## What has already been tried

[GC accounting](../crates/vela-vm/src/heap.rs) now counts free chunks by size class and no longer adds the live heap twice when computing the next allocation allowance. In separate 100-request trials, 100% growth used 848 MiB in 14.132 s, 125% used 858 MiB in 13.528 s, and 150% used 892 MiB in 13.512 s. The original build used 916 MiB in 13.476 s and Node used 404 MiB in 3.841 s. Kept 125%. More threshold tuning has limited upside.

Earlier changes addressed pathological shape creation, compact JSON serialization, unescaped token parsing, primitive conversions and regexp misses. A prior 30-request run took 1.266 s on Node, 1.292 s on Node with --jitless and 5.327 s on Vela before the JSON changes. JIT availability alone explains little of that particular gap.

## Reproduce

From the Vela root, build with `cargo build --release -p vela --bin vela`. Save a copy before edits. Use the same existing customer build and Node version for all runs. In one terminal run the following, substituting the baseline path or Node executable for ENGINE. Pick an unused loopback port.

```sh
ENGINE="$PWD/target/release/vela"
cd ../../smed/los/apps/customer-app
HOST=127.0.0.1 PORT=39127 NODE_ENV=development \
  "$ENGINE" --env-file=.env ../../node_modules/.bin/remix-serve build
```

In another terminal set PID to the server process ID. Run once the server is listening. Stop each server after measuring it.

```sh
(
  set -e
  url=http://127.0.0.1:39127
  get() { curl --max-time 10 -sS -o /dev/null -w '%{http_code}' "$url/$1"; }
  test "$(get '')" = 302
  ps -p "${PID:?set PID to the server process ID}" -o rss=,time=
  time for i in {1..30}; do
    test "$(get login)" = 200
  done
  ps -p "$PID" -o rss=,time=
)
```

Use separate runs for profiling. On macOS take `vmmap -summary "$PID"` snapshots before and after 40 requests and start `sample "$PID" 4 1 -file /tmp/vela-login.sample` just before the requests. The original local captures are temporary files under `/tmp/vela-mem-dec18/` named `ready.txt`, `after.txt` and `login.sample`.

The combined build passed 14 VM unit tests and 291 selected integration tests, both TypeScript checks, and two HTTP 200 login checks each for customer, partners and internal. Follow [AGENTS.md](../AGENTS.md) for release-only tests, one Cargo invocation at a time and Node comparisons.
