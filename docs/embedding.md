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

`rt.compile(path)` and `rt.link(compiled)` are the two halves of `rt.load`, and
`rt.run_program(&program, vela_front::ENTRY)` runs one: a host can show a compile's
warnings (`rt.take_diagnostics()`) before it links. `rt.compile_file(path)` gives the
whole program as one IR module, the prelude's functions included, as `vela dump ir`
prints it.

`rt.compile_to_run(path)` and `rt.run_compiled(compiled)` do the same for a program that
runs once, and start it sooner, as the `vela` command does: a function of the program is
lowered to bytecode when it is first called, and one of a JavaScript module of 2 KiB or more
is compiled then too. A `Program` from `rt.link` holds all its code, and can run many times.

The prelude (the built-ins written in TypeScript) is compiled and lowered to bytecode when
Vela is built (`crates/vela/build.rs`), as JavaScriptCore compiles its built-ins, and
embedded: a program that uses a built-in is compiled against it and linked with its
bytecode (`vela_vm::Program::link`, `vela_vm::Base`), so it is not compiled at every
start. A process that uses `vela_front` without `Rt` compiles it the first time instead
(`vela_front::Prelude::shared`).

With the `node` feature, Node's library (`vela-node`'s sources: `node:path`,
`node:internal/*`) is compiled the same way, its bytecode with the prelude's
(`vela_front::Library`): a program that imports `node:path` links against it instead of
compiling its modules. A program uses it only when it would compile those sources to the
same code: the same sources under the same names, the same `Options`, and a target Node
version that hides none of the globals they name. Otherwise (another `Options`, a host
that registers its own `node:path`) the program compiles the sources it is given, as
before.

The embedded bytecode is read lazily: linking reads only what it needs (the functions'
names, sizes and constants). Each function's code is read the first time it runs, and the
debug tables (source positions, names for traces) the first time a stack trace or an
error's position needs them. Most of the prelude never runs in a given program, so it is
never read.

Other work is done when Vela is built, or done once, rather than on every start:

- The prelude's global and method names come from a build-time scan (vela-front's
  build.rs), not a scan of the prelude's source at startup.
- Node's primordials record each built-in's own properties with one native call
  (`ownSnapshot`) instead of a descriptor object per property.
- Changing a property's attributes (`defineProperty`, `freeze`, a prototype change)
  empties no inline caches. Each prototype chain counts the changes to its objects, and a
  cache that depends on the chain compares the count.
- Property-name interning and the VM's own tables hash with foldhash, which is seeded per
  process. They used SipHash before.

`run.run_until_idle()` does that loop itself, sleeping while it waits, with a pool of up
to 64 worker threads. `run.result()` then copies out the main module's result.
When a module awaits at its top level, that is the main module's completion value once it
has run: a rejection is `RunError::Uncaught`, and a main module still waiting when the loop
is idle is `RunError::Fault(Fault::UnsettledTopLevelAwait)` (the `vela` CLI exits
with 13 for it, as Node does).
A runtime error's `frames()` are its stack, innermost first, async frames included
(`at async f`); `StackFrame::describe` writes one as V8 does, and
`StackFrame::parse_stack` reads the frames back from an error's `stack` string. `rt.interrupter()` gives a `Send` handle that stops the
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
  (arrays), `vela::BigInt` (`num_bigint::BigInt`, re-exported; only a BigInt, as `10n`, is
  accepted), `Value` (a deep copy, with `Value::BigInt`), handles, and `Persistent<T>`. A wrong argument throws a
  `TypeError` in Node's words: `The "arg1" argument must be of type number. Received type
  string ('2')`. A missing one is `undefined`; extra ones are ignored.
- **Results** convert with `IntoJs`; `Result<T, E>` throws its error: a `Throw` as it is
  (`Throw::type_error(..)`, `Throw::range_error(..)`, `Throw::Value(handle)` to throw any
  value), anything else that displays as an `Error` with that message.
- **BigInts**: `vela::BigInt` crosses both ways (`bigint` in declarations);
  `cx.as_bigint(value)` reads one from a handle (`None` when it is something else),
  `cx.bigint(n)` makes one, and `cx.kind(value)` is `Kind::BigInt`.
- **Declarations**: `rt.declaration("math")` writes the module's `.d.ts` from the Rust
  types (`function add(arg0: number, arg1: number): number`).

## A TypeScript module in Rust: `#[vela::module]`

