# Native addons (Node-API)

How Vela loads `.node` addons: shared libraries written against Node-API, by hand in
C/C++ or with napi-rs (SWC, Rolldown and Prisma's engines are built with it). Planned
2026-12-12; the user allowed `unsafe` FFI for this, kept out of the VM.

## What an addon expects

An addon exports `napi_register_module_v1(env, exports)` (older ones call
`napi_module_register` from a static constructor) and imports `napi_*` functions from
the process that loads it: on macOS it is linked with `-undefined dynamic_lookup`, on
Linux the symbols are left undefined. So the `vela` executable has to export them.

A napi-rs 3 addon with functions, an object argument, a class with a getter, an error and
a callback imports these 43 (checked 2026-12-12 with `nm -u`):

`add_env_cleanup_hook`, `call_function`, `call_threadsafe_function`,
`coerce_to_string`, `create_double`, `create_error`, `create_function`,
`create_int32`, `create_object`, `create_reference`, `create_string_latin1`,
`create_string_utf16`, `create_string_utf8`, `create_threadsafe_function`,
`create_uint32`, `define_class`, `define_properties`, `delete_reference`,
`get_and_clear_last_exception`, `get_cb_info`, `get_global`, `get_named_property`,
`get_property`, `get_prototype`, `get_reference_value`, `get_undefined`,
`get_value_double`, `get_value_int32`, `get_value_string_utf8`,
`get_value_uint32`, `has_own_property`, `is_error`, `is_exception_pending`,
`reference_unref`, `release_threadsafe_function`, `set_named_property`,
`strict_equals`, `throw`, `throw_error`, `typeof`,
`unref_threadsafe_function`, `unwrap`, `wrap` (each `napi_`-prefixed).

The headers declare about 170. Every one gets a definition; those not implemented yet
return `napi_generic_failure` with a last-error message saying so.

## What the VM needs (safe Rust)

1. **Calls from host code.** A host callback can call a JavaScript function and get its
   result or its exception: a nested run of the interpreter (both the `match` loop and
   the threaded one) on top of the current frames, ending when that call returns. A
   `throw` nothing inside catches comes back to the host as a value; the `try`
   regions and frames below the nested call are untouched.
2. **Host functions as values.** A function object whose body is a host callback (an
   id and the host's data), callable, constructible, with `this`, `new.target` and
   arguments. Callbacks get a context through which they create values, read and set
   properties (running getters and setters, through 1), and throw.
3. **Handles.** Values a callback holds live in a rooted stack (handle scopes, opened and
   closed around each callback, with escape); long-lived references are a rooted table
   with counts, weak at count 0 (the collector clears them when the object dies).
4. **Native data on objects.** An object can carry a host pointer (`napi_wrap`) and a
   finalizer; the collector reports wrapped objects that died so their finalizers run
   after the collection.

### How (from reading the VM, 2026-12-12)

- **Nested runs (done 2026-12-13: `Cx::call`, `Vm::call_nested`).** The host call's
  `Cx` carries the host, the limits and its caller's frame `top`. A nested call sets
  aside the frame and handler stacks (and the per-instruction state: `this_arg`, a
  pending accessor call, ...), writes `@apply(callee, this, args)`'s frame at `top`
  and runs it with the interpreter the VM uses, from an empty frame stack, so its
  bottom return ends it as a top-level run's does; then puts everything back. A
  `throw` nothing inside catches, and a VM error JavaScript could catch (as the
  Error object `catch` would make), come back as `Throw::Value`; limits and
  interrupts end the outer run too. `task_floor` keeps a return or throw at the
  bottom from leaving a generator the host call was made in. Too deep (less than
  256 KiB of native stack left, `stacker`) is a `RangeError`, as in V8.
- **Host functions (done 2026-12-13: `Cx::new_function`).** Closures of one trampoline,
  `@native`, that vela-front adds to every program: constructible, a rest parameter,
  one captured cell holding the body's id, no source (so `[native code]`). Its body is
  `This`, `Callee`, `newTarget(this)` and a `HostCall` of `vela:native`, an import
  the VM links itself: no new instruction. The host keeps the bodies
  (`Host::add_native`, `Host::native`; `Registry` holds `Rc`s), and the VM calls
  one with an `Invocation` (callee, `this`, `new.target`, arguments). Calls, `new`,
  `bind`, `typeof`, `name` and `length` work through the existing paths. Bodies are
  never freed yet: that comes with finalizers.
- **Roots (done 2026-12-13).** The collector's roots are `regs[..top]`; a nested run's
  frames sit above the outer ones, so they are covered. Values native code holds go on
  the heap's handle stack (`Cx::push_handle`, `handle_at`, `truncate_handles`), a
  root. After a host call the threaded handler reloads its `regs` pointer
  (`refresh!`): a nested run may have grown `regs`.
- **Wrap and finalizers** need an object slot for the host pointer and a list of
  wrapped objects the sweep checks.

None of this may slow the paths that do not use it: the threaded handlers keep their
frameless fast paths, and the checks go on slow paths only.

## The `vela-napi` crate (unsafe)

- `napi_env` points to an `Env` (one per addon), `napi_value` is a handle index,
  `napi_ref` an index into the reference table.
- The functions are `#[no_mangle] extern "C"`; the `vela` binary links the crate and is
  linked so it exports them (`-export_dynamic` on macOS, `--export-dynamic` on Linux).
  An embedder's binary needs the same, documented.
- `dlopen` and `dlsym` are declared directly (no crate).
- `require` of a `.node` file loads it once per path and gives its exports, as Node.

## Stages

1. VM items 1–4; the synchronous core of Node-API (values, objects, functions, classes,
   errors and exceptions, wrap, references, instance data, cleanup hooks). Tests build
   small C addons with the system C compiler against vendored Node-API headers (MIT),
   and compare with Node.
2. With async/await and an event loop: promises, `napi_async_work`, thread-safe
   functions.
3. With `ArrayBuffer` and typed arrays: buffers, `napi_create_buffer` and the rest.
