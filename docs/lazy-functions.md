# Compiling functions when they first run (plan)

Planned 2026-12-16. Built so far: stage 2, and stage 1 but for moving lowering's own
errors into the scan, which stage 4 needs. Since 2026-12-25 the functions of the program
itself and its static imports wait as well, when it is run once (`Rt::run_compiled`).

Vela compiles every function in a file before the file runs. Programs call few of them.
JavaScriptCore and V8 compile a function the first time it is called; this is how Vela
would do the same.

## Why

Measured 2026-12-16, release build, on one Mac:

| Loading | Vela | Node 22 | Functions called, of those V8 saw |
|---|---|---|---|
| `typescript.js` (9 MB, one file) | 1,100 ms | 61 ms | 311 of 12,464 (2.5%) |
| npm's `commands/install.js` (513 files) | 570 ms | 78 ms | 388 of 3,657 (10.6%) |
| `@remix-run/dev` (1,863 files) | does not load yet | not measured | 2,558 of 18,292 (14.0%) |

Where the time goes for `typescript.js` (samples from a profile):

| Work | Share | Grows with |
|---|---|---|
| Lowering the syntax tree to IR (`compile_unit`) | 57% | functions compiled |
| IR to bytecode (`load_dynamic_module`) | 30% | functions compiled |
| Parsing | 7% | file size |
| The rest, running the file included | 6% | |

So 87% is spent per compiled function. If only called functions were compiled, loading
`typescript.js` should take roughly 200 ms. That is an estimate, not a measurement: the
analysis below adds a cost that is not known yet. npm gains less, since about half of its
time is outside these two steps.

Memory should fall too: loading `typescript.js` peaks at 519 MB, against 83 MB in Node.

## What is there already

- **Captures do not need the body compiled.** `Builder::closure` finds what a function
  captures by scanning it for names (`Mentions`), then compiles it.
- **A body's compile changes nothing in its parent** but the list of child functions.
- **Code can be filled in late.** The embedded prelude holds `Insn::Undecoded` until a
  function first runs, and `Program::read_function` then writes the real code.

## Stage 1: resolve names to ids, once

Today a closure's captures come from a set of strings. Each enclosing function scans the
bodies inside it again, so code nested *d* deep is read about *d* times, and each name is
hashed each time. When the scan meets syntax it does not know, the closure captures
everything in sight.

Instead, one pass over the file, after desugaring and before lowering:

- Every declaration gets a `BindingId(u32)`; every identifier is resolved to one, or to
  a global. Names are looked up here and nowhere later.
- Every function gets a `FuncId(u32)`, in source order.
- Every function gets a record:

```rust
struct FuncAnalysis {
    parent: Option<FuncId>,
    /// Exact, in a fixed order: the closure's capture slots.
    captures: Vec<BindingId>,
    /// Own bindings that some inner function captures: these need cells.
    captured_locals: Vec<BindingId>,
    uses_this: bool,
    uses_arguments: bool,
    uses_new_target: bool,
    /// Whether a typed copy could be worth making (stage 2).
    may_type: bool,
}
```

A name used in an inner function is added to the captures of each function between the use
and the declaration. The cost is one visit per identifier, plus that walk outwards.

What this fixes besides speed:

- Captures are exact. A name the inner function declares for itself no longer captures the
  outer one, so fewer locals need cells and more can be typed.
- `Scope` can be an array indexed by id in place of a `BTreeMap<String, Binding>`.

**The ids must be Vela's own.** SWC's resolver marks each identifier with a syntax
context, but Vela's own lowering adds names after it (`%req_0`, `$$vela_...`), so the pass
has to run after those are in.

This stage is useful alone: everything is still compiled up front, only faster.

**Built 2026-12-16:** names are numbers (`NameId`, in `vela-front/src/names.rs`), scopes are
keyed by them, and each function's body is read for names once, before lowering, not once
per enclosing function and per copy. The IR is unchanged. `typescript.js` loads in about
850 ms instead of 1,090, npm's `install.js` in 529 instead of 570.

