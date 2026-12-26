//! The promise core (docs/async.md step 2): each promise's state and reactions, and the
//! microtask queue, in the VM. `builtins/promise.ts` keeps the API and every path that
//! runs JavaScript (handlers, getters, subclasses' capabilities); these natives do the
//! steps between, which the specification leaves unobservable, without running any.
//!
//! A promise is an ordinary object whose `ObjectRec::promise` names its record here.
//! Natives never call JavaScript: where a step would, they return a code and the
//! prelude does it.

use super::direct::Direct;
use super::{ARRAY_PROTO, ClosureRec, Heap, Kind, NO_OBJECT, NO_SHAPE, NO_TASK, SETTLED_ENTRIES};
use crate::task::TaskState;
use crate::{Fault, Report, RunError};
use crate::shape::{self, NO_PROTO};
use crate::value::{PROTOTYPE, Pool, V, Val};
use std::collections::{HashMap, VecDeque};
use vela_ir::AsyncOp;

const PENDING: u8 = 0;
const FULFILLED: u8 = 1;
const REJECTED: u8 = 2;

/// What `nextJob` asks the prelude to do (see `runMicrotasks` in promise.ts).
const JOB_NONE: f64 = 0.0;
/// Call handler `slots[0]` with `slots[1]`; pass the outcome to the next `nextJob`.
const JOB_HANDLER: f64 = 1.0;
/// Call `slots[0]` (`queueMicrotask`).
const JOB_CALLBACK: f64 = 2.0;
/// NewPromiseResolveThenableJob(`slots[0]`, `slots[1]`, `slots[2]`).
const JOB_THENABLE: f64 = 3.0;
/// Resolve promise `slots[0]` with `slots[1]` the generic way.
const JOB_RESOLVE: f64 = 4.0;
/// Call capability function `slots[0]` with `slots[1]`.
const JOB_CAPABILITY: f64 = 5.0;
/// Resume the async function suspended on task owner `slots[0]` with `slots[1]`, in mode
/// `slots[2]` (`RESUME_FULFILLED` or `RESUME_REJECTED`).
const JOB_RESUME: f64 = 6.0;
/// Resume the async generator `slots[0]` without the async function's promise hooks.
const JOB_RESUME_GENERATOR: f64 = 7.0;
/// Call `finally` handler `slots[0]()` with no arguments; pass the outcome to `nextJob`.
const JOB_FINALLY: f64 = 8.0;
/// Finish a `finally` reaction whose result needs JavaScript (`slots`: `[result, value, rejected]`).
const JOB_FINALLY_REST: f64 = 9.0;

/// The resume modes of an async function's task (`__vela_resume`): a generator's are 0
/// to 2, so neither can resume the other's.
pub(crate) const RESUME_FULFILLED: f64 = 3.0;
pub(crate) const RESUME_REJECTED: f64 = 4.0;

/// What a reaction does.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ReactionKind {
    /// Calls a handler, or passes the outcome on without one.
    Handlers,
    /// `then`'s under promise hooks (the prelude's `thenInto`): the handlers settle
    /// `derived` themselves, which is kept for stack traces.
    Settled,
    /// An `await`'s: `derived` is the task owner (the async function's promise) to resume.
    Resume,
    /// An element's of `Promise.all`, `allSettled` or `race` (see `Heap::combine`):
    /// `derived` is the combination's promise, `on_fulfilled` its array of values and
    /// `resolve` the element's index.
    All,
    AllSettled,
    Race,
    /// `Promise.prototype.finally`: `on_fulfilled` is `onFinally`; while it runs, `resolve`
    /// holds the settled argument and `reject` whether the promise rejected.
    Finally,
    /// `finally`'s internal thunk settling `derived` (`p3`), with the original argument in
    /// `resolve` and rejected flag in `reject`.
    FinallyThunk,
}

/// A PromiseReaction: what settles once its promise does. `derived` is the promise
/// `then` made when it made it itself, else `resolve` and `reject` are the
/// capability's functions (or both `undefined`: nothing to settle). A handler that is
/// not callable is `undefined`.
#[derive(Clone, Copy)]
pub(crate) struct Reaction {
    derived: Val,
    resolve: Val,
    reject: Val,
    on_fulfilled: Val,
    on_rejected: Val,
    async_ctx: Val,
    kind: ReactionKind,
}

impl Reaction {
    /// An `await`'s reaction, which resumes the task `owner` owns.
    fn resume(owner: Val) -> Reaction {
        Reaction {
            kind: ReactionKind::Resume,
            ..Reaction::forward(owner)
        }
    }

    /// A reaction that passes the outcome on to `promise`, as the resolving functions would.
    fn forward(promise: Val) -> Reaction {
        Reaction {
            derived: promise,
            resolve: Val::UNDEFINED,
            reject: Val::UNDEFINED,
            on_fulfilled: Val::UNDEFINED,
            on_rejected: Val::UNDEFINED,
            async_ctx: Val::UNDEFINED,
            kind: ReactionKind::Handlers,
        }
    }

    fn values(&self) -> [Val; 6] {
        [
            self.derived,
            self.resolve,
            self.reject,
            self.on_fulfilled,
            self.on_rejected,
            self.async_ctx,
        ]
    }
}

/// A promise's state, result, and the reactions waiting on it (the first inline: most
/// promises get one).
pub(crate) struct PromiseRec {
    state: u8,
    /// PromiseIsHandled.
    handled: bool,
    result: Val,
    first: Option<Reaction>,
    rest: Vec<Reaction>,
    /// A combination's (`Heap::combine`): the elements it waits for, 0 once resolved.
    remaining: u32,
    /// Promise hooks: [`TRACKED`] and [`TOLD`].
    hooks: u8,
}

/// The `init` hook saw the promise, so `resolve` is told when the VM settles it.
const TRACKED: u8 = 1;
/// The `resolve` hook was told.
const TOLD: u8 = 2;

impl PromiseRec {
    fn pending() -> PromiseRec {
        PromiseRec {
            state: PENDING,
            handled: false,
            result: Val::UNDEFINED,
            first: None,
            rest: Vec::new(),
            remaining: 0,
            hooks: 0,
        }
    }
}

/// A step of an async stack trace (`Heap::async_trace_step`).
pub(crate) enum AsyncStep {
    /// A suspended async function's `await`, its task, where it continues (`pc`), and the
    /// promise to go on from, if any.
    Await { task: u32, pc: u32, next: Option<Val> },
    /// An async function awaiting while it runs (no frame: it is on the stack).
    Executing { next: Val },
    /// `Promise.all` (0), `allSettled` (1) or `any` (2), at an index.
    Combination { which: u8, index: u32, next: Val },
    /// A reaction that passes the outcome on.
    Forward { next: Val },
}

#[derive(Clone, Copy)]
pub(crate) enum Job {
    /// NewPromiseReactionJob.
    Reaction {
        reaction: Reaction,
        argument: Val,
        rejected: bool,
    },
    /// NewPromiseResolveThenableJob.
    Thenable {
        promise: Val,
        thenable: Val,
        then: Val,
        async_ctx: Val,
    },
    /// `queueMicrotask(f)`.
    Callback { f: Val, async_ctx: Val },
}

impl Job {
    fn values(&self, out: &mut Vec<Val>) {
        match *self {
            Job::Reaction {
                reaction, argument, ..
            } => {
                out.extend(reaction.values());
                out.push(argument);
            }
            Job::Thenable {
                promise,
                thenable,
                then,
                async_ctx,
            } => out.extend([promise, thenable, then, async_ctx]),
            Job::Callback { f, async_ctx } => out.extend([f, async_ctx]),
        }
    }
}

/// What [Promises::enter] set aside.
struct Outer {
    /// The microtask queue, when what runs inside has its own.
    jobs: Option<VecDeque<Job>>,
    current: Option<Reaction>,
    resumed: Val,
    async_ctx: Val,
}

/// Cached shapes and slot offsets of `Promise.prototype` and `Promise` (see
/// `Heap::promise_guard_holds`).
#[derive(Clone, Copy)]
struct PromiseGuard {
    proto: u32,
    proto_shape: u32,
    ctor_slot: u32,
    then_slot: u32,
    class: u32,
    class_shape: u32,
    resolve_slot: u32,
    species_slot: u32,
}

