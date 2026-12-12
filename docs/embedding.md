# Embedding Vela

How a Rust program runs JavaScript and TypeScript with Vela, and how the two sides
share values. The API lives in the `vela` crate; `use vela::prelude::*` brings in what
host code usually needs.

## Running a program

```rust
let rt = Rt::new();
let value = rt.run("main.ts")?;            // compile, run, run the event loop, copy the result out
```

A host with its own event loop runs it a turn at a time:

```rust
let program = rt.load("main.ts")?;
let mut run = rt.start(&program)?;         // the main module and the job queues
loop {
    match run.poll()? {                    // never sleeps
        Poll::Idle => break,
        Poll::Ready => {}
        Poll::Wait(deadline) => wait_until(deadline), // the next timer; None: only a resolver
    }
    for job in run.take_jobs() { /* run job.run() on a thread */ }
}
```

`run.run_until_idle()` does that loop itself, sleeping while it waits, with a pool of up
to four scoped worker threads. `rt.interrupter()` gives a `Send` handle that stops the
run from another (scoped) thread. The loop follows Node's phases; see
[async.md](async.md).

## Host functions

Any Rust function or closure of up to eight arguments:

```rust
rt.module("math")
    .function("add", |a: f64, b: f64| a + b)?
    .function("parse", |text: String| text.parse::<i64>())?   // an Err throws an Error
    .function("len", |text: &str| text.len())?;                 // &str first: read in place
```

```ts
import { add, parse } from "math";
add(1, 2);
```

- **Arguments** convert with `FromJs`: numbers, integers (an integer in range, else a
  `RangeError`), `bool`, `String`, `&str` (first argument only), `Option<T>`
  (`undefined` and `null` are `None`), `Vec<T>`, `HashMap`/`BTreeMap<String, T>`, tuples
  (arrays), `Value` (a deep copy), handles, and `Persistent<T>`. A wrong argument throws a
  `TypeError` in Node's words: `The "arg1" argument must be of type number. Received type
  string ('2')`. A missing one is `undefined`; extra ones are ignored.
- **Results** convert with `IntoJs`; `Result<T, E>` throws its error: a `Throw` as it is
  (`Throw::type_error(..)`, `Throw::range_error(..)`, `Throw::Value(handle)` to throw any
  value), anything else that displays as an `Error` with that message.
- **Declarations**: `rt.declaration("math")` writes the module's `.d.ts` from the Rust
  types (`function add(arg0: number, arg1: number): number`).

## Handles instead of copies

A function that takes `&mut Cx` first can take handles (`JsValue`, `Object`, `Array`,
`Function`, `JsString`) and read only what it needs:

```rust
.function("userId", |cx: &mut Cx, response: Object| -> Result<f64, Throw> {
    let user: Object = response.get(cx, "user")?;
    user.get(cx, "id")
})?
.function("total", |cx: &mut Cx, rows: Array| -> Result<f64, Throw> {
    let mut total = 0.0;
    for row in rows.values(cx)? {
        total += row.get::<f64>(cx, "amount")?;
    }
    Ok(total)
})?
```

A handle is good for the scope that made it: the host call, or a `run.enter(|cx| ..)`
between turns. It carries an epoch that moves whenever JavaScript runs or a host call
returns, so a handle kept past its scope is refused with an error, never read. Reads run
no JavaScript: a getter met on the way is a `TypeError`.

## Keeping values: `Persistent`

`Persistent<T>` roots a value in the VM's handle table until it is dropped, for a
callback to call when an event fires, or a cache:

```rust
let handlers: Rc<RefCell<Vec<Persistent<Function>>>> = Rc::default();
let kept = handlers.clone();
rt.module("events").function("on", move |f: Persistent<Function>| kept.borrow_mut().push(f))?;
// ... once the program has run:
let doubled: f64 = run.call(&handlers.borrow()[0], ("click", 21.0))?;
```

`run.call(function, (args..))` calls a function (a handle or a `Persistent`), then runs
the job queues, as Node does after a callback; a throw nothing caught is the error.
`run.enter(|cx| ..)` reads the heap between turns; `cx.result()` is what the entry
returned. A `Persistent` stays on its runtime's thread; dropping it frees the root on the
next turn.

## Async host functions

The last argument is a `Resolver<R>`, which settles the promise the caller gets, once:
now, from another (scoped) thread, or on the worker pool:

```rust
rt.module("fs").async_function("read", |path: String, resolver: Resolver<String>| {
    resolver.spawn_blocking(move || std::fs::read_to_string(path))
})?;
```

`resolver.resolve(value)`, `reject(message)`, `settle(result)`; dropping it unsettled
rejects the promise. The value converts on the loop's thread, so `R` only needs `Send`.

## Rules

- Nothing locks and nothing is reference-counted between threads: resolvers borrow the
  runtime (`'rt`), completions go through a channel drained only with `try_recv`, and the
  loop parks.
- A host function cannot call JavaScript synchronously while JavaScript is calling it;
  keep the function (`Persistent`) and call it from the loop with `run.call`.
- Host imports are called directly (`add(1, 2)`); one used as a value (`const f = add`)
  is not supported yet.
