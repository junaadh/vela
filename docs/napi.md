# Native addons (Node-API)

How Vela loads `.node` addons: shared libraries written against Node-API, by hand in
C/C++ or with napi-rs (SWC, Rolldown and Prisma's engines are built with it). Planned
2026-12-12; the user allowed `unsafe` FFI for this, kept out of the VM. Written from
Node-API's documented contract (`node_api.h`, `js_native_api.h` and Node's
documentation), not from Node's or napi-rs's code.

## Status (2026-12-13)

`require` of a `.node` file loads the addon and gives its exports, on macOS and Linux,
when the embedder has the `napi` feature (the `vela` command does). The synchronous core
works and matches Node 26 on a C addon that uses about a hundred of the functions
(`crates/vela/tests/addons.rs`): values of every type, strings in each encoding, BigInt
words, objects and properties (keys, getters, setters, filters), arrays, functions and
calls in both directions, `new`, classes (`napi_define_class`, static members,
`Illegal invocation` for a foreign receiver, subclasses), errors with codes, exceptions
thrown and caught both ways, handle scopes and escapable scopes, references, `napi_wrap`
with finalizers, externals, type tags, instance data, promises, dates, array buffers,
typed arrays, data views and buffers. With the Node library, addon buffers inherit
`Buffer.prototype`.
`napi_get_version` says 10, as Node 26; `napi_get_node_version` the target Node.

Thread-safe functions queue calls for the owning event loop. A referenced function
keeps the loop running until its last release and queued callbacks have drained.
Async work (2026-12-23) executes on a pool of its own, of libuv's size (4 threads, or
`UV_THREADPOOL_SIZE`), and completes on the event loop, with the jobs and ticks run after
each `complete`. Work that waits can be cancelled; work queued keeps the loop running. A
`napi_async_work` is an id in a table of the loop's thread (`vela-napi/src/work.rs`): the
pool sees only the addon's function and data.

References and finalizers (2026-12-23, `vela-napi/src/life.rs`). A reference at count 0 is
weak: its value may be collected, and `napi_get_reference_value` then gives `NULL`. A
finalizer never runs inside the collector: it runs in the loop's next check phase, ahead
of the immediates, keeps the loop going until then, and one that throws is an uncaught
exception. Deleting the reference that `napi_wrap` or `napi_add_finalizer` gave takes its
finalizer back. When the program ends by itself, the cleanup hooks run, newest first,
then the finalizers that are left and the instance data's; after `process.exit` or an
uncaught exception none of them do. An addon's Node-API version
(`node_api_module_get_api_version_v1`) is read: one above 10 is refused, and before 10
only objects, functions and symbols can be referenced.

Calls (2026-12-23). A native function's receiver and arguments wait on the heap's handle
stack, where `napi_get_cb_info` finds them, and a call from native code enters a plain
JavaScript function or constructor directly, with no array of arguments between. The
built-ins Node-API needs come from the library's `primordials`, so what a program puts in
their place on `globalThis` changes nothing. A benchmark of each
operation has all of them at jitless Node's speed or better except a call with arguments read
back (`add`) and `napi_new_instance`, which take about 15% longer.

Async context (2026-12-23, `vela-napi/src/scope.rs`). `async_hooks` sees an addon's async
contexts, async work and thread-safe functions as resources of the name it gave, and their
callbacks run with their ids. As in Node, only `napi_make_callback` with a context brings
back the values of the `AsyncLocalStorage`s where that was made; in the others' callbacks
there are none. The loop runs the ticks and jobs after each callback it calls. What the
`complete` of async work throws is an uncaught exception; what a thread-safe function
throws is one for an addon of Node-API 10 or with
`--force-node-api-uncaught-exceptions-policy`, and else the warning `DEP0168`. The hooks
and ids are the library's, so an embedder without it has none.

`napi_run_script` runs a classic script, whose `let` and `const` later scripts see, through
the same path as `vm`. An asynchronous cleanup hook holds the process until its handle is
removed, from any thread.