/// Every promise record, the microtask queue, and what the prelude registered.
pub(crate) struct Promises {
    items: Vec<PromiseRec>,
    free: Vec<u32>,
    jobs: VecDeque<Job>,
    /// Promises rejected while nothing handled them, checked once the queues are empty.
    rejected: Vec<Val>,
    /// Promises settled since the prelude last asked, in order, while its `resolve` hook
    /// is on (`noteHooks`); `None` while it is off.
    settled: Option<VecDeque<Val>>,
    /// Whether any of the prelude's promise hooks is on: it then takes every step itself.
    hooked: bool,
    /// What scripts run inside others ([Promises::enter]) set aside, innermost last.
    outer: Vec<Outer>,
    /// The reaction whose handler the prelude is running.
    current: Option<Reaction>,
    /// The owner of the task the job running now resumed (an async function's promise or
    /// an async generator), else `UNDEFINED`: where async stack traces start.
    resumed: Val,
    /// The element functions of `Promise.all`, `allSettled` and `any`, by closure: the
    /// combination's promise, which (0 `all`, 1 `allSettled`, 2 `any`) and the index,
    /// for async stack traces (`at async Promise.all (index 0)`).
    combinations: HashMap<u32, (Val, u8, u32)>,
    /// `Promise`, `Promise.prototype` and the original `then`.
    class: Val,
    proto: Val,
    then: Val,
    /// `Promise`'s original `get [Symbol.species]`, and `Array` with its own.
    species_getter: Val,
    array_class: Val,
    array_species_getter: Val,
    /// `Promise.resolve` as the prelude defines it, and its atom.
    resolve: Val,
    resolve_atom: u32,
    /// `resolvingFunctions`'s two arrows, registered via `setDirect`.
    resolve_fn: u32,
    reject_fn: u32,
    /// The atoms of `then`, `constructor` and `Symbol.species`.
    then_atom: u32,
    constructor_atom: u32,
    species_atom: u32,
    /// Remembered shapes and slots of `Promise.prototype` and `Promise`.
    guard: Option<PromiseGuard>,
    /// The promises a host's async functions returned and has not settled, by slot
    /// (`UNDEFINED` when free), and the free slots.
    host: Vec<Val>,
    host_free: Vec<u32>,
    /// The export each slot's promise is of.
    host_exports: Vec<u32>,
    /// What a run's entry returned, kept for after its event loop.
    held: Val,
    /// The last value a throw left uncaught, for the host's loop to hand to Node's
    /// 'uncaughtException' (see `Vm::call_with_uncaught`).
    uncaught: Val,
    /// The `stack` of an uncaught throw nothing handled, read for the host to print.
    uncaught_report: Option<Report>,
    /// The host's rooted values (`api::Root`), by slot (`UNDEFINED` when free).
    handles: Vec<Val>,
    handle_free: Vec<u32>,
    /// Current `AsyncLocalStorage` context map, propagated across promise reactions and microtasks.
    pub(crate) async_ctx: Val,
}

impl Default for Promises {
    fn default() -> Self {
        Promises {
            items: Vec::new(),
            free: Vec::new(),
            jobs: VecDeque::new(),
            rejected: Vec::new(),
            settled: None,
            hooked: false,
            outer: Vec::new(),
            current: None,
            resumed: Val::UNDEFINED,
            combinations: HashMap::new(),
            class: Val::UNDEFINED,
            proto: Val::UNDEFINED,
            then: Val::UNDEFINED,
            species_getter: Val::UNDEFINED,
            array_class: Val::UNDEFINED,
            array_species_getter: Val::UNDEFINED,
            resolve: Val::UNDEFINED,
            resolve_atom: u32::MAX,
            resolve_fn: u32::MAX,
            reject_fn: u32::MAX,
            then_atom: u32::MAX,
            constructor_atom: u32::MAX,
            species_atom: u32::MAX,
            guard: None,
            host: Vec::new(),
            host_free: Vec::new(),
            host_exports: Vec::new(),
            held: Val::UNDEFINED,
            uncaught: Val::UNDEFINED,
            uncaught_report: None,
            handles: Vec::new(),
            handle_free: Vec::new(),
            async_ctx: Val::UNDEFINED,
        }
    }
}

impl Promises {
    pub(super) fn note_resolving(&mut self, func: u32, rejected: bool) {
        if rejected {
            self.reject_fn = func;
        } else {
            self.resolve_fn = func;
        }
    }

    /// `(constructor_atom, species_atom)` once `arraySetup` has run.
    pub(super) fn species_atoms(&self) -> Option<(u32, u32)> {
        (self.array_class != Val::UNDEFINED).then_some((self.constructor_atom, self.species_atom))
    }

    pub(crate) fn clear(&mut self) {
        *self = Promises {
            items: std::mem::take(&mut self.items),
            free: std::mem::take(&mut self.free),
            jobs: std::mem::take(&mut self.jobs),
            rejected: std::mem::take(&mut self.rejected),
            host: std::mem::take(&mut self.host),
            host_free: std::mem::take(&mut self.host_free),
            handles: std::mem::take(&mut self.handles),
            handle_free: std::mem::take(&mut self.handle_free),
            ..Promises::default()
        };
        self.handles.clear();
        self.handle_free.clear();
        self.items.clear();
        self.free.clear();
        self.jobs.clear();
        self.rejected.clear();
        self.host.clear();
        self.host_free.clear();
    }

    /// A script starts that may be stopped midway, with a microtask queue of its own if
    /// `own_jobs`: [Promises::leave] follows.
    pub(crate) fn enter(&mut self, own_jobs: bool) {
        self.outer.push(Outer {
            jobs: own_jobs.then(|| std::mem::take(&mut self.jobs)),
            current: self.current,
            resumed: self.resumed,
            async_ctx: self.async_ctx,
        });
        if own_jobs {
            self.current = None;
        }
    }

    /// It ended, or was `stopped`. What is left in a queue of its own never runs.
    pub(crate) fn leave(&mut self, stopped: bool) {
        let Some(outer) = self.outer.pop() else {
            return;
        };
        if let Some(jobs) = outer.jobs {
            self.jobs = jobs;
        }
        self.current = outer.current;
        self.resumed = outer.resumed;
        if stopped {
            self.async_ctx = outer.async_ctx;
        }
    }

    /// Forgets the element functions the collector freed (`live` says which survive).
    pub(crate) fn combinations_retain(&mut self, live: impl Fn(u32) -> bool) {
        self.combinations.retain(|&closure, _| live(closure));
    }

    /// The collector's roots: the queue, the running reaction, the unhandled rejections and
    /// the registered values.
    pub(crate) fn roots(&self, out: &mut Vec<Val>) {
        for job in &self.jobs {
            job.values(out);
        }
        if let Some(reaction) = self.current {
            out.extend(reaction.values());
        }
        out.push(self.resumed);
        out.extend(self.combinations.values().map(|&(promise, _, _)| promise));
        out.extend_from_slice(&self.rejected);
        out.extend(self.settled.iter().flatten());
        for outer in &self.outer {
            for job in outer.jobs.iter().flatten() {
                job.values(out);
            }
            if let Some(reaction) = outer.current {
                out.extend(reaction.values());
            }
            out.extend([outer.resumed, outer.async_ctx]);
        }
        out.extend([self.class, self.proto, self.then, self.resolve, self.species_getter, self.array_class, self.array_species_getter, self.held, self.uncaught, self.async_ctx]);
        out.extend(self.host.iter().copied().filter(|value| *value != Val::UNDEFINED));
        out.extend(self.handles.iter().copied().filter(|value| *value != Val::UNDEFINED));
    }

    /// What record `index` keeps alive.
    pub(crate) fn trace(&self, index: u32, out: &mut Vec<Val>) {
        let Some(rec) = self.items.get(index as usize) else {
            return;
        };
        out.push(rec.result);
        if let Some(first) = rec.first {
            out.extend(first.values());
        }
        for reaction in &rec.rest {
            out.extend(reaction.values());
        }
    }

    /// Its object is gone.
    pub(crate) fn release(&mut self, index: u32) {
        if let Some(rec) = self.items.get_mut(index as usize) {
            rec.first = None;
            rec.rest = Vec::new();
            rec.result = Val::UNDEFINED;
            self.free.push(index);
        }
    }