A Rust `mod` can be the whole module. What is `pub` in it is exported, and nothing is listed
a second time:

```rust
#[vela::module]
mod shapes {
    /// How many decimals a size has.
    pub const DECIMALS: u32 = 2;

    #[vela::interface]
    pub trait Named {
        #[vela(getter)]
        fn name(&self) -> String;
    }

    #[vela::abstract_class]
    pub trait Shape: Named {
        fn area(&self) -> f64;
        fn describe(&self) -> String { format!("{} of {}", self.name(), self.area()) }
    }

    #[vela::class]
    pub struct Rect { #[ro] pub id: u32, pub width: f64, height: f64 }

    #[vela::methods]
    impl Rect {
        #[vela(constructor)]
        pub fn new(width: f64, height: f64) -> Self { Self { id: 1, width, height } }
    }
    impl Named for Rect { fn name(&self) -> String { "rect".into() } }
    impl Shape for Rect { fn area(&self) -> f64 { self.width * self.height } }

    pub fn total(first: f64, #[vela(rest)] others: Vec<f64>) -> f64 { first + others.iter().sum::<f64>() }
    pub fn scale(by: f64, #[vela(optional)] times: Option<u32>) -> f64 { by * f64::from(times.unwrap_or(1)) }
    pub async fn load(name: String) -> String { name }
    fn helper() {}                       // Rust only
}

shapes::register(&mut rt)?;              // `import { Rect, total } from "shapes"`
```

```ts
// rt.declaration("shapes"):
declare module "shapes" {
  export interface Named { get name(): string; }
  export abstract class Shape implements Named {
    protected constructor();
    abstract get name(): string;
    abstract area(): number;
    describe(): string;
  }
  export class Rect extends Shape {
    #private;
    readonly id: number;
    width: number;
    constructor(width: number, height: number);
    get name(): string;
    area(): number;
  }
  /** How many decimals a size has. */
  export const DECIMALS: number;
  export function load(name: string): Promise<string>;
  export function scale(by: number, times?: number | undefined | null): number;
  export function total(first: number, ...others: number[]): number;
}
```

| Rust | TypeScript |
| --- | --- |
| `pub fn`, `pub async fn` | `export function`, returning a promise when async |
| `pub const` | `export const`, made once, when the module first runs |
| `#[vela::class] struct` | `export class` |
| `#[vela::class] type NumberStack = Stack<f64>;` | `export class NumberStack`, an instance of a generic class |
| `impl Shape for Rect` | `extends` or `implements`, by what the trait is |
| no `pub`, or `#[vela(skip)]` | nothing: Rust only |

- `#[vela::module(name = "@app/shapes")]` names the module, `#[vela(name = "...")]` a function or
  constant. A function without `pub` is exported when it has `#[vela::function]`.
- `register` returns the `Module`, for what is added by hand: `shapes::register(&mut rt)?.function(..)?`.
- Traits are found when the block that implements them is in the module: those declared there,
  and others whose `impl` has `#[vela::methods]`. List any others in `traits(..)` as before.
- A `#[cfg]` on an exported item holds for its export too.
- Only the module's own items are looked at, not those of modules inside it.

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

## Rust items JavaScript sees natively: `#[vela::object]`, `#[vela::function]`

```rust
/// A user of the app.
#[vela::object]
struct User {
    id: u32,
    display_name: String,          // displayName
    email: Option<String>,         // email?: string
    #[vela(skip)]
    cache: u32,
}

#[vela::object]
enum Shape {
    Circle { radius: f64 },        // { type: "Circle"; radius: number }
    Square(f64),                   // { type: "Square"; value: number }
}

/// The area of a shape.
#[vela::function]
fn shape_area(shape: Shape) -> f64 { /* ... */ }

rt.module("app").functions(vela::functions![shape_area, geometry::rect_area])?;
```

