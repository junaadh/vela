# Async: generators, promises, async functions, the event loop (plan)

Planned 2026-12-12. JavaScript's behavior comes from Node 26 exactly: the order of
microtasks, the number of ticks an `await` takes, `process.nextTick` before promise jobs,
the event loop's phases. What other runtimes give is how it is built, never what it does.

## What we take from whom

| From | Idea | Where it goes in Vela |
|---|---|---|
| Node / V8 | The semantics: job queues, `nextTick`, loop phases, unhandled rejections; `await` on a native promise in one tick (V8 7.2); zero-cost async stack traces (`at async f`), rebuilt from the chain of suspended frames | the runtime and its tests |
| JSC | Promise and the async-function driver self-hosted in JavaScript, with the job queue and suspension native; generators and async functions as one suspension mechanism | the TypeScript prelude |
| Swift | Continuations as the bridge from callbacks (`withCheckedContinuation`); a per-task allocator; cancellation and task-locals as embedding API ideas | the host API (`Resolver`) |
| Go | A stack per task, swapped on suspension; timers in a 4-ary heap; the poller built into the scheduler (Node's poll phase, with kqueue/epoll later); a pool of worker threads for blocking work that posts completions back; a watchdog thread for interrupts | the event loop and the embedding API |

## The core: a stack per task (Go)

Chosen 2026-12-12: each generator and each async call that suspends gets its own register
stack, as a goroutine has its own stack. Suspending and resuming swap stacks: the
`Vm`'s `regs`, `frames` and `handlers` are exchanged with the task's (`mem::swap`, a
few pointer moves), so nothing is copied however large the frame or however many
`await`s run.

- **Lazily, once.** An async function starts on its caller's stack. At its first
  suspension its frame moves to a new task stack (one copy); every later suspension is a
  swap. A call that never suspends costs no stack at all. A generator moves at its first
  `next()`.
- **Pooled.** Task stacks come from a free list and go back when the task ends; they
  start small and grow as `vm.regs` does (doubling), like Go's copying stacks.
- **Inside a task**, the function's callees run on the task's stack as usual; a `try`
  around an `await` is just a handler on that stack, so it needs no saving.
- **Roots.** Suspended task stacks are heap records the collector traces (their
  registers up to the saved top).
- **Interpreters.** Suspend and resume run in the `match` loop; the threaded handlers
  reload their register pointer after any instruction that may switch stacks (as after a
  host call). One frame layout for every tier: typed and generic copies resume alike.
- `Suspend`/`Resume` instructions: suspend records the pc and the result slot, swaps
  back to the stack that resumed the task, and hands that stack the yielded value or the
  promise; resume swaps the task in and delivers the sent value (or throws it at the
  suspension point).

## Promises and the job queue

- `Promise` in the prelude (TypeScript), spec steps as written: `then`, `catch`,
  `finally`, `resolve`, `reject`, `all`, `allSettled`, `any`, `race`,
  `withResolvers`, `try`; thenables through NewPromiseResolveThenableJob (the extra ticks
  are observable and must match).
- The job queues are native, in the `Vm`: `nextTick` first, then promise jobs, drained
  after the main module and after every macrotask, as Node does.
- `await v` is the spec's Await: PromiseResolve then PerformPromiseThen with native
  reactions that resume the frame, with no closures allocated.
- Unhandled rejections: Node's default (`throw` mode): the process ends with exit code
  1; the report is Vela's diagnostic, or Node's with `--errors=node`, the code the same.

## Async functions

Async functions, arrows and methods (which also fills the current gap); `return` of a
promise resolves through it (the extra ticks again); `await` in typed code; `for await`
and async generators after generators and promises are in.

## The event loop

Node's phases: timers, pending callbacks, poll, check (`setImmediate`), close
callbacks, with `nextTick` and microtasks drained between callbacks. Timers in a 4-ary
heap (Go). `setTimeout` / `setInterval` give Node's `Timeout` objects (`ref`, `unref`,
`hasRef`, `refresh`, `[Symbol.toPrimitive]`). Node leaves `setTimeout(f, 0)` against
`setImmediate` in the main module to chance; Vela picks one order and says so.

Embedding:
- `Rt::run` runs the module and the loop until nothing is left (as `node file.js`);
  `Rt::run_until_idle` and `Rt::poll` for hosts that own their loop.
- A host function can return a promise and settle it later through a `Resolver`, which
  is `Send`: a resolution from another thread is posted to the loop's queue (Swift's
  continuation; libuv's `uv_async`). No `Arc`/`RefCell` on the VM's paths: the queue
  between threads is crossed only at the loop.
- Blocking host work runs on a small thread pool (libuv's, Go's worker threads) and
  posts back. Rust `Future`s can be driven by the loop with a waker that posts to the
  same queue, without tying Vela to an async runtime.