    pub(crate) fn bytes(&self) -> usize {
        self.items.capacity() * size_of::<PromiseRec>()
            + self
                .items
                .iter()
                .map(|rec| rec.rest.capacity() * size_of::<Reaction>())
                .sum::<usize>()
            + self.jobs.capacity() * size_of::<Job>()
            + (self.host.capacity() + self.handles.capacity()) * size_of::<Val>()
    }

    fn alloc(&mut self) -> u32 {
        match self.free.pop() {
            Some(index) => {
                self.items[index as usize] = PromiseRec::pending();
                index
            }
            None => {
                self.items.push(PromiseRec::pending());
                (self.items.len() - 1) as u32
            }
        }
    }
}

impl Heap {
    /// `arraySetup(Array, speciesGetter, Symbol.species)`: what
    /// [`Heap::plain_array_species`] compares against.
    pub(crate) fn array_setup(
        &mut self,
        pool: Pool<'_>,
        class: Val,
        getter: Val,
        species: Val,
    ) -> Result<(), RunError> {
        let constructor: Vec<u16> = "constructor".encode_utf16().collect();
        let species = self.key(pool, species)?;
        let p = &mut self.promises;
        p.array_class = class;
        p.array_species_getter = getter;
        p.constructor_atom = self.atoms.intern(pool, &constructor);
        p.species_atom = species;
        Ok(())
    }

    /// Whether ArraySpeciesCreate makes a plain array for `array` without running
    /// anything. An array with properties of its own is left to the prelude.
    pub(crate) fn plain_array_species(&mut self, array: Val) -> bool {
        let class = self.promises.array_class;
        // The prelude's own arrays, before `arraySetup`.
        class == Val::UNDEFINED || self.plain_species(array, class, self.promises.array_species_getter)
    }

    /// `promiseSetup(Promise, then, speciesGetter)`: what the fast paths compare
    /// against, with the atoms `arraySetup` gave.
    pub(crate) fn promise_setup(
        &mut self,
        pool: Pool<'_>,
        class: Val,
        then: Val,
        getter: Val,
    ) -> Result<(), RunError> {
        let proto = self.get(pool, class, PROTOTYPE)?;
        let then_name: Vec<u16> = "then".encode_utf16().collect();
        let resolve_name: Vec<u16> = "resolve".encode_utf16().collect();
        let resolve_atom = self.atoms.intern(pool, &resolve_name);
        let resolve = self.get(pool, class, resolve_atom)?;
        let p = &mut self.promises;
        p.class = class;
        p.proto = proto;
        p.then = then;
        p.species_getter = getter;
        p.guard = None;
        p.resolve = resolve;
        p.resolve_atom = resolve_atom;
        p.then_atom = self.atoms.intern(pool, &then_name);
        Ok(())
    }

    /// The record of promise `value`.
    #[inline]
    fn promise_index(&self, value: Val) -> Option<u32> {
        let V::Object(index) = value.unpack() else {
            return None;
        };
        self.links.get(self.objects.items.get(index as usize)?, Kind::Promise)
    }

    /// IsPromise.
    pub(crate) fn is_promise(&self, value: Val) -> bool {
        self.promise_index(value).is_some()
    }

    /// `promiseInit(object)`: gives `object` a pending promise's state.
    pub(crate) fn promise_init(&mut self, object: Val) -> Result<(), RunError> {
        let V::Object(index) = object.unpack() else {
            return Err(RunError::Fault(Fault::PromiseNeedsObject));
        };
        if self
            .objects
            .get(index)
            .is_none_or(|rec| rec.is_promise())
        {
            return Err(RunError::Fault(Fault::AlreadyPromise));
        }
        let record = self.promises.alloc();
        self.links.set(&mut self.objects.items[index as usize], Kind::Promise, record);
        self.allocated += size_of::<PromiseRec>();
        Ok(())
    }

    /// A new pending `Promise`, made as `new Promise` would make it, without an executor.
    pub(crate) fn new_promise(&mut self) -> Result<Val, RunError> {
        let promise = self.new_object_proto(self.promises.proto)?;
        self.promise_init(promise)?;
        Ok(promise)
    }

    /// A promise for a host's async function and its slot, which keeps it alive until
    /// `release_host_promise`. `export` is that function.
    pub(crate) fn new_host_promise(&mut self, export: u32) -> Result<(Val, u32), RunError> {
        if self.promises.proto == Val::UNDEFINED {
            return Err(RunError::Fault(Fault::HostNeedsPromises));
        }
        let promise = self.new_promise()?;
        let slot = match self.promises.host_free.pop() {
            Some(slot) => {
                self.promises.host[slot as usize] = promise;
                self.promises.host_exports[slot as usize] = export;
                slot
            }
            None => {
                self.promises.host.push(promise);
                self.promises.host_exports.push(export);
                self.promises.host.len() as u32 - 1
            }
        };
        Ok((promise, slot))
    }

    pub(crate) fn host_promise(&self, slot: u32) -> Val {
        self.promises.host[slot as usize]
    }

    pub(crate) fn release_host_promise(&mut self, slot: u32) {
        self.promises.host[slot as usize] = Val::UNDEFINED;
        self.promises.host_free.push(slot);
    }

    /// The exports whose promises are not settled.
    pub(crate) fn host_calls(&self) -> impl Iterator<Item = u32> {
        let slots = self.promises.host.iter().zip(&self.promises.host_exports);
        slots.filter(|(promise, _)| **promise != Val::UNDEFINED).map(|(_, export)| *export)
    }

    pub(crate) fn pending_host_promises(&self) -> usize {
        self.promises.host.len() - self.promises.host_free.len()
    }

    /// Roots `value` in a slot of the host's handle table.
    pub(crate) fn root(&mut self, value: Val) -> u32 {
        match self.promises.handle_free.pop() {
            Some(slot) => {
                self.promises.handles[slot as usize] = value;
                slot
            }
            None => {
                self.promises.handles.push(value);
                self.promises.handles.len() as u32 - 1
            }
        }
    }

    pub(crate) fn rooted(&self, slot: u32) -> Val {
        self.promises.handles.get(slot as usize).copied().unwrap_or(Val::UNDEFINED)
    }

    pub(crate) fn unroot(&mut self, slot: u32) {
        if let Some(value) = self.promises.handles.get_mut(slot as usize)
            && *value != Val::UNDEFINED
        {
            *value = Val::UNDEFINED;
            self.promises.handle_free.push(slot);
        }
    }

    pub(crate) fn set_held(&mut self, value: Val) {
        self.promises.held = value;
    }

    pub(crate) fn held(&self) -> Val {
        self.promises.held
    }

    pub(crate) fn set_uncaught(&mut self, value: Val) {
        self.promises.uncaught = value;
    }

    pub(crate) fn note_uncaught_report(&mut self, report: Option<Report>) {
        self.promises.uncaught_report = report;
    }

    pub(crate) fn take_uncaught_report(&mut self) -> Option<Report> {
        self.promises.uncaught_report.take()
    }

    /// The value the last uncaught throw left, once.
    pub(crate) fn take_uncaught(&mut self) -> Val {
        std::mem::replace(&mut self.promises.uncaught, Val::UNDEFINED)
    }

    /// `traceCombination(element, promise, which, index)`: `element` is the element
    /// function at `index` of the combination whose promise is `promise`.
    pub(crate) fn trace_combination(&mut self, element: Val, promise: Val, which: Val, index: Val) -> Val {
        if let V::Closure(closure) = element.unpack() {
            let which = which.as_num().unwrap_or(0.0) as u8;
            let index = index.as_num().unwrap_or(0.0) as u32;
            self.promises.combinations.insert(closure, (promise, which, index));
        }
        Val::UNDEFINED
    }

    /// Where an async stack trace starts: the promise of the async function the running
    /// job resumed (an async generator's: its current request's), or the promise the
    /// running reaction's handler settles (V8's CaptureAsyncStackTrace).
    pub(crate) fn async_trace_start(&mut self, pool: Pool<'_>) -> Option<Val> {
        let owner = self.promises.resumed;
        if owner != Val::UNDEFINED {
            let task = self.task_of(owner);
            if !self.tasks.running.contains(&task) {
                return None;
            }
            if self.is_promise(owner) {
                return Some(owner);
            }
            return self.async_generator_request_promise(pool, task);
        }
        let derived = self.promises.current?.derived;
        self.is_promise(derived).then_some(derived)
    }