```ts
// rt.declaration("app"):
declare module "app" {
  /** A user of the app. */
  export interface User { id: number; displayName: string; email?: string; }
  export type Shape = | { type: "Circle"; radius: number; } | { type: "Square"; value: number };
  /** The area of a shape. */
  export function shapeArea(shape: Shape): number;
}
```

**`#[vela::object]`** on a struct or enum makes it cross as a JavaScript value, both ways
(`#[vela::object(input)]`: from JavaScript only, `(output)`: to it only).
- A struct with named fields is an object, fields camelCased (`rename_all = "none"` keeps
  them), an `interface` with the doc comments as TSDoc. `#[vela(rename = "...")]` names a
  field or variant, `#[vela(skip)]` leaves a field out (`Default` when read), and `#[ro]`
  makes it `readonly`.
- A newtype is its field, under a name of its own (`type Keep = ...`); a tuple struct an array.
- An enum of unit variants is a string union; any other enum a union of objects tagged by
  `type` (`#[vela::object(tag = "kind")]`).
- Errors say where: `The "order.items[0].price" property must be of type number`.
- Field names are `static` keys (`vela::Key`). Each VM caches a key's atom and the shape and
  slot where it last found it, so reading objects of one shape is a slot read: 100k rows
  of four fields convert in about 5 ms (a deep `Value` copy takes 35).
- Generic structs and enums are declared generic once (`interface Page<T>`, `type
  Reply<T, E> = ...`) and named with their arguments where used (`Page<string>`). Their
  type parameters must convert the same way (`T: FromJs`, `T: IntoJs`), which the
  generated impls require. `Box<T>` crosses as `T`, for recursive types.

**`#[vela::function]`** on a free function registers it, through `vela::functions![..]`,
under its name camelCased (`#[vela::function(name = "...")]` sets it), declared with its
parameters' names and its doc comment; errors name the parameter (`The "secondPrice"
argument must be ...`). A `&mut Cx` parameter is the context; an `async fn`, or a last
`Resolver<R>`, makes it async. Parameters take the forms methods do (below): `&str`,
`&[u8]` or `&mut [f32]` over a typed array, other `&[T]` over an array, and `&Class` or
`&mut Class` borrowing a class object for the call. Next to the function it makes a
hidden module of the same name, which holds the registration (functions and modules do
not share a namespace). The last parameter may be `#[vela(optional)] by: Option<T>` (`by?: T`)
or `#[vela(rest)] all: Vec<T>` (`...all: T[]`), and `#[deprecated]` becomes `@deprecated`.

**Typed array slices.** A `&[T]` or `&mut [T]` of `u8`, `i8`, `u16`, `i16`, `u32`,
`i32`, `f32`, `f64`, `i64` or `u64` takes a typed array of that kind (`&mut [f32]` is a
`Float32Array`), seen as the slice of its elements:

```rust
/// Scales samples in place.
#[vela::function]
fn normalize(samples: &mut [f32]) { /* ... */ }
```

The slice borrows the elements where they are when it can: when the function takes no
`&mut Cx` and is not async, and has either any number of `&[T]` or one `&mut [T]` and no
other slice. Otherwise the elements are copied in and a `&mut` slice is copied back after
the call: what JavaScript sees is the same, only slower. An async function gets copies
and cannot take `&mut [T]`.

## Rust values as JavaScript objects: `#[vela::class]`

```rust
/// Counts things.
#[vela::class]
struct Counter { count: u32, step: u32 }

#[vela::methods]
impl Counter {
    #[vela(constructor)]
    pub fn new(start: u32) -> Counter { Counter { count: start, step: 1 } }
    pub fn increment(&mut self) -> u32 { self.count += self.step; self.count }
    #[vela(getter)]
    pub fn count(&self) -> u32 { self.count }
    #[vela(setter)]
    pub fn set_step(&mut self, step: u32) { self.step = step; }
    pub fn absorb(&mut self, other: &mut Counter) { self.count += std::mem::take(&mut other.count); }
    pub fn zero() -> Counter { Counter { count: 0, step: 1 } }
}

rt.module("app").class::<Counter>()?;
```