**Built after that, the same day:** captures are exact. Names are still numbers for names, not
bindings: the scan knows the scopes lowering makes, and records only the names a function uses
and does not declare, which finds the same captures with far less change. It reads classes and
accessors too, so a function around one no longer captures everything in sight.
`typescript.js` has 39% fewer captures (133,153 to 81,648); its load time is unchanged.

A capture the scan misses would be a wrong program. Builds with debug assertions check every
lookup for that (`Inherited::unseen`).

## Stage 2: lower a function once when it has nothing to type

**Built 2026-12-16.** `compile_function` lowered a body as a generic copy, then as a typed
one, and, when that typed nothing, a third time without resume points. Of the functions
compiled with `typescript.js`, 91% ended there.

Now the plain copy comes first and records the slots a typed copy would type
(`Builder::would_type`). That is exact, not a guess: until a typed copy types its first
slot, its values have the types they have in the plain one. Only a function with such a
slot, a loop (since 2026-12-24) and no `try`, is lowered again as the generic and typed pair. Such a function now
takes three passes where it took two; it is 9% of them.

The IR is unchanged. `typescript.js` loads in about 720 ms instead of 855, npm's
`install.js` in 506 instead of 544.

**Measured after it:** of the samples in a profile of `typescript.js`, IR to bytecode
(`load_dynamic_module`) has 280, lowering 160, parsing 41. The register allocator's
setup (`FunctionLowering::new`) alone has 78, in its own code.

**Then the allocator, the same day.** `load.rs` kept what it knew of registers and blocks in
hash maps, and made a list of every instruction's operands each time it asked. Both are
numbered from 0, so the maps are now arrays, and `operands` calls back. The bytecode is
unchanged. `typescript.js` loads in about 525 ms instead of 725, npm's `install.js` in 419
instead of 494, `npm -v` in 82 instead of 96. Numbers in hand-written IR are limited to
16,777,215, as they now size those arrays.

## Stage 3: one code space that grows

This is the hard part, and stage 4 needs it.

Each file `require` loads becomes a `Program` with its own fixed `code`, `operands`,
`nums`, `strs` and `funcs`. A call to a function in another `Program` goes through
`call_foreign_values`, which saves the VM's state and starts a nested run loop on the
native stack.

Making each late function its own `Program` would therefore be easy and wrong: every call
to it would be a nested run, slower and limited by the native stack.

Instead, all runtime-loaded code goes into one append-only space:

- Functions are numbered across all files, and any of them is called the ordinary way.
- **Storage never moves.** An outer run loop keeps a pointer to the code while an inner
  call compiles more, so a `Vec` that reallocates would leave it dangling. Reserve a large
  address range and commit pages as it fills; the base address stays the same.
- The other tables need the same property, as instructions index into them.

This also makes today's calls between required files ordinary calls, which should help
programs made of many small files.

**Done on 2026-12-16**, for code loaded at runtime. `Program::runtime` is one program that
every `require`d or `eval`ed file is added to (`Program::add`):

- Its tables (`table.rs`) reserve their room at the start and never move. The system
  gives them pages only as they fill, so this costs address space, not memory.
- A file that does not fit starts another program, as every file did before, so there is no
  limit to run into. The suites also pass with the room cut to a few thousand instructions,
  where that happens all the time.
- `load::Shift` moves what a file's instructions point at. It names every instruction, so a
  new one does not compile until it is placed there.