    /// Whether the running reaction calls a `finally` handler, which V8 does from a function
    /// of its own.
    pub(crate) fn in_finally(&self) -> bool {
        self.promises.resumed == Val::UNDEFINED
            && self.promises.current.is_some_and(|reaction| reaction.kind == ReactionKind::Finally)
    }

    /// The promise of the request at the head of async generator task `task`'s queue.
    fn async_generator_request_promise(&mut self, pool: Pool<'_>, task: u32) -> Option<Val> {
        let record = self.tasks.items.get(task as usize)?.data;
        let promise_atom = self.atom(pool, &"promise".encode_utf16().collect::<Vec<u16>>());
        let first_atom = self.atom(pool, &"first".encode_utf16().collect::<Vec<u16>>());
        let request = self.data_get(record, first_atom)?;
        let promise = self.data_get(request, promise_atom)?;
        self.is_promise(promise).then_some(promise)
    }

    /// One step of an async stack trace from pending promise `promise` with a single
    /// reaction: an `await` of a suspended async function (its task, and the promise
    /// to go on from), a combination's element (which, index, its promise), or a reaction
    /// that passes the outcome on (the promise it settles).
    pub(crate) fn async_trace_step(&mut self, pool: Pool<'_>, promise: Val) -> Option<AsyncStep> {
        let index = self.promise_index(promise)?;
        let rec = &self.promises.items[index as usize];
        if rec.state != PENDING || !rec.rest.is_empty() {
            return None;
        }
        let reaction = rec.first?;
        if matches!(reaction.kind, ReactionKind::All | ReactionKind::AllSettled) {
            let which = u8::from(reaction.kind == ReactionKind::AllSettled);
            let index = reaction.resolve.as_num().unwrap_or(0.0) as u32;
            return Some(AsyncStep::Combination { which, index, next: reaction.derived });
        }
        if reaction.kind == ReactionKind::Race {
            return Some(AsyncStep::Forward { next: reaction.derived });
        }
        if reaction.kind == ReactionKind::Resume {
            let owner = reaction.derived;
            let task = self.task_of(owner);
            if task == NO_TASK {
                return None;
            }
            let running = self.tasks.running.contains(&task);
            let next = if self.is_promise(owner) {
                Some(owner)
            } else {
                self.async_generator_request_promise(pool, task)
            };
            if running {
                return Some(AsyncStep::Executing { next: next? });
            }
            let pc = self.tasks.items[task as usize].pc;
            return Some(AsyncStep::Await { task, pc, next });
        }
        for handler in [reaction.on_fulfilled, reaction.on_rejected] {
            if let V::Closure(closure) = handler.unpack()
                && let Some(&(next, which, index)) = self.promises.combinations.get(&closure)
            {
                return Some(AsyncStep::Combination { which, index, next });
            }
        }
        self.is_promise(reaction.derived).then_some(AsyncStep::Forward { next: reaction.derived })
    }

    /// How promise `value` settled: `None` while pending (or for anything else), else
    /// its value or its rejection reason.
    pub(crate) fn settled(&self, value: Val) -> Option<Result<Val, Val>> {
        let rec = &self.promises.items[self.promise_index(value)? as usize];
        match rec.state {
            FULFILLED => Some(Ok(rec.result)),
            REJECTED => Some(Err(rec.result)),
            _ => None,
        }
    }

    /// Marks promise `value` as handled, as a reaction would (Node's
    /// `markPromiseAsHandled`): its rejection is not reported as unhandled.
    pub(crate) fn mark_handled(&mut self, value: Val) {
        if let Some(index) = self.promise_index(value) {
            self.promises.items[index as usize].handled = true;
        }
    }

    /// `promiseTrack(promise)`: the `init` hook saw it.
    pub(crate) fn promise_track(&mut self, value: Val) {
        if let Some(index) = self.promise_index(value) {
            self.promises.items[index as usize].hooks |= TRACKED;
        }
    }

    pub(crate) fn promise_tracked(&self, value: Val) -> bool {
        self.promise_index(value)
            .is_some_and(|index| self.promises.items[index as usize].hooks & TRACKED != 0)
    }

    /// Whether the `resolve` hook is to be told of `value` now: it has settled and was not yet.
    pub(crate) fn promise_tell(&mut self, value: Val) -> bool {
        let Some(index) = self.promise_index(value) else {
            return false;
        };
        let record = &mut self.promises.items[index as usize];
        let tell = record.state != PENDING && record.hooks & TOLD == 0;
        if tell {
            record.hooks |= TOLD;
        }
        tell
    }

    /// Whether a reaction or `markPromiseAsHandled` has taken promise `value`.
    pub(crate) fn promise_handled(&self, value: Val) -> bool {
        self.promise_index(value)
            .is_some_and(|index| self.promises.items[index as usize].handled)
    }

    /// The prototype itself or an ordinary instance with no own overrides.
    #[inline]
    fn original_promise_properties(&mut self, value: Val) -> bool {
        let (V::Object(index), V::Object(proto)) = (value.unpack(), self.promises.proto.unpack()) else {
            return false;
        };
        let Some(rec) = self.objects.get(index).copied() else { return false };
        let instances = self.objects.items[proto as usize].instances;
        !rec.is_proxy() && (index == proto || (instances != NO_SHAPE && rec.shape == instances))
            && self.promise_guard_holds()
    }

    /// `value[atom]` when reading it runs nothing: through data properties only. `None`
    /// for accessors, proxy traps, functions and arrays with named properties.
    pub(super) fn data_get(&mut self, value: Val, atom: u32) -> Option<Val> {
        if value.as_object().is_some() {
            if (atom == self.promises.then_atom || atom == self.promises.constructor_atom)
                && self.original_promise_properties(value)
            {
                return Some(if atom == self.promises.then_atom {
                    self.promises.then
                } else {
                    self.promises.class
                });
            }
            if atom == self.promises.resolve_atom
                && value == self.promises.class
                && self.promise_guard_holds()
            {
                return Some(self.promises.resolve);
            }
        }
        let mut holder = match value.unpack() {
            V::Object(index) => index,
            V::Array(i) if self.array(i).ok()?.props == NO_OBJECT => match self.intrinsics[ARRAY_PROTO].unpack() {
                V::Object(index) => index,
                _ => return Some(Val::UNDEFINED),
            },
            _ => return None,
        };
        loop {
            let rec = *self.objects.get(holder)?;
            if rec.is_proxy() {
                return None;
            }
            if let Some((slot, flags)) = self.shapes.property(rec.shape, atom) {
                if flags & shape::ACCESSOR != 0 {
                    return None;
                }
                return Some(self.slots.data[(rec.start + slot) as usize]);
            }
            holder = self.shapes.proto(rec.shape);
            if holder == NO_PROTO {
                return Some(Val::UNDEFINED);
            }
        }
    }

    /// IsCallable: what `typeof` calls `"function"`.
    fn callable(&self, value: Val) -> bool {
        matches!(value.unpack(), V::Fn(_) | V::Closure(_)) || self.constructor(value).is_some()
    }

    /// Whether `Promise.prototype` and `Promise` keep their remembered shapes and original
    /// `constructor`, `then`, `resolve` and `get [Symbol.species]`. Re-checks only when
    /// there is no guard or a shape changed.
    #[inline]
    fn promise_guard_holds(&mut self) -> bool {
        let guard = match self.promises.guard {
            Some(guard)
                if self.objects.items[guard.proto as usize].shape == guard.proto_shape
                    && self.objects.items[guard.class as usize].shape == guard.class_shape =>
            {
                guard
            }
            _ => match self.check_promise_guard() {
                Some(guard) => guard,
                None => return false,
            },
        };
        let proto_start = self.objects.items[guard.proto as usize].start;
        let class_start = self.objects.items[guard.class as usize].start;
        if self.slots.data[(proto_start + guard.ctor_slot) as usize] != self.promises.class
            || self.slots.data[(proto_start + guard.then_slot) as usize] != self.promises.then
            || self.slots.data[(class_start + guard.resolve_slot) as usize] != self.promises.resolve
        {
            return false;
        }
        match self.slots.data[(class_start + guard.species_slot) as usize].unpack() {
            V::Array(pair) => self.elements(pair).first() == Some(&self.promises.species_getter),
            _ => false,
        }
    }