- `Rt::interrupt` from another thread stops a run at the next safe point (Go's sysmon,
  V8's TerminateExecution).

The same queue and pool later carry Node-API's `napi_async_work` and thread-safe
functions (docs/napi.md) and Node's I/O.

## Order of work

1. Generators: task stacks, generator objects and their protocol (`next`,
   `return`, `throw`), `yield*`, iteration over them. **Done 2026-12-12**: `Suspend`,
   `Resume`, `ResumeMode` and `Callee` instructions; `Heap::tasks` holds each
   generator's stack, owned by its object (`ObjectRec::task`) and traced through it, the
   running ones rooted; `Generator.prototype` in `builtins/generator.ts`. Along the way,
   `for...of` and array patterns close iterators, and `new` checks for a constructor.
   Typed copies of generator bodies came after (the typed and generic copies share one
   frame, so a stack swap carries both). Still open: closing a `for...of` iterator on
   `throw`, a frame pool for task stacks beyond reusing finished ones.
2. Promises and the job queues, `queueMicrotask`, `process.nextTick`; unhandled
   rejections. **Done 2026-12-12**: `builtins/promise.ts`. One change from the plan: the
   queues are arrays in the prelude, not in the `Vm`, since every job calls JavaScript;
   the program's entry calls the prelude's `runJobs` after the main module (ES module or
   CommonJS order). Along the way: `===` and `==` got threaded fast paths for every
   kind of value, `try` and native calls got threaded handlers, the threaded slow paths
   enter getters and setters directly, and `defineProperty` no longer empties every
   inline cache. A chain of 300k `then`s plus `Promise.all` over 100k: about 410 ms
   (`node --jitless` 180 ms). Then, as V8 keeps its promise code native: the promise
   core moved into the VM (`heap/promise.rs`): each promise's state and reactions in
   `Heap::promises`, linked from `ObjectRec::promise`, and the microtask queue with it.
   Natives do every step that runs no JavaScript (`then` while the species is
   `Promise`, resolving with values and with our own promises, reactions without a
   handler, the thenable job of an original `then`); `promise.ts` keeps the API and
   the steps that run JavaScript, and `runMicrotasks` loops on `nextJob`, which stops
   at each handler. Natives dispatch on integer ids. The same benchmark: about 155 ms
   against `node --jitless`'s 165 ms (both with startup: Vela's 40 ms, Node's 105 ms).
3. Async functions, arrows, methods; `await` with Node's tick counts. **Done 2026-12-12**:
   compiled on the generator machinery. An async function makes its promise first
   (before its parameters' defaults), runs its body inside a `try` whose handler
   rejects it, and at each `await` subscribes to the value (Await's PromiseResolve and
   PerformPromiseThen) and suspends. Making the promise, awaiting, resolving and
   rejecting are one instruction, `async.step`: the VM does the step when it runs no
   JavaScript, else (and while a promise hook is on) it calls the prelude's function. The first suspension moves the frame to a task owned by the promise
   and returns the promise to the caller, the same lazy move a generator's start makes.
   The reaction is a native "resume" reaction; `nextJob` hands it to `runMicrotasks`,
   which calls `__vela_resume`. A task it resumed goes on to the next one itself, when it
   suspends or returns and the next job only resumes another async function
   (`Heap::next_resumption`). An async task resumes only in its own modes (3 fulfilled, 4 rejected), so
   generator methods cannot resume it, nor it a generator. The body's `try` does not
   cost the typed copy: its handler only reads the promise from a local both copies
   share. Along the way: a `yield` or `await` result is carried across a later
   suspension in the same expression (`(yield 1) + (yield 2)` failed to compile). A loop
   of 300k `await`s plus a 5k-deep recursive chain: about 87 ms (`node --jitless`
   116 ms, both with startup).
4. The event loop: timers, `setImmediate`, the embedding API (`Resolver`, pool,
   interrupt). **Timers and the loop done 2026-12-12**: the schedule is a 4-ary min-heap
   in `Heap::timers` (`heap/timers.rs`), keyed by expiry then by the order timers were
   set, each scheduled timer's `Timeout` a root. `builtins/timers.ts` has `Timeout`,
   `Immediate`, the immediates queue and the loop (`runLoop`, which the entry now calls
   in place of `runJobs`): timers due, the poll phase sleeping until the next timer
   unless immediates are queued, then the check phase; `runJobs` after every
   callback. On the first turn a timer due within a millisecond is waited for, so a zero
   timeout from the main module runs before an immediate (Node's order is chance).
   **Embedding API done 2026-12-12**: the loop moved to Rust (`crates/vela/src/event_loop.rs`).
   `Rt::load`/`load_source` compile, `Rt::start` runs the main module and the job queues
   (`Vm::start` keeps the entry's result as a root), and the `Run` it returns runs the loop:
   `run_until_idle`, or `poll` a phase at a time, returning `Ready`, `Wait(deadline)` or
   `Idle`. Each phase is a call into the same heap (`Vm::call_in_run` of `vela_front::TURN`,
   the prelude's `loopTurn`). Async host functions (`Module::async_function`) return a
   promise kept in a rooted table in the heap; their `Resolver` (`Send`, borrowing the
   runtime) settles it now, from another thread, or through `spawn_blocking` on a pool of up to
   64 threads, or `spawn_work` on as many as libuv has (4, or `UV_THREADPOOL_SIZE`); dropping it unsettled rejects the promise. `Rt::interrupter` stops a run
   from another thread: running code notices within `FUEL` (65536) steps, because the
   interpreters take steps from the budget that many at a time and check on refuelling, so the
   step budget now covers the whole run, turns included. Nothing locks and nothing is
   reference-counted: completions go through a std channel only drained with `try_recv`, and
   threads sleep with `park` and wake with `unpark`. Completions carry their run's number, so a
   resolver left over from an earlier run settles nothing. Native interop on top of it
   (typed host functions, handles, `Persistent`, `run.call`): [embedding.md](embedding.md).
5. Async generators, `for await`, `Symbol.asyncIterator`. **Done 2026-12-13**: an async
   generator's body runs on a task as a generator's does, and its `await`s use async
   functions' native resume reaction with the generator object as the owner. The task
   is made with the object (`newAsyncGenerator`), marked asynchronous, and holds the
   prelude's record of the generator's state and request queue (`builtins/asyncgenerator.ts`,
   the specification's AsyncGenerator* steps as written). The VM resumes such a task only
   in its own modes: 3 and 4 from an `await`, 5 to 7 for a request (`next`, `throw`,
   `return`); a generator's `next` (modes 0 to 2) refuses it, and its `next` refuses a
   generator. `yield` settles the request at the head of the queue and suspends;
   `asyncGeneratorRun`, which every resumption goes through (`nextJob` hands an async
   generator's resumption over as kind 7), resumes it at once while requests wait, as
   AsyncGeneratorYield continues without suspending. `yield*` and `for await` are loops in
   the compiled body around small prelude steps, since their `await`s must suspend the
   body; `for await`'s body is a VM `try` region, so a `throw` closes the iterator too.
   One difference from the specification text that Node shows: a `return` through `yield*`
   whose inner `return()` is done does not await the value again. The tests compare logs
   of every path with Node 26 (`tests/fixtures/async/generators*.js`).
6. Top-level `await`: async module evaluation, as the spec's cyclic module records do.
   Done 2026-12-13. A module with `await` or `for await` outside every function (which
   also makes a `.js` file an ES module, as Node's detection does) compiles its initializer
   as an async body whose promise settles when the module has run. When the graph has one,
   the entry hands the initializers, in evaluation order, to the prelude's
   `evaluateModules` (`builtins/modules.ts`) with which ones await and what each imports.
   A module none of whose dependencies is still running runs at its turn, a module that
   awaits up to its first `await`; the rest wait, and run when their last pending
   dependency finishes, in evaluation order (AsyncModuleExecutionFulfilled,
   GatherAvailableAncestors). A rejection fails every module waiting on it. The entry
   returns a promise of the main module's completion value, and the program carries
   `vela_ir::ASYNC_ENTRY` so `Vm::result` reads that promise once the loop is idle:
   fulfilled, its value; rejected, an uncaught error; pending, "Detected unsettled
   top-level await" (exit code 13 in the CLI). `require` of an ES module whose graph awaits
   throws `ERR_REQUIRE_ASYNC_MODULE` with Node's message and require stack. The tests
   compare graphs with shared and nested awaiting dependencies against Node 26's tick logs
   (`tests/fixtures/async/tla/`).
7. Async stack traces (`at async f`), and the debugger's view of suspended frames.
   Done 2026-12-13 for stack traces. V8's CaptureAsyncStackTrace: where the running job
   resumed an async function (`next_job` records the task's owner) or runs a reaction's
   handler, the trace goes on from that function's promise (an async generator's: the
   promise of the request at the head of its queue), or the reaction's derived promise.
   While that promise is pending with exactly one reaction, the reaction says what comes
   next: an `await` of a suspended async function adds `at async f` at the instruction
   its task suspended on and goes on from its promise; an element function of
   `Promise.all`, `allSettled` or `any` (the prelude registers them with
   `traceCombination`, in a table the collector prunes) adds `at async Promise.all (index
   i)` and goes on from the combination's promise; any other reaction goes on from the
   promise it settles. The frames count toward the 10-frame limit. An uncaught rejection's
   report takes its frames from the error's `stack`, as Node prints `err.stack`. The tests
   compare every case with Node 26 (`tests/fixtures/async/stacks.js`). Vela has no
   debugger yet (`debugger` statements are unsupported), so there is no view of
   suspended frames to give.

Each step's tests compare ordering logs with Node 26.