Calls between such files are ordinary calls: 5 million take 77 ms instead of 265. Loading
takes as long as before, and `vela-bench` shows nothing slower. Calls between them and the
main program (the prelude and the entry's static imports) are still nested runs.

On the way: `enter` now takes the receiver. The `match` interpreter lost `this` in a
method call to another program.

Found, not fixed: the REPL numbers its own new functions and sites as if no file had been
loaded at runtime, and panics after one has (`require_reuses_the_session_cache`).

## Stage 4: compile on first call

Loading a file then does this:

1. Parse, desugar, analyse (stage 1).
2. Reserve ids for all its functions. Each gets its metadata (`length`, flags, source
   range) and an entry holding `Insn::Uncompiled { func }`.
3. Compile the top-level code only, and run it.

When `Uncompiled` runs:

1. Take the function's syntax tree and analysis.
2. Lower it to IR, then bytecode, appended to the code space. Functions inside it stay
   `Uncompiled`.
3. Set the function's `entry`, overwrite the `Uncompiled` instruction with a jump, and go on.

Compiling never runs JavaScript, so it cannot re-enter itself. Later calls use the new
`entry` and pay nothing.

`vela-vm` does not depend on `vela-front`, so the VM gets the compiler through a trait:

```rust
pub trait FunctionSource {
    fn compile(&mut self, func: FuncId) -> Result<vela_ir::Function, String>;
}
```

### What a file keeps

Each file keeps a `LazyUnit`: its bindings, its source map, and the bodies not compiled yet.

- **Bodies are moved out, not shared.** The analysis takes each function's body out of the
  tree into `Vec<Option<Body>>`, indexed by `FuncId`. Compiling takes it and drops it
  after. No reference counts, no borrowed pointers into a tree, and memory falls as
  functions compile.
- The compiler's `Context` borrows from the `LazyUnit` for one compile only.
- The map from a file's globals to heap cells (`cell_map`) lives as long as the file.

Parsing a function again from its source text would use less memory, as V8 does. It is
harder here: private names, `super`, strict mode and Vela's own rewrites all depend on
what surrounds the function. Start by keeping the tree and measure.

## Errors

JavaScript reports syntax errors when a file loads, even in functions never called. The
parser finds most of them, but lowering raises some itself. Those checks move into the
stage 1 pass:

- `break` or `continue` with nothing to leave
- an undeclared private name; deleting a private field or a variable
- `super` outside a derived class; `with` in strict code
- `const` without a value; a name declared twice in a scope
- everything lowering calls "unsupported"

One kind cannot be found early: a function needing more than 65,536 registers, which is
known only once it is lowered. It becomes an error at the first call.

## What must not change

- **Stack traces.** Names and files are known at load; positions are appended with the
  code. `DebugInfo` finds a function by where its code starts, in code order, which still
  holds if late code is always appended.
- **`Function.prototype.toString`, `name` and `length`.** From the metadata, so reading
  them compiles nothing.
- **Limits.** Compiling is not counted as steps.
- **Embedding.** `Program` is immutable and reusable across runs. Keep it so: the first
  version is for runtime-loaded files only (`eval`, `require`). The entry program and its
  static imports stay eager until this has proved itself.

## How to know it is right

- A switch, `VELA_EAGER=1`, compiles everything at load as now. The test suites run both
  ways and must agree.
- A test for each error above, in a function that is never called.
- Both interpreters, threaded and `match`, as every test already must.
- Timings for `typescript.js`, `npm -v` and npm's `install.js` after every stage, and
  `vela-bench` to see that running code is no slower.

## Order

| Stage | Useful alone | Risk |
|---|---|---|
| 1. Ids in place of names | yes | medium: touches all of lowering |
| 2. One lowering pass for plain code | yes | low |
| 3. One growing code space | yes | high: `unsafe`, and the call path |
| 4. Compile on first call | needs 1 and 3 | medium |

Measure after stage 2. Lowering alone is 57% of `typescript.js`, and stages 1 and 2 may
change how much is left to win.

## Open questions

- How large is the syntax tree of `typescript.js` in memory? It decides whether keeping
  bodies is good enough.
- Does reserving address space suit every platform Vela targets, or is a list of
  fixed-size chunks needed?
- Should small functions be compiled at load anyway? V8 does that for functions that look
  as if they are called at once, `(function () { ... })()`.