    /// Records the shapes and slot offsets of `Promise.prototype` and `Promise` when both
    /// are plain objects with own data `constructor`/`then`/`resolve` and own accessor
    /// `Symbol.species`.
    #[cold]
    fn check_promise_guard(&mut self) -> Option<PromiseGuard> {
        self.promises.guard = None;
        let (V::Object(proto), V::Object(class)) =
            (self.promises.proto.unpack(), self.promises.class.unpack())
        else {
            return None;
        };
        let proto_rec = self.objects.get(proto).copied()?;
        let class_rec = self.objects.get(class).copied()?;
        if proto_rec.is_proxy() || class_rec.is_proxy() {
            return None;
        }
        let (ctor_slot, ctor_flags) = self.shapes.property(proto_rec.shape, self.promises.constructor_atom)?;
        let (then_slot, then_flags) = self.shapes.property(proto_rec.shape, self.promises.then_atom)?;
        let (resolve_slot, resolve_flags) = self.shapes.property(class_rec.shape, self.promises.resolve_atom)?;
        let (species_slot, species_flags) = self.shapes.property(class_rec.shape, self.promises.species_atom)?;
        if (ctor_flags | then_flags | resolve_flags) & shape::ACCESSOR != 0
            || species_flags & shape::ACCESSOR == 0
        {
            return None;
        }
        let guard = PromiseGuard {
            proto,
            proto_shape: proto_rec.shape,
            ctor_slot,
            then_slot,
            class,
            class_shape: class_rec.shape,
            resolve_slot,
            species_slot,
        };
        self.promises.guard = Some(guard);
        Some(guard)
    }

    /// Whether SpeciesConstructor(`value`, `class`) is `class` without running
    /// anything: `value`'s `constructor` is `class` through data properties, and
    /// `class[Symbol.species]` is still `getter`, the original.
    pub(super) fn plain_species(&mut self, value: Val, class: Val, getter: Val) -> bool {
        // The guard checks both constructor and species in one pass.
        if class == self.promises.class && getter == self.promises.species_getter
            && self.original_promise_properties(value)
        {
            return true;
        }
        if self.data_get(value, self.promises.constructor_atom) != Some(class) {
            return false;
        }
        let V::Object(index) = class.unpack() else {
            return false;
        };
        let rec = self.objects.items[index as usize];
        match self.shapes.property(rec.shape, self.promises.species_atom) {
            Some((slot, flags)) if flags & shape::ACCESSOR != 0 => {
                match self.slots.data[(rec.start + slot) as usize].unpack() {
                    V::Array(pair) => {
                        self.elements(pair).first() == Some(&getter)
                    }
                    _ => false,
                }
            }
            _ => false,
        }
    }

    /// Writes `values` to the start of array `slots` (the prelude's `jobSlots`, three
    /// long).
    pub(crate) fn write_slots(&mut self, slots: u32, values: &[Val]) -> Result<(), RunError> {
        let rec = self.arrays.items[slots as usize];
        if rec.len as usize >= values.len() && rec.flags == 0 {
            let start = rec.start as usize;
            self.slots.data[start..start + values.len()].copy_from_slice(values);
            return Ok(());
        }
        for (i, &value) in values.iter().enumerate() {
            self.set_element(slots, i as u32, value)?;
        }
        Ok(())
    }

    /// PerformPromiseThen.
    fn perform_then(&mut self, index: u32, mut reaction: Reaction) {
        if reaction.async_ctx == Val::UNDEFINED {
            reaction.async_ctx = self.promises.async_ctx;
        }
        let rec = &mut self.promises.items[index as usize];
        rec.handled = true;
        match rec.state {
            PENDING => {
                if rec.first.is_none() {
                    rec.first = Some(reaction);
                } else {
                    rec.rest.push(reaction);
                }
            }
            state => {
                let argument = rec.result;
                self.promises.jobs.push_back(Job::Reaction {
                    reaction,
                    argument,
                    rejected: state == REJECTED,
                });
            }
        }
    }

    /// What `Direct::Promise*` functions do, called on `target`, when that runs no
    /// JavaScript and no hook wants to know.
    pub(super) fn promise_call(&mut self, pool: Pool<'_>, direct: Direct, target: Val, args: [Val; 2]) -> Result<Option<Val>, RunError> {
        if self.promises.hooked {
            return Ok(None);
        }
        let made = match direct {
            Direct::PromiseThen => self.promise_then(target, args[0], args[1])?,
            // Invoke(target, "then", undefined, onRejected).
            Direct::PromiseCatch if self.data_get(target, self.promises.then_atom) == Some(self.promises.then) => {
                self.promise_then(target, Val::UNDEFINED, args[0])?
            }
            Direct::PromiseResolve if target == self.promises.class => self.promise_resolve_with(args[0])?,
            Direct::PromiseAll => return self.combine(pool, ReactionKind::All, target, args[0]),
            Direct::PromiseAllSettled => return self.combine(pool, ReactionKind::AllSettled, target, args[0]),
            Direct::PromiseRace => return self.combine(pool, ReactionKind::Race, target, args[0]),
            Direct::PromiseFinally => self.promise_finally(target, args[0])?,
            _ => return Ok(None),
        };
        Ok((made != Val::UNDEFINED).then_some(made))
    }

    /// `Promise.all` and its kin on `class` for an array of promises and values: the
    /// combination's promise, whose record counts the elements it waits for. No element
    /// function is made: nothing could see one.
    fn combine(&mut self, pool: Pool<'_>, kind: ReactionKind, class: Val, iterable: Val) -> Result<Option<Val>, RunError> {
        let Promises { proto, then, then_atom, resolve, resolve_atom, species_getter, .. } = self.promises;
        if class != self.promises.class
            || self.data_get(class, resolve_atom) != Some(resolve)
            || self.data_get(proto, then_atom) != Some(then)
            || !self.plain_species(proto, class, species_getter)
        {
            return Ok(None);
        }
        let Some(items) = self.plain_elements(pool, iterable)? else {
            return Ok(None);
        };
        for &item in &items {
            let plain = if self.is_promise(item) {
                self.data_get(item, then_atom) == Some(then) && self.plain_species(item, class, species_getter)
            } else {
                self.resolves_plainly(item) || self.data_get(item, then_atom).is_some()
            };
            if !plain {
                return Ok(None);
            }
        }
        if items.is_empty() && kind != ReactionKind::Race && self.data_get(iterable, then_atom).is_none() {
            return Ok(None);
        }
        let derived = self.new_promise()?;
        let values = match kind {
            ReactionKind::Race => Val::UNDEFINED,
            _ => self.new_array(items.iter().map(|_| Val::UNDEFINED))?,
        };
        if items.is_empty() && kind != ReactionKind::Race {
            self.promise_resolve(derived, values);
            return Ok(Some(derived));
        }
        if let Some(index) = self.promise_index(derived) {
            self.promises.items[index as usize].remaining = if kind == ReactionKind::Race { 1 } else { items.len() as u32 };
        }
        for (i, &item) in items.iter().enumerate() {
            let reaction = Reaction {
                kind,
                resolve: Val::num(i as f64),
                on_fulfilled: values,
                async_ctx: self.promises.async_ctx,
                ..Reaction::forward(derived)
            };
            if self.resolves_plainly(item) {
                self.promises.jobs.push_back(Job::Reaction { reaction, argument: item, rejected: false });
                continue;
            }
            let promise = if self.is_promise(item) { item } else { self.new_promise()? };
            if promise != item {
                self.promise_resolve(promise, item);
            }
            let index = self.promise_index(promise).ok_or(Fault::NotPromise)?;
            self.perform_then(index, reaction);
        }
        Ok(Some(derived))
    }

    /// An element of a combination settled with `argument`. What the prelude has to do,
    /// as for `settle_reaction`.
    fn settle_combined(&mut self, slots: u32, reaction: Reaction, rejected: bool, argument: Val) -> Result<Option<f64>, RunError> {
        let Reaction { kind, derived, on_fulfilled: values, resolve: at, .. } = reaction;
        let index = self.promise_index(derived).ok_or(Fault::NotPromise)? as usize;
        if self.promises.items[index].remaining == 0 {
            return Ok(None);
        }
        let resolution = match kind {
            ReactionKind::All | ReactionKind::Race if rejected => {
                self.promises.items[index].remaining = 0;
                self.promise_reject(derived, argument);
                return Ok(None);
            }
            ReactionKind::Race => {
                self.promises.items[index].remaining = 0;
                argument
            }
            _ => {
                let value = if kind == ReactionKind::AllSettled { self.settled_entry(rejected, argument)? } else { argument };
                if let (V::Array(array), Some(at)) = (values.unpack(), at.as_num()) {
                    self.set_element(array, at as u32, value)?;
                }
                let remaining = &mut self.promises.items[index].remaining;
                *remaining -= 1;
                if *remaining > 0 {
                    return Ok(None);
                }
                values
            }
        };
        if self.promise_resolve(derived, resolution) {
            return Ok(None);
        }
        self.write_slots(slots, &[derived, resolution])?;
        Ok(Some(JOB_RESOLVE))
    }