```ts
import { Counter } from "app";
const c = new Counter(5);
c.increment();            // 6
c.step = 10;
class Fancy extends Counter {}   // subclasses, instanceof and prototypes work as for any class
```

- Each object carries its Rust value, which JavaScript cannot see or reach. The value is
  dropped when the collector frees the object, or when the next run starts.
- **Migration**. Named fields and inherent methods with explicit visibility
  (including `pub(crate)` and `pub(super)`) become public in JavaScript. Omitting
  visibility generates a `#private` member. Review restricted members when upgrading.
  Use `#[vela(skip)]` on Rust-only state and helpers to omit bindings and conversion
  requirements. Use `#[vela(protected)]` for TypeScript subclass access. Protected
  members are reachable from plain JavaScript.
- Ordinary fields are enumerable own accessors backed by Rust. Reading clones the
  value and requires `Clone + IntoJs`. Writing requires `FromJs`. For `#[ro]` Vela
  omits the setter and declares the field `readonly`. Rust can still change it.
  A cloned collection needs to be assigned back to update the Rust value.
  Associated constants become static readonly properties.
- The `#[vela::methods]` block describes construction and behavior.
  - `#[vela(constructor)]` makes the constructor (returning `Self` or `Result<Self, E>`);
  - a function with `&self` or `&mut self` is a method;
  - `#[vela(getter)]` and `#[vela(setter)]` make accessors (`get_` and `set_` prefixes
    are dropped);
  - a function without `self` is a static method;
  - names are camelCased; `#[vela(name = "...")]` sets one, `#[vela(skip)]` leaves one out.
- A class without a constructor cannot be made with `new` (`TypeError: Illegal
  constructor`). Its objects come from host functions returning `T` (any function whose
  result is the class).
- Parameters convert as for host functions. `&str` and `&[T]` work as such (a slice of
  numbers is a typed array, above), and `&Other` or `&mut Other` takes an object of
  another (or the same) class, borrowed for the call. A method called on something else throws `TypeError: Illegal invocation`, and
  passing the object a method is already using (`c.absorb(c)`) throws instead of
  aliasing.
- The declaration has `export class Counter { constructor(start: number); ... }` with the
  doc comments.
- How it works: the host gives the module as TypeScript source. The front end compiles it
  like any module, so classes are real classes; each member calls a host export, which
  takes the value out of the object for the call and puts it back after. A method call
  costs about 40 ns (a plain JavaScript method about 18); making an object about 100 ns.
