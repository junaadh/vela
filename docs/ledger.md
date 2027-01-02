# Performance ledger

This document collects what other runtimes do to be fast, sorted by technique rather than by language. For each technique it covers why it works, where Vela stands, and what to do next. It replaces the per-language notes on Roc, Go and Swift, whose sources are listed at the end. Researched 2026-12-02.

## Where Vela stands

Measured 2026-12-12 with `cargo run --release -p vela-bench` (threaded interpreter, NaN-boxed values, collected heap) on Apple Silicon, in ns per iteration (per call for `fib_rec`), Vela best of 3:

| Workload | No types | Inferred | Types | QuickJS | node --jitless | Bottleneck the counters show |
|---|---:|---:|---:|---:|---:|---|
| `num_loop` | 7.5 | 3.9 | 3.4 | 13.4 | 7.9 | none: 5 instructions per iteration, no guards |
| `fib_rec` | 11.2 | 11.1 | 9.4 | 16.6 | 14.1 | 1 guard per call; call results are untyped |
| `closure_call` | 15.8 | 11.6 | 10.9 | 20.0 | 12.2 | indirect call through `CallValue` |
| `str_concat` | 22.4 | 18.8 | 18.6 | 39.1 | 17.4 | a new string block per iteration |
| `ts_calls_js` | 14.3 | 12.7 | 12.2 | 24.4 | 15.8 | 1 guard per iteration on a call result |
| `str_build` | 11.0 | 5.6 | 5.1 | 71.3 | 8.7 | none: appends in place |
| `objects` | 23.8 | 20.7 | 20.1 | 67.8 | 19.9 | inline-cached gets and sets; allocation |
| `arrays` | 25.9 | 22.0 | 21.5 | 52.6 | 39.1 | elements are untyped: a guard per `total + x` |
| `classes` | 53.8 | 51.5 | 59.7 | 135.5 | 68.1 | an allocation and two calls per iteration; 43–47 instructions |

Two findings shape everything below:
1. **Inference gives most of the speedup.** Annotations add 2–8% on top of it.
2. **What's left is in calls, closures and strings.** Arithmetic is already fast.

---

## 1. Decide types before the code runs

**Why it works:** an operation whose operand types are known compiles to one machine operation, or to one VM instruction with no type dispatch. Every fast runtime gets there either by a static type system or by proving types. Unknown types cost a branch, or a call into a generic runtime path, on every operation.

**The pattern that works:**
- Keep one generic path that is always correct.
- Add specialized paths used only where types are proven.
- Fall back to the generic path when a proof fails.

The fallback is what makes specialization safe to try. Without it, a compiler can only specialize what it can prove up front.

**In Vela, done in Phase B:**
- Each function gets a generic copy, and one with a loop a typed copy too. Without a loop the guards and moves cost more than typed operations save, as the interpreter checks for numbers either way: `width * height / 2` with its two parameters typed took 11.9 ms for 900,000 calls, and 9.5 ms (as without types) since 2026-12-24.
- Writes to typed local slots are guarded, unless the value's type is already proven.
- A failed guard resumes the generic copy at the same point. Resume points that no guard targets are merged away, so a wrong annotation costs the same per iteration as untyped code.
- Local inference (`let i = 0`) does most of the work.

**Next:**
- **Type function return values.** This is the biggest remaining gap. `fib(n-1) + fib(n-2)` and `total + scale(i)` stay generic only because call results are untyped. To fix it, infer each function's return type, and have the callee's typed copy return a proven type. The caller can then skip the guard when the callee is known statically, and guard the result otherwise.
- **Treat annotations as hints.** Spend effort on inference, not annotations. Vela can't make JavaScript types sound, so guards stay, but inference is where the gains are.

## 2. Specialize at the call site

**Why it works:** a check that the caller has already proven is wasted work. Runtimes that specialize generic code at call sites remove per-call type checks wherever the caller's types are visible.

**In Vela today:** every call to a typed function runs its parameter guard, even when the caller passes proven values. `fib_rec` pays 1 guard per call for this reason.

**Do:**
- Give each typed function a second entry: the block just after its parameter guards.
- In the front end, when a call's argument types match the callee's typed parameters, call that entry directly.
- `fib(n - 1)` passes a `number_sub` result, which is proven, so the guard count drops to 0.
- This is small: the IR needs a call variant (or a flag) that names the unchecked entry, and the loader records a second entry pc.

## 3. Keep values unboxed and inline

**Why it works:**
- An inline value has a fixed layout, so reading it is one load.
- A boxed value costs an allocation, an indirection and work for the collector.
- Fast runtimes keep integers, floats, small structs and short strings inline wherever they can.

**In Vela today (2026-12-12):** `Val` is 8 bytes, NaN-boxed as in JavaScriptCore. A number is its own IEEE bits. Anything else is a tag in the top 16 bits (`0xFFF9` to `0xFFFD`) over a 48-bit payload, in NaN patterns that canonical arithmetic never produces. Values from outside (host numbers, IR constants) are canonicalized on the way in.
- `Val` holds an `f64`, not a `u64`. Numbers load straight into floating-point registers, and "is it a number" is `x == x` first (every non-NaN number). Only NaN patterns reach the integer tag compare. With a `u64`, a typed `x + 1` chain crossed register domains on every operation (store from `d0`, reload into `x`, `fmov` back), and typed workloads were 25–65% slower.
- Strings are either a constant id (tag `0xFFFA`; `""` is id 0, so truthiness needs no lookup; the `typeof` names are 1–6) or a heap string (tag `0xFFFE`): a 24-bit block index and a 24-bit length, with all length bits set for long strings (see §5).
- `fill(Val::UNINIT)` on a callee's locals became a `memset_pattern16` call and gave `op_call` a stack frame. The fill is now a conditional store loop, which LLVM leaves alone.

Measured against the 16-byte enum, best of 3 alternating runs: untyped and wrong-annotation code 4–19% faster (`num_loop` −19%), `str_concat` 4–9% faster in every configuration, typed numeric code within ±4%. Typed `str_build` (`s = s + "x"`) was ~35% slower, from one record push per concatenation; the collected heap (§9) fixed that.

**Do: inline small strings.**
- The 48-bit payload holds 3 UTF-16 units, or 6 Latin-1 characters with a spare tag.
- Covers single characters, short keys and small number-to-string results without touching the heap.
- Every string operation needs an inline branch. Do it with the collected string heap.

## 4. Keep short-lived data off the shared heap

**Why it works:**
- Memory whose lifetime the compiler can prove never needs collecting. It goes on the stack, or into an arena freed all at once.
- The less that reaches the shared heap, the simpler and cheaper the collector can be.
- Runtimes that keep most values inline or on the stack get away with a simple collector that doesn't move objects.

**In Vela today:**
- Locals that no closure captures live in the frame; only captured locals get cells.
- The heap (§9) is reset, keeping capacity, at the start of each top-level call, and collected within a call once it has grown.
- Closures capture only the bindings they mention.

**Do:**
- **Use escape analysis for string temporaries.** A concatenation whose result is used only within its statement could use scratch space and never reach the arena.
- **Long calls** are handled by the collector (§9).

## 5. Reuse memory in place when no one else can see it

**Why it works:** a "copy" whose original nobody else can observe can be done as a mutation instead. Value-semantics runtimes check uniqueness (a reference count of 1) at run time and mutate in place. That turns a functional-style `append` in a loop from O(n) into amortized O(1).

**In Vela today (2026-12-12), done the way Go's `append` works:**
- A heap string is a block (`{start, capacity, used}` in `crates/vela-vm/src/heap.rs`) plus a length carried in the value. At 16,777,215 units and above, an immutable view holds the full length and keeps the backing block alive. Units below `used` never change.
- `Heap::concat`: when `a` is the longest string in its block (`len == used`) and the block has room, `b` is written after it and `used` grows. Holders of shorter strings in the block still see their own length. No reference count is needed.
- Otherwise the result gets a new block with room to double, so `s = s + x` in a loop is amortized O(len x).
- `append` is a direct path for that case (heap string plus string, room left). It skips the conversion machinery and stores a single character without a `memcpy` call. Before it, typed `str_build` was 66% slower than the old arena despite the in-place append. After it, it is within 5%.
- Integral numbers below 2^53 are formatted by a digit loop, not `ryu_js`. `"item-" + i` (`str_concat`) is 37–42% faster than before step 2.
- Test: `strings_sharing_a_block_stay_intact` (`crates/vela/tests/gc.rs`).