    /// `{ status: "fulfilled", value }` or `{ status: "rejected", reason }`.
    fn settled_entry(&mut self, rejected: bool, value: Val) -> Result<Val, RunError> {
        let made = self.intrinsics[SETTLED_ENTRIES + usize::from(rejected)];
        let V::Object(index) = made.unpack() else {
            return Err(RunError::Fault(Fault::NotPromise));
        };
        let status = self.slots.data[self.object(index)?.start as usize];
        let entry = self.new_object(2)?;
        self.fill(entry, made, &[status, value])?;
        Ok(entry)
    }

    /// `promiseSettle(promise, value, rejected)`: the resolving functions' steps, false when
    /// the prelude must take them.
    pub(crate) fn promise_settle(&mut self, promise: Val, value: Val, rejected: bool) -> bool {
        if self.promises.hooked {
            return false;
        }
        if rejected {
            self.promise_reject(promise, value);
            return true;
        }
        self.promise_resolve(promise, value)
    }

    /// Makes the shared cell and `(resolve, reject)` closures of `resolvingFunctions` for
    /// `promise`. `None` when hooks are on, in a `vm` realm, or before registration.
    pub(crate) fn promise_resolving(&mut self, promise: Val, realm: Val, needs_reject: bool) -> Result<Option<(Val, Val, Val)>, RunError> {
        if self.promises.hooked || realm != Val::UNDEFINED {
            return Ok(None);
        }
        let (resolve_fn, reject_fn) = (self.promises.resolve_fn, self.promises.reject_fn);
        if resolve_fn == u32::MAX || reject_fn == u32::MAX {
            return Ok(None);
        }
        let cell_val = self.new_cell();
        let V::Cell(cell) = cell_val.unpack() else {
            return Ok(None);
        };
        if let Some(slot) = self.cell_mut(cell) {
            *slot = promise;
        }
        let resolve = self.new_closure_in(resolve_fn, &[cell], Val::UNDEFINED)?;
        let reject = if needs_reject {
            self.new_closure_in(reject_fn, &[cell], Val::UNDEFINED)?
        } else {
            Val::UNDEFINED
        };
        Ok(Some((cell_val, resolve, reject)))
    }

    /// `Promise.withResolvers()` on `class`; `None` as for [promise_resolving](Self::promise_resolving)
    /// and for another class.
    pub(crate) fn promise_with_resolvers(&mut self, class: Val, realm: Val) -> Result<Option<Val>, RunError> {
        if class != self.promises.class || self.promises.hooked || realm != Val::UNDEFINED {
            return Ok(None);
        }
        let promise = self.new_promise()?;
        let Some((_, resolve, reject)) = self.promise_resolving(promise, realm, true)? else {
            return Ok(None);
        };
        let out = self.new_object(3)?;
        Ok(self.fill(out, self.intrinsics[super::PLAIN_RESOLVERS], &[promise, resolve, reject])?.then_some(out))
    }

    /// Direct call of a `resolvingFunctions` arrow: returns `Some(undefined)` when handled
    /// without JavaScript, else `None` so the arrow's JS body runs.
    pub(crate) fn promise_call_resolving(&mut self, captures: Option<ClosureRec>, arg: Val, rejected: bool) -> Option<Val> {
        let cell = *self.captures(captures?)?.first()?;
        let promise = *self.cell_mut(cell)?;
        if promise == Val::UNDEFINED {
            return Some(Val::UNDEFINED);
        }
        if self.promises.hooked {
            return None;
        }
        if rejected {
            *self.cell_mut(cell)? = Val::UNDEFINED;
            self.promise_reject(promise, arg);
            return Some(Val::UNDEFINED);
        }
        if self.promise_resolve(promise, arg) {
            *self.cell_mut(cell)? = Val::UNDEFINED;
            return Some(Val::UNDEFINED);
        }
        None
    }

    /// Rejects the promise in `cell_val` if its resolving pair has not yet acted.
    pub(crate) fn promise_reject_cell(&mut self, cell_val: Val, reason: Val) {
        let V::Cell(cell) = cell_val.unpack() else {
            return;
        };
        let Some(slot) = self.cell_mut(cell) else {
            return;
        };
        let promise = *slot;
        if promise == Val::UNDEFINED {
            return;
        }
        *slot = Val::UNDEFINED;
        self.promise_reject(promise, reason);
    }

    /// `then` when nothing in it runs JavaScript: the derived promise; `undefined` for the
    /// prelude's function.
    fn promise_then(
        &mut self,
        promise: Val,
        on_fulfilled: Val,
        on_rejected: Val,
    ) -> Result<Val, RunError> {
        let Some(index) = self.promise_index(promise) else {
            return Ok(Val::UNDEFINED);
        };
        if !self.plain_species(promise, self.promises.class, self.promises.species_getter) {
            return Ok(Val::UNDEFINED);
        }
        let derived = self.new_promise()?;
        let reaction = Reaction {
            derived,
            resolve: Val::UNDEFINED,
            reject: Val::UNDEFINED,
            on_fulfilled: if self.callable(on_fulfilled) {
                on_fulfilled
            } else {
                Val::UNDEFINED
            },
            on_rejected: if self.callable(on_rejected) {
                on_rejected
            } else {
                Val::UNDEFINED
            },
            async_ctx: Val::UNDEFINED,
            kind: ReactionKind::Handlers,
        };
        self.perform_then(index, reaction);
        Ok(derived)
    }

    /// `finally` when nothing in it runs JavaScript: the derived promise; `undefined` for
    /// the prelude's function.
    fn promise_finally(&mut self, promise: Val, on_finally: Val) -> Result<Val, RunError> {
        let Some(index) = self.promise_index(promise) else {
            return Ok(Val::UNDEFINED);
        };
        if self.data_get(promise, self.promises.then_atom) != Some(self.promises.then)
            || !self.plain_species(promise, self.promises.class, self.promises.species_getter)
        {
            return Ok(Val::UNDEFINED);
        }
        if !self.callable(on_finally) {
            return self.promise_then(promise, on_finally, on_finally);
        }
        let derived = self.new_promise()?;
        let reaction = Reaction {
            derived,
            resolve: Val::UNDEFINED,
            reject: Val::UNDEFINED,
            on_fulfilled: on_finally,
            on_rejected: Val::UNDEFINED,
            async_ctx: Val::UNDEFINED,
            kind: ReactionKind::Finally,
        };
        self.perform_then(index, reaction);
        Ok(derived)
    }

    /// `performThen(promise, onFulfilled, onRejected, derived, resolve, reject)`:
    /// PerformPromiseThen for the prelude's slow path.
    pub(crate) fn promise_perform_then(&mut self, args: [Val; 6]) -> Result<(), RunError> {
        let [promise, on_fulfilled, on_rejected, derived, resolve, reject] = args;
        let index = self
            .promise_index(promise)
            .ok_or(Fault::NotPromise)?;
        // `true` for `resolve`: the handlers settle for themselves.
        let (resolve, kind) = if resolve == Val::TRUE {
            (Val::UNDEFINED, ReactionKind::Settled)
        } else {
            (resolve, ReactionKind::Handlers)
        };
        let reaction = Reaction {
            derived,
            resolve,
            reject,
            on_fulfilled: if self.callable(on_fulfilled) {
                on_fulfilled
            } else {
                Val::UNDEFINED
            },
            on_rejected: if self.callable(on_rejected) {
                on_rejected
            } else {
                Val::UNDEFINED
            },
            async_ctx: Val::UNDEFINED,
            kind,
        };
        self.perform_then(index, reaction);
        Ok(())
    }