- **Async methods.** An `async fn` method returns a promise. It takes `&self`, and the
  class must be `Clone`: the value is cloned into the future, because the object may be
  used again (or collected) before the future ends. Shared state belongs behind an
  `Rc` (a client's connection pool, say), so clones see the same state, and concurrent
  calls work. `&mut self` is a compile error, as are async constructors and accessors,
  and `&mut Cx`, `&Class` and `&mut [T]` parameters, which a future cannot hold. A
  method taking a last `Resolver<R>` is async too, and borrows `self` only for the call.
  A static `async fn` needs nothing more.
- **Generic classes.** `#[vela::class] struct Stack<T>` with `#[vela::methods] impl<T:
  FromJs + IntoJs + Clone> Stack<T>`: each instance is a class of its own, registered
  under its own name, `module.class_as::<Stack<f64>>("NumberStack")`. Functions that
  return a `Stack<f64>` are declared as returning `NumberStack`, whatever the order of
  registration.

### Exposing Rust traits

Use `#[vela::interface]` for a TypeScript interface and `#[vela::abstract_class]`
for a shared class prototype. List the contracts on one inherent impl. Vela follows
their supertraits, so listing the most derived trait is enough.

```rust
#[vela::interface]
trait Named {
    #[vela(getter)]
    fn name(&self) -> String;
}

#[vela::abstract_class]
trait Animal: Named {
    fn speak(&self) -> String;
    fn describe(&self) -> String {
        format!("{} says {}", self.name(), self.speak())
    }
}

#[vela::class]
struct Dog {
    label: String,
    #[ro]
    pub id: u32,
}

#[vela::methods(traits(Animal))]
impl Dog {
    #[vela(constructor)]
    pub fn new(label: String, id: u32) -> Self { Self { label, id } }
}

#[vela::methods]
impl Named for Dog {
    fn name(&self) -> String { self.label.clone() }
}

#[vela::methods]
impl Animal for Dog {
    fn speak(&self) -> String { "Woof".into() }
}

rt.module("pets").class::<Dog>()?;
```

```ts
import { Animal, Dog, type Named } from "pets";
const dog = new Dog("Pip", 1);
const named: Named = dog;
dog instanceof Animal;  // true
dog.describe();         // "Pip says Woof"
```

- The trait supplies visibility, JS names, docs and accessor attributes. An interface
  has no runtime export. Its default methods get concrete wrappers on each class.
  An abstract trait supplies required signatures and shared methods on its prototype.
  Put `#[vela::methods]` on a trait impl that replaces a default so Vela emits the
  override and keeps the original body callable through the base prototype.
- You can implement multiple interfaces and extend one most-derived abstract class.
  Put ordinary Rust constraints in a `where` clause. Vela reads supertraits as
  exported contracts, ignoring common Rust bounds such as `Send`, `Sync` and `Clone`.
  If there is no inherent impl, put the collector on the struct with
  `#[vela::class(traits(Animal))]`.
- Implement a concrete Rust class to supply storage. JS can extend the concrete
  class. A JS-only subclass cannot initialize the Rust receiver of an abstract
  base. Rust calls inside default bodies use Rust dispatch.
- An associated type such as `type Item` in a contract becomes a type parameter.
  Direct uses of `Self::Item`, `Option`, `Vec` and the success type of `Result`
  are supported. Use concrete signatures for methods. Generic supertrait
  forwarding and trait objects are unsupported.
- `#[vela(optional)]` on a trailing `Option<T>` parameter allows omission.
  `#[vela(rest)]` on a trailing `Vec<T>` collects positional arguments.
  Rust `#[deprecated]` notes appear in TSDoc.

The declaration snapshot and consumer in `crates/vela/tests/fixtures/host-macros`
can be checked with
`tsc --strict --noEmit --target es2022 crates/vela/tests/fixtures/host-macros/*.ts`.

## Function types: `Callback`

`Callback<fn(..) -> R>` is a JavaScript function with its types. The parameters' names in the
`fn` type are those of the declaration:

```rust
/// Whether an item stays.
#[vela::object]
pub struct Keep(Callback<fn(item: String, index: u32) -> bool>);

pub fn filter(cx: &mut Cx, items: Vec<String>, keep: Keep) -> Result<Vec<String>, Throw> {
    let mut kept = Vec::new();
    for (index, item) in items.into_iter().enumerate() {
        if keep.0.call(cx, (item.clone(), index as u32))? {
            kept.push(item);
        }
    }
    Ok(kept)
}
pub fn each(cx: &mut Cx, items: Vec<f64>, visit: Callback<fn(item: f64)>) -> Result<(), Throw> { /* ... */ }
```

```ts
/** Whether an item stays. */
export type Keep = (item: string, index: number) => boolean;
export function filter(items: string[], keep: Keep): string[];
export function each(items: number[], visit: (item: number) => void): void;
```

- `call(cx, (a, b))` takes the arguments as a tuple. What the function throws is the `Err`, to
  be passed on with `?`, and a result of another type is a `TypeError`; with no result type
  the result is ignored.
- It can be called any number of times, and kept after the call as a `Persistent` can
  (`run.call(&callback, ("click",))` between turns). Plain `Function` is a handle, spent once
  JavaScript has run.
- `Callback::new(cx, |cx, (a, b)| Ok(..))` is a function whose body is a Rust closure, to
  return or pass on:

  ```rust
  pub fn scaler(cx: &mut Cx, by: f64) -> Result<Callback<fn(value: f64) -> f64>, Throw> {
      Callback::new(cx, move |_, (value,)| Ok(value * by))
  }
  // export function scaler(by: number): (value: number) => number;
  ```

  As an arrow function it is no constructor. A closure that keeps a `Callback` of the
  function it belongs to keeps both for the whole run.
- Parameters own what they hold (`String`, not `&str`), up to eight of them.
- A call takes about 42 ns, 39 of them the call itself.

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

An `async fn`, or a closure that returns a future, gives the caller a promise that its
output settles (an `Err` rejects it):

```rust
/// Waits, then doubles.
#[vela::function]
async fn slow_double(value: f64, millis: u32) -> f64 {
    sleep(Duration::from_millis(millis.into())).await;
    value * 2.0
}

rt.module("app")
    .functions(vela::functions![slow_double])?
    .async_function("fetch", |url: String| async move { download(&url).await })?;
```

- The loop polls the futures on its own thread, in the poll phase, so a future need not be
  `Send` (it can hold an `Rc`), and its output converts there.
- A future's waker can be woken from any thread: it sends the future's slot through the
  loop's channel and unparks the loop. Wakers are the one `Arc` in the runtime (the
  standard library's `Wake` needs one); they live in vela-host, never in the VM.
- Any runtime-agnostic future works: channels, timers that wake from a thread, other host
  state. A future that needs a particular runtime's reactor (tokio's I/O, say) needs that
  runtime running. Hand such work to it, or use `spawn_blocking` below.