libuv (2026-12-23, `vela-napi/src/uv.rs`). An addon's `uv_*` calls work on Vela's own loop:
there is no libuv and no second loop. `napi_get_uv_event_loop` and `uv_default_loop` give a
`uv_loop_t` that stands for it. The structs are laid out as `uv.h` of libuv 1.53 has them, in the
addon's memory; the state is in a table of the loop's thread, and a handle is known by its
address. The loop asks for the callbacks of each phase in Node's order: timers (merged with the
program's by when they are due), idle, prepare, poll, check (ahead of the immediates) and closing.
Active handles keep the program alive as `uv_ref` and `uv_unref` say. Only `uv_async_send` may be
called from another thread. What there is:

- loop: `uv_default_loop`, `uv_loop_alive`, `uv_loop_size`, its data, `uv_now`, `uv_update_time`,
  `uv_walk`, `uv_backend_timeout`; `uv_loop_close` says `UV_EBUSY`
- handles: the functions of every handle, `uv_async_*`, `uv_check_*`, `uv_idle_*`, `uv_poll_*`,
  `uv_prepare_*`, `uv_timer_*`, `uv_fileno` of a poll handle
- `uv_queue_work` and `uv_cancel`, on the pool async work has
- threads, mutexes, read-write locks, conditions, semaphores, barriers, `uv_once` and keys
- errors, names, sizes, versions, `uv_hrtime`, `uv_sleep`, `uv_buf_init`, `uv_os_getpid`,
  `uv_os_getppid`, `uv_available_parallelism`

Every other function of `uv.h` is there and says it is missing (`uv_missing.rs`): `UV_ENOSYS` where
libuv returns an error, among them files, streams, TCP, UDP, pipes, terminals, processes, signals,
addresses, and `uv_loop_init` and `uv_run`, for an addon cannot run a loop here. The few that can
tell no error (`uv_stop`, `uv_pipe_connect`, `uv_print_all_handles`, ...) end the process with a
message. Differences that remain: the ticks and jobs run after a callback of the loop, not after
each `napi_make_callback` within one; and in a worker, which is another process, the default loop
is the worker's own, where Node's is the main thread's.

Buffers and array buffers can be on
the addon's own memory (`napi_create_external_buffer` and the rest): nothing is copied,
the collector counts the bytes, and the finalizer runs in the check phase after the last
buffer on them is collected or detached, or as the program ends. As in Node, `transfer()`
moves such a buffer and a message does not. A `SharedArrayBuffer` on an addon's memory
cannot go to a worker, which is another process. A function an addon made is freed, with
its body, when nothing uses it.

Remaining limitation: the rest of libuv's functions, as above.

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
  a captured cell each for the body and for what it keeps, no source (so `[native code]`). Its body is
  `This`, `Callee`, `newTarget(this)` and a `HostCall` of `vela:native`, an import
  the VM links itself: no new instruction. The body is
  the host value of an object that only the function's cell names, so it goes when the
  function does. The VM calls it with an `Invocation` (callee, `this`, `new.target`,
  what `Cx::new_function_with` was given to keep, arguments). Calls, `new`,
  `bind`, `typeof`, `name` and `length` work through the existing paths.
- **Roots (done 2026-12-13).** The collector's roots are `regs[..top]`; a nested run's
  frames sit above the outer ones, so they are covered. Values native code holds go on
  the heap's handle stack (`Cx::push_handle`, `handle_at`, `truncate_handles`), a
  root. After a host call the threaded handler reloads its `regs` pointer
  (`refresh!`): a nested run may have grown `regs`.
- **Wrap and finalizers (done 2026-12-13).** An object's host value (`Cx::attach`, one
  per object, dropped when the object is collected) is `vela-napi`'s record of what
  Node-API keeps on it: the wrapped pointer, an external's data, its type tag, the
  finalizers. Dropping it queues each finalizer for the loop's check phase.