    /// `noteHooks(any, resolve)`: whether any promise hook is on, and the `resolve` one,
    /// which keeps the promises that settle for `takeSettled`.
    pub(crate) fn note_hooks(&mut self, any: bool, on: bool) {
        self.promises.hooked = any;
        if on != self.promises.settled.is_some() {
            self.promises.settled = on.then(VecDeque::new);
        }
    }

    /// `takeSettled()`: the next promise that settled, or `undefined`.
    pub(crate) fn take_settled(&mut self) -> Val {
        self.promises.settled.as_mut().and_then(VecDeque::pop_front).unwrap_or(Val::UNDEFINED)
    }

    /// FulfillPromise or RejectPromise, and TriggerPromiseReactions. A promise already
    /// settled stays as it is.
    fn settle(&mut self, promise: Val, value: Val, state: u8) {
        let Some(index) = self.promise_index(promise) else {
            return;
        };
        let rec = &mut self.promises.items[index as usize];
        if rec.state != PENDING {
            return;
        }
        rec.state = state;
        rec.result = value;
        if state == REJECTED && !rec.handled {
            self.promises.rejected.push(promise);
        }
        if let Some(settled) = &mut self.promises.settled {
            settled.push_back(promise);
        }
        // Most promises settle with zero or one subscriber. Only take the
        // overflow allocation when a second reaction was actually registered.
        let Some(first) = rec.first.take() else { return };
        let jobs = &mut self.promises.jobs;
        let job = |reaction| Job::Reaction { reaction, argument: value, rejected: state == REJECTED };
        jobs.push_back(job(first));
        if !rec.rest.is_empty() {
            for reaction in std::mem::take(&mut rec.rest) {
                jobs.push_back(job(reaction));
            }
        }
    }

    pub(crate) fn promise_fulfill(&mut self, promise: Val, value: Val) {
        self.settle(promise, value, FULFILLED);
    }

    pub(crate) fn promise_reject(&mut self, promise: Val, reason: Val) {
        self.settle(promise, reason, REJECTED);
    }

    /// `promiseResolveFast(promise, resolution)`: the resolve function's steps when they
    /// run nothing; false when the prelude must take them (a chaining cycle, a `then`
    /// getter, a function as the resolution).
    pub(crate) fn promise_resolve(&mut self, promise: Val, resolution: Val) -> bool {
        if resolution == promise {
            return false;
        }
        if self.resolves_plainly(resolution) {
            self.promise_fulfill(promise, resolution);
            return true;
        }
        let Some(then) = self.data_get(resolution, self.promises.then_atom) else {
            return false;
        };
        if self.callable(then) {
            let async_ctx = self.promises.async_ctx;
            self.promises.jobs.push_back(Job::Thenable {
                promise,
                thenable: resolution,
                then,
                async_ctx,
            });
        } else {
            self.promise_fulfill(promise, resolution);
        }
        true
    }

    /// `Promise.resolve(value)` when it runs nothing; `undefined` for the prelude's function.
    fn promise_resolve_with(&mut self, value: Val) -> Result<Val, RunError> {
        if self.is_promise(value) {
            match self.data_get(value, self.promises.constructor_atom) {
                Some(constructor) if constructor == self.promises.class => return Ok(value),
                Some(_) => {}
                None => return Ok(Val::UNDEFINED),
            }
        }
        let promise = self.new_promise()?;
        Ok(if self.promise_resolve(promise, value) {
            promise
        } else {
            Val::UNDEFINED
        })
    }

    /// Whether a promise resolved with `value` is fulfilled with it, whatever it is.
    fn resolves_plainly(&self, value: Val) -> bool {
        !matches!(value.unpack(), V::Object(_) | V::Array(_) | V::Fn(_) | V::Closure(_))
    }

    /// A step of an async function, when it runs no JavaScript and no hook wants to know;
    /// `None` for the prelude's function (`ASYNC_STEPS`).
    pub(crate) fn async_step(&mut self, step: AsyncOp, args: [Val; 2]) -> Result<Option<Val>, RunError> {
        if self.promises.hooked {
            return Ok(None);
        }
        let [promise, value] = args;
        let done = match step {
            AsyncOp::Start => return self.new_promise().map(Some),
            AsyncOp::Await => self.promise_await(promise, value)?,
            AsyncOp::Resolve => self.promise_resolve(promise, value),
            AsyncOp::Reject => {
                self.promise_reject(promise, value);
                true
            }
        };
        Ok(done.then_some(Val::UNDEFINED))
    }

    /// The next job, taken from the queue, when all it does is resume an async function or generator
    /// suspended in the program at `program_base`: its task, the value and the mode.
    pub(crate) fn next_resumption(&mut self, program_base: u32) -> Option<(u32, Val, Val)> {
        if self.promises.hooked || self.promises.current.is_some() {
            return None;
        }
        let &Job::Reaction { reaction, argument, rejected } = self.promises.jobs.front()? else {
            return None;
        };
        if reaction.kind != ReactionKind::Resume {
            return None;
        }
        let index = self.task_of(reaction.derived);
        let task = self.tasks.items.get(index as usize)?;
        if task.program_base != program_base || !matches!(task.state, TaskState::Suspended | TaskState::Start) {
            return None;
        }
        self.promises.jobs.pop_front();
        self.promises.async_ctx = reaction.async_ctx;
        self.promises.resumed = reaction.derived;
        Some((index, argument, Val::num(f64::from(u8::from(rejected)))))
    }

    /// Await's PromiseResolve(%Promise%, value) and
    /// PerformPromiseThen with a reaction that resumes `owner`'s task, when that runs
    /// nothing; false for the prelude's slow path.
    fn promise_await(&mut self, owner: Val, value: Val) -> Result<bool, RunError> {
        let promise = match self.is_promise(value) {
            true => match self.data_get(value, self.promises.constructor_atom) {
                Some(constructor) if constructor == self.promises.class => Some(value),
                Some(_) => None,
                None => return Ok(false),
            },
            false => None,
        };
        let promise = match promise {
            Some(promise) => promise,
            None => {
                // A promise only this reaction would see: the job it would queue.
                if self.resolves_plainly(value) {
                    let async_ctx = self.promises.async_ctx;
                    self.promises.jobs.push_back(Job::Reaction {
                        reaction: Reaction { async_ctx, ..Reaction::resume(owner) },
                        argument: value,
                        rejected: false,
                    });
                    return Ok(true);
                }
                let promise = self.new_promise()?;
                if !self.promise_resolve(promise, value) {
                    return Ok(false);
                }
                promise
            }
        };
        self.await_promise(owner, promise, Val::UNDEFINED)?;
        Ok(true)
    }

    /// `awaitPromise(owner, promise, hooked)`: PerformPromiseThen on `promise` (one of ours)
    /// with a reaction that resumes `owner`'s task. Under promise hooks `hooked` is the
    /// reaction's own promise, which the prelude resumes it inside; else `undefined`.
    pub(crate) fn await_promise(&mut self, owner: Val, promise: Val, hooked: Val) -> Result<(), RunError> {
        let index = self
            .promise_index(promise)
            .ok_or(Fault::NotPromise)?;
        self.perform_then(index, Reaction { resolve: hooked, ..Reaction::resume(owner) });
        Ok(())
    }

    pub(crate) fn enqueue_thenable(&mut self, promise: Val, thenable: Val, then: Val) {
        let async_ctx = self.promises.async_ctx;
        self.promises.jobs.push_back(Job::Thenable {
            promise,
            thenable,
            then,
            async_ctx,
        });
    }

    pub(crate) fn enqueue_callback(&mut self, f: Val) {
        let async_ctx = self.promises.async_ctx;
        self.promises.jobs.push_back(Job::Callback { f, async_ctx });
    }

    /// Settles what `reaction` settles with the outcome of its handler (or with the
    /// argument it passes through): `None` when that is done, else what the prelude must
    /// do (`JOB_RESOLVE` or `JOB_CAPABILITY`, with `slots` filled).
    fn settle_reaction(
        &mut self,
        slots: u32,
        reaction: Reaction,
        threw: bool,
        result: Val,
    ) -> Result<Option<f64>, RunError> {
        if reaction.kind == ReactionKind::Settled {
            return Ok(None);
        }
        if reaction.kind == ReactionKind::Finally {
            if threw {
                self.promise_reject(reaction.derived, result);
                return Ok(None);
            }
            return self.settle_finally(slots, reaction, result);
        }
        if reaction.derived != Val::UNDEFINED {
            if threw {
                self.promise_reject(reaction.derived, result);
            } else if !self.promise_resolve(reaction.derived, result) {
                self.write_slots(slots, &[reaction.derived, result])?;
                return Ok(Some(JOB_RESOLVE));
            }
            return Ok(None);
        }
        let function = if threw {
            reaction.reject
        } else {
            reaction.resolve
        };
        if function == Val::UNDEFINED {
            return Ok(None);
        }
        self.write_slots(slots, &[function, result])?;
        Ok(Some(JOB_CAPABILITY))
    }

