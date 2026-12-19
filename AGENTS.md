# Vela rules

## Code
- Ids, not strings: compare enums, interned ids or handles, never names or message text.
- No locks: thread-local tables (`Handles<T>` in `vela-node/src/handles.rs`); pass ownership between threads.
- No `Arc`/`Rc`/`RefCell`/`Mutex` in VM hot paths: borrow program data through `Pool`.
- GC handles for shared data: substrings are views, native functions borrow, no copies.
- VM faults are `Fault` variants (`vela-vm/src/fault.rs`).
- The VM has no new `unsafe`; FFI goes in `vela-napi` and `vela-sys`.
- One implementation per thing: extend what exists, delete what it replaces.
- Internals may borrow from Go and Swift; behaviour is Node's.

## Node behaviour
- Match JS and Node exactly: error class, `code`, order, stack positions. V8's wording may differ.
- Port Node's `lib/` to typed TS with `primordials`: no `any`, `as never` or `as unknown as`.
- Public modules re-export `internal/*`; host calls go through `vela:node/*`.
- Problems seen at compile time are lints, not errors.

## Check
- Release only (`cargo test --release`), one cargo job at a time.
- A flaky test is a bug: find the cause, never retry it away.
- Every fix gets a test; compare its output with real Node.
- Speed claims need before, after and Node numbers.
- Cap processes and time when running Node suite files (`ulimit -u`, `alarm`).
- Run `VELA_NODE_SUITE=report` only when asked.

## Git
- Work on `master`; commit or push only when asked; stage only your own files.
- No AI attribution in commits or PRs.