- **Operations JavaScript defines** (done 2026-12-13): `Cx::get_value` and
  `Cx::set_value` (any key, getters and setters called), `Cx::instance_of`
  (`Symbol.hasInstance` called), `Cx::strict_equals`, `Cx::catch` (what a `catch`
  would see of a `Throw`) and `Cx::set_handle` (an escapable scope's slot). The rest
  (`Reflect.ownKeys`, `Object.defineProperty`, `new Promise`, ...) `vela-napi` calls as
  the library's `primordials` have them (`Builtin`), or through `globalThis` when the
  program runs without the Node library.

None of this may slow the paths that do not use it: the threaded handlers keep their
frameless fast paths, and the checks go on slow paths only.

## The `vela-napi` crate (unsafe)

- `napi_env` points to an `Env`, one per load of an addon, never freed (Node keeps an
  addon's environment for the life of the process). It holds the `Cx` of the call into
  the addon in progress (the module initializer, a native function, a finalizer) as a
  pointer for that call's length: Node-API functions called at any other time return
  `napi_cannot_run_js`.
- `napi_value` is a place on the VM's handle stack, plus one (so `NULL` is none). Each
  call of a native function opens a scope there for its arguments and what it makes;
  `napi_open_handle_scope` is the stack's length, an escapable scope reserves its first
  slot for the escaping value. What a scope held when the addon closed it stays readable until
  the next one closes or a collection (`Cx::close_handles`): V8 leaves the slots as they are,
  and C++ addons return values made under a `HandleScope` of the same function. `napi_ref` is an index into the reference table (a count
  and a value: rooted, or in a weak slot of the heap, `Cx::weak_root`, at count 0).
- Native functions are `Cx::new_function` closures: they push the arguments, call the
  addon's callback, then hand back what it returned, or throw the exception it left
  pending (`napi_throw`, or a JavaScript exception a call it made did not clear). A
  Node-API function that may run JavaScript returns `napi_pending_exception` while one
  is pending, as in Node. A class's methods are named after their property; accessors, methods
  under a symbol and functions defined on a plain object have no name, as Node's.
- The functions are `#[no_mangle] extern "C"` (all 161 that Node 26's headers declare);
  `crates/vela/build.rs` links the `vela` executables, tests and examples so they
  export them (`-export_dynamic` on macOS, `--export-dynamic` on Linux). An embedder's
  executable needs the same flag.
- `dlopen` (`RTLD_LAZY`, as Node) and `dlsym` are declared directly (no crate). An
  addon registers either with `napi_register_module_v1` or from a static constructor
  with `napi_module_register`, caught while `dlopen` runs. No symbol: Node's "Module
  did not self-register"; a library that does not load: `ERR_DLOPEN_FAILED`.
- In the front end, a `.node` file is a CommonJS module whose text is made, not read:
  `module.exports = $$vela_addon_load(path, globalThis, node)`, the call bound to the
  host's `vela:addons` `load` (registered by `Rt::new` with the `napi` feature). So
  `require` loads it once per path, as Node, and an embedder without the feature
  keeps `ERR_DLOPEN_FAILED`.

## Stages

1. (Done 2026-12-13.) VM items 1–4; the synchronous core of Node-API (values, objects,
   functions, classes, errors and exceptions, wrap, references, instance data, cleanup
   hooks). The test builds a C addon with the system C compiler against the installed
   Node's headers (`VELA_NODE_INCLUDE` to point elsewhere; skipped without them) and
   compares with what Node 26 prints.
2. With async/await and an event loop: promises, `napi_async_work`, thread-safe
   functions.
3. (Done 2026-12-23.) Buffers: memory the addon owns, detaching, shared array buffers.
4. (Done 2026-12-23.) Real packages, prebuilt for macOS on arm64, as they are on npm. These gave
   what Node 26 gives in a program that uses them: sharp, lightningcss, oxc-parser,
   oxc-transform, oxc-resolver, Tailwind's oxide, Rolldown with plugins in JavaScript, Next's
   SWC, @napi-rs/canvas, @napi-rs/image, takumi, satteri, onnxruntime, koffi, ffi-rs, objc-js,
   fsevents and node-pty. About fifteen more were loaded only, and export what they do in Node.