## 6. Call directly when the target is known

**Why it works:**
- An indirect call has to load the target, check that it is callable, set up its captures and then jump.
- A direct call can be inlined, and inlining exposes more of §1 and §4.
- Fast compilers prove the single target when they can see enough: a `final` method, a non-escaping closure, a set of functions computed at compile time.
- Otherwise they guess the dominant target from a profile, check it, and call directly.

**In Vela today:** named function declarations compile to direct `Call`. Function values go through `CallValue`, which checks the tag, looks up the closure record and copies the captures.

**Do:**
- **Statically:** a `const` binding initialized with an arrow function and never reassigned has exactly one target. Calls through it can become direct calls that pass the captures, with no closure record lookup. This covers `closure_call`.
- **With feedback (§7):** at a `CallValue` site, record the targets seen. Then specialize with a guard on the dominant target, falling back to `CallValue`. Vela's guard and deopt machinery already does the guarding.
- **Later, compile-time sets of targets:** compute the set of functions that can reach each call site, and switch over them directly. This is powerful, but it's the hardest piece to get right; one compiler was rewritten largely because of it.
- **Done (2026-12-19): three slow calls.** Nanoseconds before, after, Node 22 without its JIT, Node 22:
  - `sort` with a callback, per item of a reversed list: 262, 43, 13, 7.7. The VM sorts (`sort.rs`, V8's TimSort, so a callback gets the same pairs in the same order as in Node) and calls the callback itself. 1,000 random numbers, made and sorted: 474, 351, 205, 144 µs.
  - `f(...list)`: 82, 40, 19, 4.6. The list is passed as it is, not copied first. `f(x, ...list)` still makes one: 82, 76, 17, 4.6.
  - `arguments.length` alone: 114, 37, 21, 0.4. No object is made. `arguments[0]`: 132, 96, 23, 0.3.
  - A LOS login did not change: 27.4 and 27.3 ms of CPU (medians of 4 alternating runs of 240).

**Text, objects and JSON in a login (2026-12-19).** The busy time of a login's JavaScript thread is about 23% JSON, 23% instruction handlers, 11% text, 8% collection, 6% structures and 5% calls, so most of what was slow was not bytecode. Six changes: a structure keeps the list of its keys, so `Object.keys`, spread and `Object.assign` of plain objects copy whole (`Heap::listed`, `copy_whole`); computed keys have a cache (`known_key`, `written`); patterns that are only characters in a row are matched without the engine or any allocation (`heap/sequence.rs`, checked against the engine on 30,000 random patterns); `==` of two values of one known primitive type is `===`; JSON text is scanned a word at a time and short pieces are copied in place; a JSON object is made once its structure is known. Per login: 556 to 491 million instructions and 28.4 to 25.5 ms of CPU (Node 22: 461 and 25.2; without its JIT: 506 and 26.6; means of three alternating runs). In µs, before, after, Node without JIT, Node: `Object.keys` of 12 0.37, 0.03, 0.01, 0.01; spread of 12 0.40, 0.03, 0.02, 0.01; `Object.assign` 0.64, 0.09, 0.11, 0.10; parse nested JSON 285, 239, 191, 197; quote it 361, 169, 144, 140. Still slower than Node without JIT: a `/^\/*/` replace 2.4×, dense `exec` loops 2.5×, `joinPaths` 1.9×, `new RegExp` of unseen text 10×. Not done: a collection marks the same 650,000 long-lived cells each time, about 9 ms every ten logins.


## 7. Specialize from runtime feedback

**Why it works:** static analysis can't see what a program actually does. A recorded profile can: hot call targets, observed types, branch frequencies. Feeding it back into an ahead-of-time compile captures much of a JIT's benefit, without a JIT. Profile-guided inlining alone has measured 12% on a real library, and over 20% on microbenchmarks.

**In Vela today:** the `Stats` counters (`Vm::set_counting`) count operations, guards and calls. They do this in a separately compiled interpreter loop, so normal runs pay nothing. They don't yet record *what* each site saw.

**Do:**
- Extend counting to record a few things per site: the observed type at each guarded write, and the target at each `CallValue`.
- Save these as a profile. A second compile then uses them to type slots that inference couldn't, and to devirtualize calls (§6).
- This is also the "runtime feedback baseline" the README lists as pending. It answers whether annotations add anything beyond inference plus feedback.

**Done (2026-12-19): caches for every property read.** A site's cache (`cache.rs`) holds an own, inherited or absent property, or a getter, at any depth. One counter for each prototype chain says whether it still holds; a change to the structure of any object in the chain moves it on. A table shared by all sites, keyed by structure and name, answers sites that see many structures. It replaced emptying all caches after some changes.

| ns, loop included | Before | After | Node 22, interpreter only | Node 22 |
|---|---|---|---|---|
| Method, 4 prototypes up | 42.5 | 14.8 | 16.1 | 0.4 |
| Getter on the prototype | 29.3 | 16.7 | 14.0 | 0.3 |
| `map.size` | 95 | 23 | 10.4 | 0.4 |
| Absent property of an object | 15.3 | 7.2 | 9.0 | 0.3 |
| Absent property of a function | 21.9 | 9.5 | 8.6 | 0.4 |
| `array.hasOwnProperty` | 41.9 | 19.3 | 14.3 | 3.3 |
| Own property, 16 structures | 15.6 | 12.1 | 12.7 | 2.1 |
| Method 4 up, 16 structures | 48.0 | 21 | 22.0 | 3.2 |
| `{}`, then two properties added | 16.7 | 18 | 16.7 | 0.3 |

React `renderToString` of 150 rows went from 2.79 to 2.75 ms. A LOS login went from 29.5 to 29.2 ms of CPU (medians of 3 runs of 240; Node 22 24.5, Bun 1.4.2 21.4): property access is not what is slow there.

## 8. Keep safety checks, but make them cheap

**Why it works:** safe runtimes keep bounds, overflow and tag checks, but hoist or remove the ones that are proven redundant. Removing checks without proof trades safety for speed; hoisting them gets the speed and keeps the safety.

**In Vela today:** every `number_*` instruction re-checks its operands' tags and returns an error on a mismatch. The VM stays fully safe Rust. A typed loop runs 5 instructions per iteration, and the checks are well-predicted branches.

**Do:** nothing yet. If profiling ever shows tag checks matter, check once per block, or once at loop entry, for slots the loop writes only with proven values. Never remove them.

## 9. Reclaiming memory: policy first, collector second

**Why it works:**
- **Reference counting** frees memory promptly and allows in-place reuse (§5). Its cost is counting traffic, and it can't free cycles.
  - It works on its own only when cycles are impossible, which immutable values guarantee.
  - Shared across threads, the counts need atomic operations.
- **A tracing collector** handles cycles. It is cheap when most values never reach the heap (§3, §4).
  - **Done (2026-12-19), from measurements of LOS logins.** A login allocated about 33 MB, more than half of it two-byte text, and a collection took 9.7 ms every 4 logins. Of that, 8.1 ms was marking the same long-lived 74 MB again.
    - The budget between collections is 250% of the live size. It was meant to be that before, but a guard for string ids, which have 24 bits, took every byte for an empty string and cut it to about 180%. Strings are now counted themselves.
    - A value is checked for its mark where it lies, and only newly marked ones are listed: marking 8.1 → 6.8 ms. Asking for memory ahead (prefetching) gained nothing, in two designs.
    - UTF-8 from the host is decoded into the heap directly: 720,000 characters 243 → 110 µs (Node 22: 86).
    - Text put in front of a string of 64 Ki units or more is written into room left before it, and the new string takes the units over. A login did that three times to 2 MB of text, copying it each time.
    - Login 28.8 → 27.4 ms of CPU (medians of 240 logins; Node 22 24.3, Bun 1.4.2 21.0). Resident memory 482 → 578 MB (Node 517, Bun 897). By budget: 400% 27.0 ms and 777 MB, 300% 27.1 and 638, 200% 27.8 and 522, 150% 28.0 and 468, 100% 28.5 and 421.
    - **Looked at again (2027-01-01), with the JIT: nothing paid, so nothing changed.** Marking is most of a collection in `ts`, `acorn`, `babel` and `prettier`; in the ray tracer it is sweeping dead objects, about 3.5 ns each.
      - A budget of 400%, 600% or 1000% gave no clear gain (`babel` 2%, within the noise; `acorn` and `ts` slower) and up to twice the memory or more. A budget of 4 to 32 MB, to stay in the cache, was slower (`babel` 260 → 470 ms at 4 MB).
      - Order of marking, by time in `mark`: last in, first out, as now, was best. First in, first out took up to 2.5 times as long; reading a record ahead of its turn, or a value's children first to last, gained nothing.
      - Sticky mark bits: of what a collection marks in those programs, only 10 to 21% was marked by the one before, so that is the most a young collection could skip, for a write barrier in compiled code. In `react` and the ray tracer it is nearly all, but there marking is under 1% of the run.
    - These are with a warm compile cache. It holds one build of Vela, so the first start of a new build compiles everything again and keeps about 170 MB more.
    - Not done: objects with their slots inside. Arrays, closures and trees of objects already take no longer to make than in Node's interpreter; an object of three fields takes 14 ns against 9.
  - What has worked in practice: concurrent marking, not moving objects, and a "pacer" that triggers collection with a memory/CPU knob plus a soft memory limit.
  - Recent work scans memory in cache-friendly page-sized spans, cutting GC overhead by 10–40% in programs that collect heavily.
- **The host should own the policy.** A CLI can skip freeing altogether, and a server can reset an arena per request.

**In Vela today (2026-12-12):** a precise, non-moving, stop-the-world mark-sweep collector (`crates/vela-vm/src/heap.rs`), built on Go's runtime allocator ideas.
- **Layout.** Fixed-size objects (cells, closures, string block headers) live in slabs with a state byte per slot and a free list. Variable-size storage (string units, captured-cell lists) comes in power-of-two size classes, each with its own free list. Indices never move, so a `Val` stays valid.
- **Safe points.** A collection runs only at the end of an allocating instruction, when every live value is in a register. Roots are the registers in use, the module globals (cells `0..globals`) and the host call arguments. The `match` loop checks between instructions. A frameless threaded handler that allocates checks `due()` and jumps to `op_collect_slow`, so the check costs no stack frame. The framed and slow handlers collect directly.
- **Pacer.** Collect when bytes allocated since the last collection reach max(1 MiB, live × 2), like Go's `GOGC=100`.
- **Limit.** `Limits::heap_bytes` (default 1 GiB for embedders and 4 GiB for the 64-bit CLI, configurable with `--max-old-space-size` in MiB). Live data past it fails the call with `RunError::HeapLimit`.
- **Reset.** The heap is still reset, keeping capacity, at the start of each top-level call, so short calls never collect and a warmed-up VM doesn't allocate (`tests/alloc.rs`).
- **Stress mode.** `Rt::set_gc_stress` collects at every safe point. Every language test runs with it on and off, typed and untyped.
- Tests: `crates/vela/tests/gc.rs`. A million short-lived strings and closures run under a 4 MiB limit; live data over the limit fails; values reachable only through closures, cells and globals survive.

**Do:**
- Keep the host owning the policy: the limit is in `Limits`. A host-driven "collect now" or per-request reset could follow.
- Sweep cost is proportional to slab size. If it shows up, sweep lazily per size class, as Go does.
- **Don't adopt reference counting.** JavaScript objects, once Vela supports them, can form cycles. The collector should be tracing, and should not move objects, so that the index-based `Val` stays valid. It also stays simple if §3 and §4 keep most values out of the heap.

## 10. Treat compile time as part of performance

**Why it works:** an embedded VM compiles at startup, so compile time is latency the user sees. Runtimes known for fast builds achieve it by design:
- dependencies form an acyclic graph, and each module is compiled once;
- compiled results are cached in a format that loads without parsing;
- the optimizer is deliberately simpler.

**In Vela today:**
- Compiling twice (the generic and typed copies) raised compile+verify for `fib` from about 10 µs to 19 µs.
- The telemetry host app starts in about 260 µs, against 194 µs for QuickJS.
- Imports must be acyclic.

**Do:**
- Track startup in `vela-bench` next to throughput.
- Skip the typed copy when inference finds nothing to type; this is already done.
- Later, cache verified IR (or bytecode) per source hash in a format that loads without parsing. IR text already exists, but it is parsed on load.

## 11. Fast data structures for when objects arrive

**Why it works:**
- Hash tables that probe a group of slots at once using control bytes ("Swiss Tables") use CPU caches better.
- Splitting a map into bounded tables avoids one huge resize. Such a rewrite cut map memory by up to 70% in a large deployment.
- Small maps need a separate fast path, or they can get slower.

**In Vela today (2026-12-12), JavaScriptCore's model:**
- **Structures** (`crates/vela-vm/src/shape.rs`): a transition tree from the empty structure. Objects built with the same properties in the same order share one, so a property's slot is a property of the structure. A structure up to 8 properties finds a name by walking its chain. A larger one builds a name→slot table on demand, and hands it to its child when a property is added, so filling an object one property at a time is O(1) per property.
- **Objects** are a slab record `{structure, start, capacity}` with their values in power-of-two chunks of `Val`, grown by doubling like a Go slice. They are collected like everything else. Structures are not collected, only reset with the heap; they count against the heap limit.
- **Names** are interned. Names in the program are interned at load. Computed keys (`o[k]`) are interned at run time into a per-call table that continues the program's numbering.
- **Inline caches**: each named access site (`o.x`, `o.x = v`, `o["x"]`) has an entry `{structure, slot, next}` in a per-call copy of the program's site table. A get hits when the object's structure matches: one load. A set hits on the same test and either stores (an existing property) or stores and moves the object to the cached next structure (adding one, when there is room). The threaded hit paths have no stack frame. A miss runs the generic lookup and refills the cache.
- `objects` workload (allocate `{x, y}`, one write, three reads per iteration), Apple Silicon, ns per iteration, best of 5: 23.76 untyped, 20.68 inferred, 20.11 annotated, against QuickJS 67.76 and node --jitless 19.9. About 3× faster than QuickJS, level with V8's interpreter.

- **Arrays** (2026-12-12): a slab record `{start, len, capacity}` with elements in the same chunks as object slots, grown by doubling. They share the object tag, told apart by payload bit 47. A number key that is an array index skips interning entirely: the threaded `get.index`/`set.index` handlers load or store an element in range (or append one with room) with no stack frame, and `a.length` is answered in `get.prop` without a cache entry. Built-in methods run behind `call.method`, which the arrays and strings answer before any property lookup. `arrays` workload (push, `for...of`, index loop over 10^6 elements), ns per element, best of 3: 25.87 untyped, 21.48 annotated, against QuickJS 52.58 and node --jitless 39.15 (43.9 annotated before the fixes below).

- **Prototypes and classes** (2026-12-12): a structure also fixes the object's prototype, as in JSC. Each prototype object has its own empty root structure, so an inline cache that checks the receiver's structure knows its prototype and that it lacks the name. A get that misses on the object walks the chain; a hit at any depth is cached with the count of the changes to its prototype chain (§7), and costs one more load and compare. Prototypes are kept alive by the structures that name them. A class is an object holding its constructor closure; `new C(a)` lowers to `prototype = C.prototype`, `new.object` with that prototype, `call.this`, and `construct` (the returned object or the new one). `this` is a VM register the caller sets after entering the callee, which the callee copies into a local as its first instruction, so frame entry stays unchanged for plain calls (one store). `classes` workload (`new Vec2(i, 1)` and one `dot` call per iteration), ns per iteration, best of 3: 81.0 untyped, against QuickJS 133.6 and node --jitless 68.3.

**Do:**
- **Done (2026-12-12): class hot paths.** Three changes took `classes` from 81 to 54 ns untyped, below node --jitless (68):
  - `new.object`, `call.this` and `call.method` on objects now have frameless fast paths. A method call hits the site's inline cache, own or first-prototype, then `enter_fast`.
  - A prototype caches its instances' root structure, and each root records the widest object built from it. `new` allocates that capacity up front, so a constructor's property adds hit the cache's "room left" path instead of growing.
  - A base-class field without an initializer is no longer set to `undefined` first when the constructor starts by assigning every field in order, with right sides that don't mention `this`. Nothing can observe the difference, and it saves a store and a structure transition per field.
- **Annotated `classes` reads slower** in `vela-bench` (about 60–70 ns vs 54). The annotated constructor runs the same instruction count, with two frameless guards in place of two local reads. Best-of-15 wall times of the CLI are level (91 vs 95 ms per 10^6). So far this looks like layout noise; profile before acting.
- **Computed keys** with string values hash on every access. A per-site cache of the last key would cover string keys in loops.
- **Done (2026-12-12):** `for...of` keeps its index in a typed local, so the loop test and increment are `jnl.num`/`add.num` in both copies. A declaration whose next touch is its initialization, in an uncaptured local, now lowers to one plain store instead of `clear` + `init.local` (every per-iteration `const x`, and any `let x = ...` declared where it is initialized). `a.push(x)` with room runs in the frameless `call.method` handler: a store and a length bump. The `for...of` loop went from 22 to 17 instructions per element, the workload from 43.9 to 21.48 ns.
- **Element reads are untyped**, so `total + x` is a generic add and a guard. Element kinds (below) would fix it.
- **Layout noise**: after this change, untyped `num_loop` measured about 20% slower in `vela-bench`, with byte-identical bytecode and hot handlers. A standalone harness running the same loop showed no difference. Code placement in the bench binary moves untyped numbers by this much, so treat single-workload swings under about 20% on the untyped columns as layout until a profile says otherwise.
- **Element kinds** (V8's packed SMI/double/elements): not needed while every element is a `Val`, but a numbers-only array could skip the NaN-box checks.
- **Dictionary mode**: an object used as a map (many computed keys) builds a long structure chain. Switch such an object to its own Swiss-style table past a threshold, as JSC and V8 do.
- **Megamorphic sites** miss every time and do a full lookup. A global (structure, name)→slot cache behind the per-site caches (like `objc_msgSend`'s method cache) would cover them.
- **Object literals** add properties one at a time through the caches. The site could cache the final structure and allocate with the right capacity directly.

## 12. Interpreter dispatch and instruction encoding

**Why it matters:** an interpreter spends much of its time between instructions: finding the next handler, decoding its operands, and recovering from mispredicted indirect branches. The literature agrees on several points, though no single paper measures every option.

**What the evidence supports:**
- **Fixed-width instructions, each decoded in its own handler.**
  - Compressed or variable-length encodings save 40–60% of the space but cost about 9% in speed ([Huffman-compressed bytecode](https://www.researchgate.net/publication/2910081_Generation_of_Fast_Interpreters_for_Huffman_Compressed_Bytecode)).
  - The opposite trade pays: threaded code uses about 4× the memory of plain bytecode, but costs about 3 machine instructions per dispatch instead of 7 ([When are Bytecodes Faster than Direct Execution?](https://www.researchgate.net/publication/2749121_When_are_Bytecodes_Faster_than_Direct_Execution)).
- **There is a size sweet spot, and it was found by measuring.**
  - wasmi, a Rust interpreter, got faster when its instructions shrank from 16 to 8 bytes. It tried 4 bytes and went back: "8 bytes per instruction word was the sweetspot" ([changelog](https://www.github.com/wasmi-labs/wasmi/blob/master/CHANGELOG.md)).
  - Its later move from a stack machine to a register machine made it 80–100% faster, with about 30% slower compilation ([v0.32](https://wasmi-labs.github.io/blog/posts/wasmi-v0.32)).
- **Fewer instructions beat smaller instructions.** Register-machine code is larger than stack-machine code, but runs 1.48× faster with `switch` dispatch and 1.15× faster with inline-threaded dispatch ([Virtual Machine Showdown](https://mural.maynoothuniversity.ie/10185/1/KC-Virtual-2008.pdf)). Fused instructions, like Vela's compare-and-branch, work the same way.
- **Encoding matters less than dispatch and handler quality.**
  - An in-place WebAssembly interpreter, which runs the original bytes with a constant-time lookup table, matches interpreters that rewrite the code ([Titzer, OOPSLA 2022](https://arxiv.org/abs/2205.01183)).
  - Deegen generates its handlers from a description of each instruction's semantics. With register pinning, a register dedicated to type tags, and specialized instructions (quickening), its interpreter is 31% faster than LuaJIT's ([Deegen](https://arxiv.org/abs/2411.11469)).
- **Threaded dispatch helps, by an amount that depends on the hardware.**
  - Context threading claims to remove about 95% of dispatch mispredictions and 30–40% of execution time against plain bytecode, but only about 5% against subroutine threading ([slides](https://cdp-workshop.github.io/CDP/previous/CDP05/slides/CDP05-berndl.pdf), [Zaleski](https://www.eecg.utoronto.ca/~stumm/Theses/Zaleski-PhD08.pdf)).
  - Modern x86 branch predictors handle one central `switch` well. ARM predictors were weaker, so threading helps more there ([Don't Trust Folklore](https://researchr.org/publication/RohouSS15), [discussion](https://www.python.org/pipermail/python-dev/2015-August/141183.html)).
  - A tail-call-threaded interpreter in Rust measured about 1.3× faster than its `match` loop on an Apple M5, and about 2× on an M2.
- **Dispatch mispredictions come from predictor capacity, not history length.** Zheng and Sasaki ([IEEE CAL 2026](https://arxiv.org/abs/2609.34263)) report on CPython 3.13, Intel Raptor Cove:
  - dispatch branches cause 80.9% of indirect mispredictions;
  - indirect-branch misprediction rates are 15–25× SPEC's;
  - quadrupling the indirect predictor (ITTAGE) gives 5.1% more instructions per cycle, and adding entries alone gets all of it.

  Their proposed hardware (a `BR.DISP` instruction plus a 1.3 KB engine that reads bytecode ahead) gives +3.2% IPC in simulation. It exists in no shipping CPU, and the paper has no numbers for software-only techniques. The lesson that transfers: handlers and dispatch sites compete for limited predictor capacity, so measure mispredictions on the target CPU instead of assuming.
- **Measure against an honest baseline.** CPython 3.14's tail-call interpreter was announced as 9–15% faster. The real gain was about 3–5%, because a Clang 19 bug had slowed the baseline ([Ken Jin](https://fidget-spinner.github.io/posts/apology-tail-call.html), [Nelson Elhage](https://blog.nelhage.com/post/cpython-tail-call/)).

**In Vela today:**
- `Insn` is a 16-byte, fixed-width enum, decoded once at load time. Its fields sit at fixed offsets, so it is already "fixed width, decoded in the handler".
- Compare-and-branch is fused into one instruction.
- Dispatch is by tail calls between handlers, one per instruction (`threaded` feature, on by default since 2026-12-11). The `match` loop stays as the reference: `--no-default-features` selects it, and every test runs on both.
  - Every instruction has a handler, so a run never crosses into the `match` loop. The loop's `Exit::Handback` stays: it is how compiled tiers will leave (§13).
  - A handler's fast path makes no calls, so LLVM gives it no stack frame. Anything that calls (conversions, concatenation, string compares, `Vec` growth, faults) is a separate `#[inline(never)]` slow handler reached by tail call at the same `pc`. Only `add.str` and `host.call` keep a frame: their call is the work.
  - Indexing uses `get` and pushes use `push_within_capacity`: the panic behind `[]` and the growth behind `push` are calls, and either alone gives the handler a frame.
  - Spills count too: test a value's tag in place before copying it out, read a value after anything it would otherwise live across, and store in each `match` arm rather than storing one merged value.
  - Threaded against the `match` loop (2026-12-11, Apple Silicon, same pinned compiler, best of five, three interleaved rounds, ns per iteration):

    | Workload | Typed: `match` → threaded | Untyped: `match` → threaded |
    |---|---|---|
    | `num_loop` | 5.17 → 3.30–3.34 (1.55×) | 12.7–12.9 → 8.6–8.8 (1.47×) |
    | `fib_rec` | 13.0–13.3 → 8.8–8.9 (1.48×) | 15.4–15.9 → 11.0–11.2 (1.40×) |
    | `ts_calls_js` | 18.5–18.9 → 12.6–12.8 (1.49×) | 22.4–23.2 → 17.2–18.0 (1.30×) |
    | `str_build` | 6.7–7.3 → 4.9–5.1 (1.4×) | 14.0–15.3 → 10.3–11.2 (1.37×) |
    | `closure_call` | 14.3–14.7 → 10.8–11.7 (1.29×) | 19.6–20.7 → 16.5–20.0 (noisy) |
    | `str_concat` | 31.9–32.0 → 28.4–28.7 (1.12×) | 41.6–42.0 → 36.8–36.9 (1.14×) |

    Typed code threaded is faster than `node --jitless` on every workload but `str_concat`. Branch-miss counters are not measured yet.
  - On the way: partly threaded paths were slower than unthreaded ones. Each crossing between the two interpreters costs about 1–1.5 ns; typed `fib_rec` went from 13.6 to 17.9 ns while `call` and `return` had no handlers. Port whole hot paths, not single instructions.

**Do:**
1. **Done (2026-12-11).** **Threaded handlers via tail calls (`become`, nightly).** Keep the `match` loop as the stable reference, and run every test on both.
   - Keep the interpreter's state in arguments.
   - Decode operands inside each handler.
   - Keep calls off the fast paths; faults, frame growth and the step limit go to cold handlers.
   - Keep bounds checks as compare-and-trap: they are well predicted and cheap, and they keep malformed IR from causing undefined behaviour.
2. **Then 16 against 8 bytes, as its own measured step.** Getting to 8 bytes means `u16` slot numbers and a constant pool for `Num`'s `f64`.
3. **Keep fusing common instruction pairs.** **Done for text and branches (2026-12-19):**
   - A read of a local that is certainly initialized uses the local's slot; a result stored in one is written there directly. Only reads that can fail keep `get.local`.
   - `&&`, `||` and `!` in conditions, and expressions whose value nothing reads, are jumps and make no booleans.
   - `===`, comparisons with `undefined`, `null`, booleans and whole numbers, and `typeof x === "name"` are one compare-and-jump.
   - A `switch` with four or more cases, all literal strings or numbers, is one table lookup (`switch.rs`).
   - Equal literals of code loaded at runtime are one string; strings up to 5 bytes are in the instruction.

   | | Before | After | Node 22, interpreter only | Node 22 |
   |---|---|---|---|---|
   | 20-case string `switch`, last case (ns) | 178–183 | 14 | 56 | 10 |
   | 20-case number `switch`, last case (ns) | 64 | 6.0 | 15 | 1.1 |
   | `===` of two equal literals (ns) | 13.2–13.5 | 6.3–6.6 | 8.0–8.3 | 0.7 |
   | `===` of unequal strings in the entry file (ns) | 10.7–11.6 | 10.9–12.1 | 7.1–7.9 | 0.7–0.8 |
   | React 18 `renderToString`, 150 rows (ms) | 4.00–4.02 | 2.79–2.82 | 1.25 | 0.16–0.17 |
   | LOS login, CPU (ms, 3 runs of 240) | 30.7–30.9 | 29.3–29.4 | – | 24.0–24.5 |

   The `switch` and `===` rows include the loop around them. What is left on top of the render is calls and property lookup.
4. **Measure honestly:** the same pinned compiler for both interpreters, runs interleaved, and branch-miss counters where the platform exposes them.

---

## 13. Tiering: start interpreted, compile what gets hot

**Why it works:** most code runs a few times and most time is spent in a little of it. A tiered runtime starts everything in a cheap tier and spends compile time only on code that has proven hot. V8 runs Ignition (interpreter), then Sparkplug (a baseline compiler that translates bytecode almost one-to-one, with no analysis), then Maglev and TurboFan (optimizing) ([Sparkplug](https://v8.dev/blog/sparkplug), [Maglev](https://v8.dev/blog/maglev)). LuaJIT compiles a loop after 56 iterations by default (`hotloop`, [running LuaJIT](https://luajit.org/running.html)). The optimizing tiers speculate on observed types, guard the speculation, and deoptimize back to the interpreter when a guard fails.

**Why AOT alone is not the plan:** compiling ahead of time covers only code that exists at build time and pays compile cost for cold code. Vela keeps the interpreter as the tier every program starts in, and compiles at run time where the platform allows it.

**What makes this cheap in Vela:**
- **One frame layout for every tier.** Compiled code reads and writes the same `vm.regs` frame, with the same register numbers, as the interpreter. Switching tiers in either direction is then "continue at pc N with this frame", with nothing to translate. Deoptimization, the hardest part of V8's design, reduces to what the threaded interpreter already does.
- **Leaving native code is a handback.** The threaded interpreter's fallback returns `Exit::Handback { pc, base, top, steps }` when the `match` loop reaches an instruction with a threaded handler. A compiled function leaves the same way: at an instruction boundary, with the frame already in place. Every tier speaks `Exit`.
- **On-stack replacement at the backward jump.** A long-running loop has to switch to native code mid-function. Backward jumps already spend a step (`jump!` in the threaded handlers, `tick!` in the `match` loop); the loop's hotness counter goes at the same place. When it crosses the threshold: compile, then jump to the native loop header with the current frame.
- **Types without warm-up.** V8 must collect feedback before it can specialize. Vela's typed copy is specialized before the first run, so the first compile can already turn `add.num` into one floating-point add. The threshold only keeps compile time off cold code.
- **The IR already has Cranelift's shape.** Vela's IR passes values to blocks as block arguments; so does Cranelift's ([cranelift.dev](https://cranelift.dev)), the Rust code generator used by Wasmtime. Lowering is close to one-to-one.

**What stays in the runtime library:** generic JavaScript operations (`js_add` on unknown values, string concatenation, closures, cells) become calls into the same Rust functions the interpreter uses (`Heap::concat`, `to_number`). The gain is large in typed code and small in generic code, the same split the benchmarks show today with a bigger gap.

**Host functions:** a native call site can call a Rust or C host function directly. With a typed host signature, `number` arguments pass as raw `f64` with no boxing and no guard. A C API passes numbers and booleans directly and everything else as handles, never `Val`, so the internal representation stays free to change.

**Constraints:**
- **Platforms.** Apple silicon needs JIT memory mapped with `MAP_JIT`, a write/execute toggle around each write, and an entitlement for hardened apps ([Apple](https://developer.apple.com/documentation/apple-silicon/porting-just-in-time-compilers-to-apple-silicon)). iOS and consoles do not allow it at all. So the JIT is optional at build time and switchable at run time, like V8's `--jitless` ([V8](https://v8.dev/blog/jitless)), and the interpreter is the guaranteed tier everywhere.
- **Safety.** Generated code is outside Rust's guarantees and outside Miri's reach. It is the one deliberate exception to §8's fully safe VM, kept behind a feature. The defence is differential testing: every test runs with the JIT off and with a threshold of 0 (compile everything on first call), and the results must agree. This is the same discipline as running every test with `threaded` on and off. Fuzzing follows.

**Do, in order:**
1. **Finish the threaded interpreter.** Done 2026-12-11 (§12). It is tier 0 and the landing place for every exit; a JIT over a half-threaded interpreter inherits today's crossings.
2. **Loops of numbers. Done 2026-12-31**, for both uses, by one compiler:
   - *Finding them costs nothing.* No counters: a run takes its steps 65,536 at a time, and the backward jump that finds none left is looked at (`Vm::warm`). A loop that is met with 100,000 steps spent is compiled.
   - *`vela-vm/src/tier.rs`* cuts the loop out as a `Region`, which has no addresses and no positions, and puts `Insn::Loop` at its start. It knows of no code generator: `Compiler` is a trait. Everything that reads bytecode for a message or a trace asks `Program::insn`, which gives the instruction that was there.
   - *`vela-jit`* makes code of a region with Cranelift. The code calls nothing and has no relocations, so the same bytes serve the JIT and an `Archive` made ahead of time (`vela build --native`), where a loop is found by its region.
   - *Numbers stay numbers.* A slot is an `i32`, an `f64`, a boolean or a value in all of a loop, by what the frame had when it was found hot; ahead of time that is guessed. Boxed values in integer registers made a float loop slower than the interpreter (21.6 to 30.1 ms); held as floats it takes 6.7. Code that leaves too often is given up, made once more with fewer guesses, and then left alone.
   - *The interface* is C's: `extern "C" fn(*mut Context) -> u64`. The archive is stamped with the version, the processor and the form of values.

   ms, fastest of 5, 5,000,000 rounds unless the name says otherwise, all in one sitting (Apple silicon, 2026-12-31, Node 26.15.1; Node's own differ by 20% between sittings):

   | | Interpreter | With code | Node |
   |---|---|---|---|
   | `s += i` | 21.2 | 4.9 | 23.2 |
   | `x = x * a + b` | 30.5 | 8.2 | 7.0 |
   | xorshift | 61.0 | 9.3 | 8.1 |
   | `h = (h << 5) - h + i \| 0` (5.3 since step 3) | 47.9 | 31.1 | 22.7 |
   | Collatz to 60,000 | 86.3 | 18.8 | 8.3 |
   | Mandelbrot, 120 by 120 | 20.1 | 2.7 | 2.3 |
   | primes to 60,000 | 10.8 | 2.5 | 1.6 |

   `VELA_JIT=always` compiles every loop at once and leaves it every few rounds, for tests; `0` and `ahead` are the others. `tests/fixtures/jit_loops.cjs` makes random loops over values at the edges, checked against Node.
3. **Array elements and properties in loops. Done 2026-12-31:**
   - Elements read and written, one more at the end where there is room, `length`, `for...of` over an array, and an object's own properties. A property goes by the site's inline cache as it is when the code runs, so code made ahead of time needs to know no structure. Holes, frozen and sparse arrays, inherited properties, accessors and another structure are left to the interpreter.
   - What comes from the heap is taken to be of the kind that is there when the loop is compiled, and checked.
   - A *web* (`vela-jit/src/webs.rs`), not a slot, has a kind: the bytecode puts unrelated values in one slot. Sums that only bitwise operators read are done in 64 bits, where they are exact: a string hash went from 42 to 5.3 ms, Node 20.

   ms, fastest of 5, 1,000,000 rounds unless the name says otherwise (as above):

   | | Interpreter | With code | Node |
   |---|---|---|---|
   | `s += a[i]`, whole numbers | 10.1 | 2.1 | 0.4 |
   | `for (x of a) s += x` | 5.0 | 1.1 | 4.0 |
   | sieve to 200,000 | 4.0 | 1.1 | 1.1 |
   | `p.x + p.y` of 100,000 objects, 10 times | 14.4 | 3.0 | 0.7 |
   | `o.n += o.m` | 12.8 | 3.8 | 1.3 |
   | matrices, 100 by 100 | 13.2 | 4.3 | 1.0 |
   | insertion sort of 2,000 | 9.0 | 1.8 | 0.5 |

   - *What it does not have:* calls, writing text, new objects. A loop with one of these on every way round stays in the interpreter.
4. **Whole functions, and calls between them. Done 2027-01-01:**
   - *Finding them costs nothing either.* Where a run takes new steps (each 8,192 with a compiler), the function there and four that called it are counted. One seen twice is compiled, and so is one that compiled code calls often and finds without code.
   - *Beside the program.* A thread of its own compiles functions (`vela-jit/src/worker.rs`), and they are put in place, many at once, the next time steps are taken.
   - *The frame has every value at all times,* and a call makes the interpreter's own record. So the code can leave before any instruction, and traces, exceptions and collections see what they always did.
   - *Calls are the machine's calls.* When code leaves, all of it on the machine's stack is dropped: a caller is entered again by a table from instruction to code (`Way`) when the interpreter returns to it. Jumping for calls and returns instead, by one shared place, was slower than the interpreter (704 to 612 ms): the processor could not tell where a return goes.
   - *Code is short.* A function has the usual way of each step; the rest is asked of the runtime (`Helpers`) or of a few shared stubs. None of these runs JavaScript or collects.
   - *Leaving is watched.* An instruction that is refused often is left to the interpreter when the code is made again. By rate: one that is refused once in ten times stays.

   ms, fastest of 5 (as above):

   | | Interpreter | With code | Node |
   |---|---|---|---|
   | `fib(27)` | 6.1 | 1.9 | 1.0 |
   | methods, 500,000 rounds | 11.5 | 6.5 | 0.1 |
   | closures called through another, 300,000 | 5.6 | 3.1 | 0.4 |
   | a tree of 32,767 nodes, made and summed | 2.0 | 1.0 | 0.3 |
   | classes with `super` and a getter, 600,000 | 40 | 21 | 2.5 |
   | TypeScript parses 3 MB, the first time | 620 | 525 | 127 |
   | the same, once warm | 601 | 373 | 74 |

   - *More of the language, the same day:* `try`, `for...in`, `for...of` over a `Set` or `Map`, private fields, `in`, `instanceof`, `typeof`, `==`, string `switch`, names nothing declares, and a `length` that is a property. Functions that are generators or `async` are compiled as well.
   - *A call is one shared piece of code* but for the jump itself, which stays where the call is, so that the processor can tell where it returns. Code is a quarter shorter for it.
   - *Going in and out costs about ten of the interpreter's instructions.* So code is entered only where a call, or sixteen steps, follow (`Region::worth`).

   ms, the best of all repeats, all in one sitting (2027-01-01, Node 26.15.1; in a quieter one Babel's parser took 247 and acorn 288 with code):

   | | Interpreter | With code | Node |
   |---|---|---|---|
   | TypeScript parses | 810 | 479 | 121 |
   | acorn | 447 | 361 | 46 |
   | Babel's parser | 360 | 315 | 42 |
   | Prettier | 299 | 212 | 43 |
   | PostCSS | 143 | 118 | 24 |
   | React, to a string | 149 | 127 | 13 |
   | Ajv | 132 | 104 | 15 |
   | Papa Parse | 91 | 95 | 24 |
   | a ray tracer | 244 | 182 | 9 |
   | Richards | 189 | 84 | 6 |

   - *Spread:* the array's elements are put above the frame, and the rest is a call like any other. 200,000 calls `f(...a)`: 3.6 ms in the interpreter, 2.4 with code.
   - *Generators:* a step of `for...of`, or `next()`, calls the code of the generator on the generator's own stack, and `yield` returns from it. Resuming by the interpreter puts that stack in the place of the other, which is most of what it costs; here that is done only when the code has to leave (`Vm::settle`). An `await` does go to the other stack, but on into code there, not by way of the interpreter's loop.

   ms, fastest of 25 (2027-01-01, Node 26.15.1, one sitting). *Before* is code that went in and out at each step:

   | | Interpreter | Before | With code | Node |
   |---|---|---|---|---|
   | `for...of` over a generator, 200,000 steps | 5.8 | 6.1 | 2.9 | 1.4 |
   | the same with arithmetic in it, 100,000 | 5.4 | 10.8 | 3.0 | 2.9 |
   | 30,000 generators of 3 steps | 5.8 | 8.9 | 3.7 | 1.0 |
   | `g.next()`, 200,000 | 8.1 | 14.7 | 4.7 | 1.4 |
   | through a `yield*`, 100,000 | 8.2 | 11.9 | 7.2 | 1.5 |
   | entries of a `Map`, 100,000 | 3.1 | 3.7 | 2.1 | 0.3 |
   | `await` of a number, 100,000 | 2.4 | 2.4 | 2.4 | 1.6 |
   | `await` of an `async` call, 50,000 | 2.9 | 3.9 | 2.5 | 1.0 |

   - *The runtime between two pieces of code:* what code has no way for goes to `Vm::cross`, and on into code from there: a call that takes more than a look, the next element of `forEach` and its kin, a `throw` that something catches. Built-ins, the prelude's natives and the host are called from code, and so are `call`, `apply`, bound functions, and functions with a rest parameter. That is for `native: 'only'` and for Node's library more than for speed: programs leave their code rarely.

   ms, fastest of 20 (2027-01-01, one sitting). *Before* is the code of the step before:

   | | Interpreter | Before | With code | Node |
   |---|---|---|---|---|
   | 60,000 calls, every third throws | 0.9 | 0.7 | 0.6 | 4.1 |
   | 100,000 calls of a bound function | 1.9 | 9.8 | 1.8 | 0.1 |
   | `f.call(o, k)`, 100,000 | 1.7 | 4.6 | 1.9 | 0.3 |
   | `f.apply(null, [k, 1])`, 100,000 | 2.1 | 4.0 | 2.2 | 0.3 |
   | `performance.now()`, 50,000 | 7.7 | 11.5 | 8.8 | 0.9 |
   | `Buffer.from(s).toString('hex')`, 20,000 | 9.5 | 11.1 | 11.4 | 1.4 |
   | `map` of 1,000 elements, 200 times, `x => x * 2` | 1.6 | 1.6 | 1.7 | 0.9 |

   - *Many small things, by what the profile of real programs showed (2027-01-01):* floats are added and compared where they stand, not in a shared stub; `Math.sqrt`, `floor`, `max` and a few more, and `push`, are done in code; `===` of strings, a property at a place that sees several structures, and adding one are in shared stubs, without the runtime. Blocks that are seldom gone to stay where they are, a function returns in one place, and calls share the way out when nothing was entered: a fifth less code.

   ms, the best of two runs, one sitting (2027-01-01, Node 26.15.1). *Before* is the code of the step before:

   | | Before | With code | Node |
   |---|---|---|---|
   | TypeScript parses | 386 | 368 | 83 |
   | acorn | 258 | 244 | 37 |
   | Babel's parser | 264 | 257 | 31 |
   | Prettier | 190 | 172 | 42 |
   | PostCSS | 124 | 111 | 23 |
   | React, to a string | 120 | 109 | 13 |
   | Ajv | 101 | 93 | 14 |
   | Papa Parse | 77 | 73 | 22 |
   | a ray tracer | 183 | 162 | 8 |
   | Richards | 86 | 90 | 6 |

   - *Learned:* what a profile gives to a helper is not what taking it away gains. Comparing strings went from a fifth of Prettier's samples to nearly none, for 2% of its time. Of calls, 89 to 100% are at places that see one function; putting small ones into their callers would gain 24% of Richards, 19% of TypeScript and less of the others, by an estimate. What Node has over this is all of it together: values stay in registers, a type is checked once, calls are gone, and some objects are never made.
   - *What it does not have:* that. Code keeps every value in the frame at all times, and no function is put into another.
   - *A second compiler for the functions called most* (`vela-jit/src/tight.rs`, `vela-vm/src/tier/examples.rs`): calls go to code that keeps values in registers, and takes the kinds and structures it saw for granted. Where one does not hold it leaves to the interpreter and is made again with fewer guesses. Only functions met very often get it, the more often the longer they are, and only where what is known (numbers, places of fields, calls done where they stand) outweighs the calls that stay: each of those costs more than in the first code. With a plain limit of three such calls, TypeScript got slower with every round (380 to 490 ms over 20), as ever more small functions got code that gained nothing; weighed, it stays at 350. A function of up to 40 steps (no loop, calls only to such) is done where it is called, three deep. Until it has written something, the caller leaves before the call, which then happens as any does; after that it leaves inside, with the frame records a call would have made. `Math` is done in registers.
   - *What that gained. Done 2027-01-02:* most calls in TypeScript (116 million of a run) were to functions that use variables around them, which could not be put in others at first. Now they can, and it gains 2 to 3%: calls are not what TypeScript spends its time on. Three quarters of it is inside compiled code.
   - *Text and `DataView`:* code reads a unit of a string, its length and the numbers of a `DataView` itself (3 to 6 ns, before 15 to 40; Node 1 to 2). Acorn and Babel, which read their input so, take 10 and 7% less; TypeScript's reads had been through a short way already.
   - *Objects:* the heap keeps a stack of free objects with room for four properties, which code takes from and fills in; a dead one goes back there as it is. Code does not touch the lists of the allocator. A small class went from 13.6 to 8.4 ns, `{}` from 7.1 to 5.2 (Node under 1), the ray tracer 15% less. Collecting less often gained nothing.
   - *Comparing and testing:* `typeof` tests, `==` of short strings and the truth of most values are in code; methods that only store, and `for...of` over a string, no longer leave it, which had kept the callers of such methods in the interpreter (a tenth of Babel's and PostCSS's time). The stack of the RegExp matcher starts with room, so most matches allocate once less. Ajv went from 87 to 64 ms (Node 14), PostCSS from 107 to 102.
   - *`Math` and bigints:* code calls the function that computes, with numbers in registers: 6 to 9 ns instead of 11 to 13 (Node 3 to 6). Bigints of up to 128 bits are found by a table of indices: FNV-1a over 64 bits went from 192 to 104 ns for each byte (Node 2, which keeps them in registers).
   - *What did not pay:* the second compiler for more functions, or for longer ones (TypeScript got slower with it for all, and is 3% slower without it); collecting less often; copying captured variables two at a time. In compiled code of TypeScript, Babel and Prettier no single thing stands out: loads of the heap and of caches, addresses, saved registers, checks and the frame take a tenth to a third each, arithmetic under 1%. Entering functions is a quarter of TypeScript's time. 45% of its loads of captured variables are of ones never written, but 99% of its calls through them, so calls straight to those are what is left to try there.
   - *How a wrong result got past the tests:* compiling goes on beside the program, so each run has other code. One write in a merged function went to the wrong property, in half the runs of TypeScript, and a script that timed it showed nothing for a run that failed. Real programs are now run many times, and compared with Node's results, before a change counts.
   - *Direct calls. Done 2027-01-02:* a call that stays one goes to the code of the function that was seen there, after one comparison. `fib(30)` 8.4 to about 6 ms. The captured cells are an index and the code is looked up at each call, so a collection or new code changes nothing. TypeScript did not gain: of the time in its compiled code 47% is the call itself (record and arguments 17%, entry 8%, saved registers 14%, checks and steps 7%), spread over 416 functions, and looking the callee up is the least of it. *Tried for a cheaper call, and did not pay:* code that saves no registers (Cranelift needs a change for it; 10 to 24% slower, as callers then spill all that lives), a way in that skips the entry's checks, the record in wider stores, and the three limits in one comparison. So calls have to go, not get cheaper.
   - *Loops over typed arrays in the second compiler's code. Done 2027-01-02:* such a loop left for good when its first 8,192 steps were used up. It takes new steps where it is now, elements and lengths are read in place, and ranges of whole numbers show which steps need no check for overflow or `-0`. Best ms on `master`, now and in Node: CRC 67, 17.6, 17.5; multiplying matrices 22.9, 10.4, 6.2; grey of a picture 3.1, 1.2, 0.53; sum of products 3.6, 2.6, 1.4. Richards 57 to 42 (Node 6), with both changes; the other real programs are level. A function that is called once has none of this yet. *Did not pay:* one check of the index before a loop, at most 15% for a loop that is there twice.
   - *Functions in the place of their calls that still make calls. Done 2027-01-02:* a function that calls was never put where it is called, and most do. Now its own calls stay, and only they write the records of the functions around them, once for all calls from there; where the code leaves, and before such a call, the frames get what is read later and no more. No other step needs a record, as what it asks of the runtime neither runs JavaScript nor collects. Best ms, warm, before, now and in Node: TypeScript 363, 346, 90; acorn 200, 190, 34; Babel 184, 174, 31; Prettier, PostCSS, React and Ajv are level, and Ray trace and Richards within 3%. In TypeScript 84 million calls are done in place where it was 56, of 191; the rest is mostly called from code that the second compiler does not make or makes late. Its code there is three times as much (0.46 to 1.46 MB) and takes 440 ms beside the program, which had been 140: 3% more processor time. *Did not pay:* functions of up to 80 steps, 480 steps in one function, a fourth level, asking for code again sooner after a wrong guess, and weighing calls that stay as a gain.
   - *How a wrong name got past the tests:* a stack trace finds what a method was called on in its caller's frame, after the call. A slot that the program does not read any more may still be read by that.
5. **All of a program ahead of time. Begun 2027-01-01:**
   - Functions of the archive are in place from the first run of each, also those of files that `require` loads. What differs each time a program is loaded (strings, numbers of functions, tables) is not in the code: it gets them when it runs.
   - An archive finds a function by 16 bytes of hash. TypeScript is 14,459 functions and loops in 72 MB, 5 KB each. It starts no sooner than one without, by more than the noise; its first parse is 6 to 28% shorter, later ones are about the same.
   - `Program::left_out` counts the instructions of each function that always leave. Next: that down to none, and shorter code.

---

## What does not transfer, and why

| Technique | Why it doesn't fit Vela |
|---|---|
| Sound static types with no runtime checks | JavaScript values can be anything at runtime. Vela can only prove types locally, and must guard the rest. |
| Reference counting with no cycle collector | Works only for immutable data. JavaScript objects can form cycles. |
| Native code generation with LLVM | Too slow to compile for a runtime tier, and too large a dependency for an embeddable VM. Run-time compilation goes through Cranelift instead (§13), and the interpreter stays the tier every program starts in. |
| Unsafe removal of checks for speed | Vela's goal is a fully safe Rust VM (§8). |

## Roadmap, in order

| # | Change | Section | Expected effect | Size |
|---|---|---|---|---|
| 1 | **Done 2026-12-12.** Append in place (Go-style blocks), plus a `str_build` workload and an integer formatting fast path | §5 | `s = s + x` from O(n) to O(1) amortized; faster `str_concat` | small |
| 2 | Unguarded entry for callers with proven argument types | §2 | `fib_rec` guards 1 → 0 per call | small |
| 3 | Return-type inference with guarded call results | §1 | `fib_rec` and `ts_calls_js` addition becomes typed | medium |
| 4 | Direct calls through `const` closures | §6 | `closure_call` approaches a plain `Call` | medium |
| 5 | Per-site profile and a feedback-guided recompile | §7 | measures annotations against inference plus feedback | medium |
| 6 | **Done 2026-12-12.** Heap limit and a mark-sweep collector with a pacer | §9 | bounded memory for long calls | medium |
| 7 | Inline small strings | §3 | fewer arena writes for short strings | large |
| 8 | Cached verified bytecode | §10 | faster startup | medium |
| 9 | **Done 2026-12-11.** Tail-call threaded handlers (nightly feature, on by default), `match` loop kept as the reference | §12 | measured 1.1–1.55× over the `match` loop | large |
| 10 | 8-byte instructions: `u16` slots, constant pool | §12 | cache footprint; wasmi's sweet spot | medium |
| 11 | Tiered JIT: hotness counters, Cranelift baseline tier, OSR at backward jumps, exits as handbacks, differential tests | §13 | removes dispatch in hot code; large gains in typed code | large |

## Sources

- **Roc:** [fast](https://www.roc-lang.org/fast), [friendly](https://www.roc-lang.org/friendly), [functional](https://www.roc-lang.org/functional), [Feldman, "How Our Rust-to-Zig Rewrite is Going"](https://rtfeldman.com/rust-to-zig), [Perceus](https://microsoft.com/en-us/research/uploads/prod/2020/11/perceus-tr-v4.pdf), [Reference Counting with Reuse in Roc (Utrecht)](https://studenttheses.uu.nl/handle/20.500.12932/44634).
- **Go:** [GC guide](https://go.dev/doc/gc-guide), [Green Tea GC](https://go.dev/blog/greenteagc), [Go 1.26 notes](https://go.dev/doc/go1.26), [Go 1.17 notes](https://go.dev/doc/go1.17), [PGO](https://go.dev/blog/pgo-preview), [PGO devirtualization issue](https://github.com/golang/go/issues/62463), [Uber on PGO](https://www.uber.com/us/en/blog/automating-efficiency-of-go-programs-with-pgo), [Swiss Tables](https://go.dev/blog/swisstable), [Datadog on Swiss Tables](https://www.datadoghq.com/blog/engineering/go-swiss-tables), [Go FAQ](https://stuff.mit.edu/afs/sipb/project/golang/arch/go1.2.1-linux-amd64/doc/go_faq.html), [Pike on compile speed](https://groups.google.com/g/golang-dev/c/iDn0FORlAow/m/Qq0wWqFMFwAJ).
- **Interpreters:** [Huffman-compressed bytecode](https://www.researchgate.net/publication/2910081_Generation_of_Fast_Interpreters_for_Huffman_Compressed_Bytecode), [When are Bytecodes Faster than Direct Execution?](https://www.researchgate.net/publication/2749121_When_are_Bytecodes_Faster_than_Direct_Execution), [wasmi changelog](https://www.github.com/wasmi-labs/wasmi/blob/master/CHANGELOG.md), [wasmi v0.32](https://wasmi-labs.github.io/blog/posts/wasmi-v0.32), [Virtual Machine Showdown](https://mural.maynoothuniversity.ie/10185/1/KC-Virtual-2008.pdf), [In-place Wasm interpreter](https://arxiv.org/abs/2205.01183), [Deegen](https://arxiv.org/abs/2411.11469), [Context threading](https://cdp-workshop.github.io/CDP/previous/CDP05/slides/CDP05-berndl.pdf), [Zaleski thesis](https://www.eecg.utoronto.ca/~stumm/Theses/Zaleski-PhD08.pdf), [Don't Trust Folklore](https://researchr.org/publication/RohouSS15), [Zheng and Sasaki, indirect branch prediction co-design](https://arxiv.org/abs/2609.34263), [CPython tail-call correction](https://fidget-spinner.github.io/posts/apology-tail-call.html), [Elhage on CPython tail calls](https://blog.nelhage.com/post/cpython-tail-call/).
- **Tiering and JITs:** [V8 Sparkplug](https://v8.dev/blog/sparkplug), [V8 Maglev](https://v8.dev/blog/maglev), [V8 jitless](https://v8.dev/blog/jitless), [running LuaJIT](https://luajit.org/running.html), [Cranelift](https://cranelift.dev), [Apple: porting JIT compilers to Apple silicon](https://developer.apple.com/documentation/apple-silicon/porting-just-in-time-compilers-to-apple-silicon).
- **Swift:** [Optimization tips](https://github.com/swiftlang/swift/blob/main/docs/OptimizationTips.rst), [Implementing Swift Generics](https://llvm.org/devmtg/2017-10/slides/Pestov-McCall-ImplementingGenerics.pdf), [generics runtime representation](https://sources.debian.org/src/swiftlang/6.0.3-2/swift/docs/Generics/chapters/runtime-representation.tex), [swift_getGenericMetadata cost](https://forums.swift.org/t/what-is-swift-getgenericmetadata/27946), [UTF-8 String](https://swift.org/blog/utf8-string/), [String's ABI and UTF-8](https://forums.swift.org/t/string-s-abi-and-utf-8/17676), [WWDC25 session 312](https://developer.apple.com/videos/play/wwdc2025/312/), [InlineArray](https://developer.apple.com/documentation/swift/inlinearray), [~Copyable discussion](https://forums.swift.org/t/what-is-copyable-for/84437/20).