    /// Continues a `finally` reaction after `onFinally()` returned `result`: queues the
    /// internal thunk and thenable resolution directly when no JavaScript is needed, else
    /// hands `[result, value, rejected]` to the prelude's `finallyRest`.
    fn settle_finally(
        &mut self,
        slots: u32,
        reaction: Reaction,
        result: Val,
    ) -> Result<Option<f64>, RunError> {
        let Promises { class, proto, then, then_atom, species_getter, hooked, .. } = self.promises;
        let fast_proto = !hooked
            && self.data_get(proto, then_atom) == Some(then)
            && self.plain_species(proto, class, species_getter);
        let awaited = if !fast_proto {
            None
        } else if let Some(index) = self.promise_index(result) {
            if self.data_get(result, then_atom) == Some(then)
                && self.plain_species(result, class, species_getter)
            {
                Some(Some(index))
            } else {
                None
            }
        } else if self.resolves_plainly(result)
            || self.data_get(result, then_atom).is_some_and(|t| !self.callable(t))
        {
            Some(None)
        } else {
            None
        };
        let Some(awaited) = awaited else {
            self.promises.current = Some(Reaction::forward(reaction.derived));
            self.write_slots(slots, &[result, reaction.resolve, reaction.reject])?;
            return Ok(Some(JOB_FINALLY_REST));
        };
        let p3 = self.new_promise()?;
        let thunk = Reaction {
            derived: p3,
            resolve: reaction.resolve,
            reject: reaction.reject,
            on_fulfilled: Val::UNDEFINED,
            on_rejected: Val::UNDEFINED,
            async_ctx: self.promises.async_ctx,
            kind: ReactionKind::FinallyThunk,
        };
        match awaited {
            Some(index) => self.perform_then(index, thunk),
            None => self.promises.jobs.push_back(Job::Reaction {
                reaction: thunk,
                argument: Val::UNDEFINED,
                rejected: false,
            }),
        }
        self.promise_resolve(reaction.derived, p3);
        Ok(None)
    }

    /// `nextJob(slots, threw, result)`: settles the reaction whose handler just ran (its
    /// outcome `threw` and `result`), then runs the jobs that need no JavaScript, up to
    /// the first that does: its kind (`JOB_HANDLER` and the rest), its values in
    /// `slots`; `JOB_NONE` once the queue is empty.
    pub(crate) fn next_job(
        &mut self,
        slots: Val,
        threw: bool,
        result: Val,
    ) -> Result<Val, RunError> {
        let V::Array(slots) = slots.unpack() else {
            return Err(RunError::Fault(Fault::NextJobNeedsArray));
        };
        self.promises.resumed = Val::UNDEFINED;
        if let Some(reaction) = self.promises.current.take()
            && let Some(kind) = self.settle_reaction(slots, reaction, threw, result)?
        {
            return Ok(Val::num(kind));
        }
        while let Some(job) = self.promises.jobs.pop_front() {
            match job {
                Job::Reaction {
                    reaction,
                    argument,
                    rejected,
                } => {
                    if matches!(reaction.kind, ReactionKind::All | ReactionKind::AllSettled | ReactionKind::Race) {
                        self.promises.async_ctx = reaction.async_ctx;
                        if let Some(kind) = self.settle_combined(slots, reaction, rejected, argument)? {
                            return Ok(Val::num(kind));
                        }
                        continue;
                    }
                    if reaction.kind == ReactionKind::Resume {
                        self.promises.async_ctx = reaction.async_ctx;
                        let mode = if rejected { RESUME_REJECTED } else { RESUME_FULFILLED };
                        self.write_slots(slots, &[reaction.derived, argument, Val::num(mode), reaction.resolve])?;
                        self.promises.resumed = reaction.derived;
                        let kind = if self.is_promise(reaction.derived) { JOB_RESUME } else { JOB_RESUME_GENERATOR };
                        return Ok(Val::num(kind));
                    }
                    if reaction.kind == ReactionKind::Finally {
                        self.promises.async_ctx = reaction.async_ctx;
                        let on_finally = reaction.on_fulfilled;
                        self.promises.current = Some(Reaction {
                            resolve: argument,
                            reject: Val::bool(rejected),
                            ..reaction
                        });
                        self.write_slots(slots, &[on_finally])?;
                        return Ok(Val::num(JOB_FINALLY));
                    }
                    if reaction.kind == ReactionKind::FinallyThunk {
                        self.promises.async_ctx = reaction.async_ctx;
                        let p3 = reaction.derived;
                        if rejected {
                            self.promise_reject(p3, argument);
                        } else if reaction.reject.truthy() {
                            self.promise_reject(p3, reaction.resolve);
                        } else if !self.promise_resolve(p3, reaction.resolve) {
                            self.write_slots(slots, &[p3, reaction.resolve])?;
                            return Ok(Val::num(JOB_RESOLVE));
                        }
                        continue;
                    }
                    let handler = if rejected {
                        reaction.on_rejected
                    } else {
                        reaction.on_fulfilled
                    };
                    if handler == Val::UNDEFINED {
                        if let Some(kind) =
                            self.settle_reaction(slots, reaction, rejected, argument)?
                        {
                            return Ok(Val::num(kind));
                        }
                        continue;
                    }
                    self.promises.async_ctx = reaction.async_ctx;
                    self.promises.current = Some(reaction);
                    self.write_slots(slots, &[handler, argument])?;
                    return Ok(Val::num(JOB_HANDLER));
                }
                Job::Thenable {
                    promise,
                    thenable,
                    then,
                    async_ctx,
                } => {
                    self.promises.async_ctx = async_ctx;
                    // The original `then` on a promise of ours, whose species is
                    // `Promise`: what it would do, with the resolving functions' steps
                    // as a reaction that passes the outcome on. The same ticks.
                    // Under promise hooks `then` is called, for the promise it makes.
                    if !self.promises.hooked
                        && then == self.promises.then
                        && let Some(index) = self.promise_index(thenable)
                        && self.plain_species(thenable, self.promises.class, self.promises.species_getter)
                    {
                        self.perform_then(index, Reaction::forward(promise));
                        continue;
                    }
                    self.write_slots(slots, &[promise, thenable, then])?;
                    return Ok(Val::num(JOB_THENABLE));
                }
                Job::Callback { f, async_ctx } => {
                    self.promises.async_ctx = async_ctx;
                    self.write_slots(slots, &[f])?;
                    return Ok(Val::num(JOB_CALLBACK));
                }
            }
        }
        self.promises.async_ctx = Val::UNDEFINED;
        if self.promises.outer.is_empty() {
            self.forget_kept();
        }
        Ok(Val::num(JOB_NONE))
    }

    /// `nextUnhandled(slots)`: whether a rejected promise is still unhandled, its reason
    /// in `slots[0]`. Either way the list is emptied.
    pub(crate) fn next_unhandled(&mut self, slots: Val) -> Result<bool, RunError> {
        // The first rejection still not handled, with its promise; those after it stay
        // listed for the next call (each is reported, as Node reports each).
        let mut rejected = std::mem::take(&mut self.promises.rejected);
        let found = rejected.iter().enumerate().find_map(|(at, &promise)| {
            let index = self.promise_index(promise)?;
            let rec = &self.promises.items[index as usize];
            (!rec.handled).then_some((at, rec.result, promise))
        });
        let Some((at, reason, promise)) = found else {
            rejected.clear();
            self.promises.rejected = rejected;
            return Ok(false);
        };
        rejected.drain(..=at);
        self.promises.rejected = rejected;
        match slots.unpack() {
            V::Array(slots) => {
                self.write_slots(slots, &[reason, promise])?;
                Ok(true)
            }
            _ => Ok(false),
        }
    }
}