- A closure taking `&mut Cx` first can read its arguments before returning the future,
  which cannot hold handles.
- A new run drops the futures the last one left pending.

The other kind of async host function takes a `Resolver<R>` as its last argument. It
settles the promise the caller gets, once: now, from another (scoped) thread, or on the
worker pool:

```rust
rt.module("fs").async_function("read", |path: String, resolver: Resolver<String>| {
    resolver.spawn_blocking(move || std::fs::read_to_string(path))
})?;
```

`spawn_blocking` is for work that may wait as long as it likes (up to 64 threads);
`spawn_work` is for work that ends by itself, on the 4 threads (`UV_THREADPOOL_SIZE`) that
`node:fs`, `dns`, `crypto` and `zlib` share, as in Node. A run that drives its own loop
(`Rt::run`, `Run::run_until_idle`) starts both when they are asked for; a host that polls gets
them from `Run::take_jobs`.

`resolver.resolve(value)`, `reject(message)`, `settle(result)`; dropping it unsettled
rejects the promise. The value converts on the loop's thread, so `R` only needs `Send`.

## Bytes: `ArrayBuffer`s and typed arrays

A `TypedArray<T>` parameter is a handle to a typed array of `T`s (`f32` for a
`Float32Array`, `u8` for a `Uint8Array`, likewise `i8`, `i16`, `u16`, `i32`, `u32`,
`f64`, and `i64`/`u64` for `BigInt64Array`/`BigUint64Array`); `cx.slice` and `cx.slice_mut` borrow its elements where they are, without a copy.
An `ArrayBuffer` handle gives its bytes with `cx.bytes` and `cx.bytes_mut`. `Typed<T>` is
the copying form: a `Vec<T>` from a typed array, and a new typed array when returned.

```rust
/// Scales a Float32Array in place.
#[vela::function]
fn scale(cx: &mut Cx, samples: TypedArray<f32>, by: f32) -> Result<(), Throw> {
    for sample in cx.slice_mut(samples)? {
        *sample *= by;
    }
    Ok(())
}

#[vela::function]
fn ramp(n: u32) -> Typed<u8> {
    Typed((0..n).map(|i| i as u8).collect())
}
```

- The declarations name the classes (`samples: Float32Array`, `): Uint8Array`), and
  another kind of typed array, or an array, is refused with Node's message.
- A view sees only its own elements: `scale(all.subarray(1, 3), 2)` scales two.
- `cx.new_typed_array(&items)` and `cx.new_array_buffer(&bytes)` make new ones;
  `cx.as_typed_array::<T>(value)`, `cx.as_array_buffer(value)`, `cx.typed_kind(value)`
  and `cx.buffer_of(array)` inspect. `Uint8ClampedArray` and `Float16Array` have no
  element type: take their buffer's bytes.
- The elements are 8-aligned in the VM, so the borrows are plain slices (through
  `bytemuck`); nothing is unsafe.
- Typed arrays are prelude classes: a module whose types name one makes its importers
  load the prelude, as async functions do.

## Rules

- Nothing locks, and nothing is reference-counted between threads except futures' wakers.
  Resolvers borrow the runtime (`'rt`), completions go through a channel drained only
  with `try_recv`, and the loop parks.
- A host function can call JavaScript while JavaScript is calling it:
  `cx.call(function, this, &args)` gives what it returns, or what it throws as
  `Throw::Value` (return that to throw it on). JavaScript running spends the handles
  made before it: keep what is needed after on the handle stack
  (`cx.push_handle(value)`, `cx.handle_at(handle)`, `cx.truncate_handles(len)`) or
  rooted. Calls nested too deep throw a `RangeError`. Between runs, `run.call` does
  it.
- `cx.new_function(name, length, |cx, call| ...)` makes a function whose body is Rust:
  callable and constructible, given `call.this`, `call.new_target` (`undefined` unless
  `new`) and `call.args`. Its `toString` is `function name() { [native code] }`.
- While JavaScript can run (inside a host call), `cx.get_value(object, key)` and
  `cx.set_value(object, key, value)` take any key and call getters and setters;
  `cx.instance_of(value, class)` calls `Symbol.hasInstance`; `cx.strict_equals(a, b)` is
  `===`; `cx.catch(thrown)` turns a `Throw` into what a `catch` would see (an Error object
  for `Throw::Error`).
- `registry.add_source(name, text)` gives a module as TypeScript source, compiled with
  the program that imports it; it may import host modules and other sources by name.
  A Node built-in's name (`node:path`) given this way is what `path` and `node:path`
  resolve to, for `import` and for `require` on every target; `node:internal/*` only
  other sources can import. Such sources see the prelude's internal bindings, as
  Node's library sees `primordials`. A host module registered under the bare name
  (`rt.module("events")`) is the embedder's choice: `events` resolves to it, while
  `node:events` stays Node's (2026-12-13).
- `Rt::add_source(name, text)` does the same on a runtime.
- Node's built-in modules: with the `node` feature (on by default), `Rt::new` gives
  the registry the `vela-node` crate's ports of Node's library (`vela_node::install`):
  TypeScript sources named `node:*` and the Rust host functions they call
  (`vela:node/process`). When the sources include `node:internal/bootstrap/node`, it
  runs before a program that uses the prelude, as Node's bootstrap does. Its
  `process` decides how a run ends: `Rt::exit_code()` is the code a run left
  (`process.exitCode`, `process.exit(n)`, 1 for an error no `'uncaughtException'`
  listener handled), and `process.exit()` ends the run with `RunError::Exit(code)`,
  which no `catch` stops (2026-12-13). Host functions that ask the operating system
  (`os.cpus()`, `os.networkInterfaces()`, ...) go through the `vela-sys` crate, the
  only one with `unsafe` FFI to libc; they fail as libuv does, filling the context
  object Node's bindings take (`errno`, `code`, `syscall`) and returning
  `undefined`. A host function may return a tuple of up to eight values (2026-12-14).
- Native addons: with the `napi` feature (on by default), `Rt::new` registers
  `vela:addons` and `require` of a `.node` file loads it through Node-API (see
  docs/napi.md). The addon finds Node-API's functions in the executable, so an
  embedder's binary must export its symbols: link it with `-Wl,-export_dynamic` on
  macOS or `-Wl,--export-dynamic` on Linux, as `crates/vela/build.rs` does for Vela's
  own.
- Host imports are called directly (`add(1, 2)`). One used as a value (`const f = add`), read
  from `import * as m` or called with a spread (`add(...pair)`) is a function that passes on
  at most ten arguments, and throws a `RangeError` for more.
