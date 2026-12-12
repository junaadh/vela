//! The promise core (docs/async.md step 2): each promise's state and reactions, and the
//! microtask queue, in the VM. `builtins/promise.ts` keeps the API and every path that
//! runs JavaScript (handlers, getters, subclasses' capabilities); these natives do the
//! steps between, which the specification leaves unobservable, without running any.
//!
//! A promise is an ordinary object whose `ObjectRec::promise` names its record here.
//! Natives never call JavaScript: where a step would, they return a code and the
//! prelude does it.

use super::{ARRAY_PROTO, Heap};
use crate::RunError;
use crate::shape::{self, NO_PROTO};
use crate::value::{PROTOTYPE, Pool, V, Val};
use std::collections::VecDeque;

/// Not a promise.
pub(crate) const NO_PROMISE: u32 = u32::MAX;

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
/// Resume the async generator `slots[0]` the same way: through the prelude's
/// `asyncGeneratorRun`, which serves its queue after.
const JOB_RESUME_GENERATOR: f64 = 7.0;

/// The resume modes of an async function's task (`__vela_resume`): a generator's are 0
/// to 2, so neither can resume the other's.
pub(crate) const RESUME_FULFILLED: f64 = 3.0;
pub(crate) const RESUME_REJECTED: f64 = 4.0;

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
    /// An `await`'s: `derived` is the task owner (the async function's promise) to
    /// resume.
    resume: bool,
}

impl Reaction {
    /// An `await`'s reaction, which resumes the task `owner` owns.
    fn resume(owner: Val) -> Reaction {
        Reaction {
            resume: true,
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
            resume: false,
        }
    }

    fn values(&self) -> [Val; 5] {
        [
            self.derived,
            self.resolve,
            self.reject,
            self.on_fulfilled,
            self.on_rejected,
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
}

impl PromiseRec {
    fn pending() -> PromiseRec {
        PromiseRec {
            state: PENDING,
            handled: false,
            result: Val::UNDEFINED,
            first: None,
            rest: Vec::new(),
        }
    }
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
    },
    /// `queueMicrotask(f)`.
    Callback { f: Val },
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
            } => out.extend([promise, thenable, then]),
            Job::Callback { f } => out.push(f),
        }
    }
}

/// Every promise record, the microtask queue, and what the prelude registered.
pub(crate) struct Promises {
    items: Vec<PromiseRec>,
    free: Vec<u32>,
    jobs: VecDeque<Job>,
    /// Promises rejected while nothing handled them, checked once the queues are empty.
    rejected: Vec<Val>,
    /// The reaction whose handler the prelude is running.
    current: Option<Reaction>,
    /// `Promise`, `Promise.prototype`, the original `then` and `get [Symbol.species]`.
    class: Val,
    proto: Val,
    then: Val,
    species_getter: Val,
    /// The atoms of `then`, `constructor` and `Symbol.species`.
    then_atom: u32,
    constructor_atom: u32,
    species_atom: u32,
    /// The promises a host's async functions returned and has not settled, by slot
    /// (`UNDEFINED` when free), and the free slots.
    host: Vec<Val>,
    host_free: Vec<u32>,
    /// What a run's entry returned, kept for after its event loop.
    held: Val,
    /// The host's rooted values (`api::Root`), by slot (`UNDEFINED` when free).
    handles: Vec<Val>,
    handle_free: Vec<u32>,
}

impl Default for Promises {
    fn default() -> Self {
        Promises {
            items: Vec::new(),
            free: Vec::new(),
            jobs: VecDeque::new(),
            rejected: Vec::new(),
            current: None,
            class: Val::UNDEFINED,
            proto: Val::UNDEFINED,
            then: Val::UNDEFINED,
            species_getter: Val::UNDEFINED,
            then_atom: u32::MAX,
            constructor_atom: u32::MAX,
            species_atom: u32::MAX,
            host: Vec::new(),
            host_free: Vec::new(),
            held: Val::UNDEFINED,
            handles: Vec::new(),
            handle_free: Vec::new(),
        }
    }
}

impl Promises {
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

    /// The collector's roots: the queue, the running reaction, the unhandled rejections and
    /// the registered values.
    pub(crate) fn roots(&self, out: &mut Vec<Val>) {
        for job in &self.jobs {
            job.values(out);
        }
        if let Some(reaction) = self.current {
            out.extend(reaction.values());
        }
        out.extend_from_slice(&self.rejected);
        out.extend([self.class, self.proto, self.then, self.species_getter, self.held]);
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
    /// `promiseSetup(Promise, then, speciesGetter, Symbol.species)`: what the fast paths
    /// compare against.
    pub(crate) fn promise_setup(
        &mut self,
        pool: Pool<'_>,
        class: Val,
        then: Val,
        getter: Val,
        species: Val,
    ) -> Result<(), RunError> {
        let proto = self.get(pool, class, PROTOTYPE)?.0;
        let then_name: Vec<u16> = "then".encode_utf16().collect();
        let constructor_name: Vec<u16> = "constructor".encode_utf16().collect();
        let p = &mut self.promises;
        p.class = class;
        p.proto = proto;
        p.then = then;
        p.species_getter = getter;
        p.then_atom = self.atoms.intern(pool, &then_name);
        p.constructor_atom = self.atoms.intern(pool, &constructor_name);
        let species = self.key(pool, species)?;
        self.promises.species_atom = species;
        Ok(())
    }

    /// The record of promise `value`.
    #[inline]
    fn promise_index(&self, value: Val) -> Option<u32> {
        let V::Object(index) = value.unpack() else {
            return None;
        };
        let index = self.objects.items.get(index as usize)?.promise;
        (index != NO_PROMISE).then_some(index)
    }

    /// IsPromise.
    pub(crate) fn is_promise(&self, value: Val) -> bool {
        self.promise_index(value).is_some()
    }

    /// `promiseInit(object)`: gives `object` a pending promise's state.
    pub(crate) fn promise_init(&mut self, object: Val) -> Result<(), RunError> {
        let V::Object(index) = object.unpack() else {
            return Err(RunError::InvalidOperation("a promise must be an object"));
        };
        if self
            .objects
            .get(index)
            .is_none_or(|rec| rec.promise != NO_PROMISE)
        {
            return Err(RunError::InvalidOperation("already a promise"));
        }
        let record = self.promises.alloc();
        self.objects.items[index as usize].promise = record;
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
    /// `release_host_promise`.
    pub(crate) fn new_host_promise(&mut self) -> Result<(Val, u32), RunError> {
        if self.promises.proto == Val::UNDEFINED {
            return Err(RunError::InvalidOperation("async host functions need the prelude's promises"));
        }
        let promise = self.new_promise()?;
        let slot = match self.promises.host_free.pop() {
            Some(slot) => {
                self.promises.host[slot as usize] = promise;
                slot
            }
            None => {
                self.promises.host.push(promise);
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

    /// `value[atom]` when reading it runs nothing: through data properties only. `None`
    /// when it meets an accessor, or for a value whose properties this does not read
    /// (a function).
    fn data_get(&mut self, value: Val, atom: u32) -> Option<Val> {
        let mut holder = match value.unpack() {
            V::Object(index) => index,
            V::Array(_) => match self.intrinsics[ARRAY_PROTO].unpack() {
                V::Object(index) => index,
                _ => return Some(Val::UNDEFINED),
            },
            _ => return None,
        };
        loop {
            let rec = *self.objects.get(holder)?;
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

    /// Whether SpeciesConstructor(`promise`, Promise) is `Promise` without running
    /// anything: its `constructor` is `Promise` through data properties, and
    /// `Promise[Symbol.species]` is still the original getter.
    fn plain_species(&mut self, promise: Val) -> bool {
        let class = self.promises.class;
        if self.data_get(promise, self.promises.constructor_atom) != Some(class) {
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
                        self.elements(pair).first() == Some(&self.promises.species_getter)
                    }
                    _ => false,
                }
            }
            _ => false,
        }
    }

    /// Writes `values` to the start of array `slots` (the prelude's `jobSlots`, three
    /// long).
    fn write_slots(&mut self, slots: u32, values: &[Val]) -> Result<(), RunError> {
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
    fn perform_then(&mut self, index: u32, reaction: Reaction) {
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

    /// `promiseThen(promise, onFulfilled, onRejected)`: `then` when nothing in it runs
    /// JavaScript: the derived promise; `undefined` for the prelude's slow path.
    pub(crate) fn promise_then(
        &mut self,
        promise: Val,
        on_fulfilled: Val,
        on_rejected: Val,
    ) -> Result<Val, RunError> {
        let Some(index) = self.promise_index(promise) else {
            return Ok(Val::UNDEFINED);
        };
        if !self.plain_species(promise) {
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
            resume: false,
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
            .ok_or(RunError::InvalidOperation("not a promise"))?;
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
            resume: false,
        };
        self.perform_then(index, reaction);
        Ok(())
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
        let first = rec.first.take();
        let rest = std::mem::take(&mut rec.rest);
        if state == REJECTED && !rec.handled {
            self.promises.rejected.push(promise);
        }
        let rejected = state == REJECTED;
        let jobs = &mut self.promises.jobs;
        for reaction in first.into_iter().chain(rest) {
            jobs.push_back(Job::Reaction {
                reaction,
                argument: value,
                rejected,
            });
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
        if !matches!(
            resolution.unpack(),
            V::Object(_) | V::Array(_) | V::Fn(_) | V::Closure(_)
        ) {
            self.promise_fulfill(promise, resolution);
            return true;
        }
        let Some(then) = self.data_get(resolution, self.promises.then_atom) else {
            return false;
        };
        if self.callable(then) {
            self.promises.jobs.push_back(Job::Thenable {
                promise,
                thenable: resolution,
                then,
            });
        } else {
            self.promise_fulfill(promise, resolution);
        }
        true
    }

    /// `promiseResolveWith(value)`: `Promise.resolve(value)` when it runs nothing;
    /// `undefined` for the prelude's slow path.
    pub(crate) fn promise_resolve_with(&mut self, value: Val) -> Result<Val, RunError> {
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

    /// `awaitValue(owner, value)`: Await's PromiseResolve(%Promise%, value) and
    /// PerformPromiseThen with a reaction that resumes `owner`'s task, when that runs
    /// nothing; false for the prelude's slow path.
    pub(crate) fn promise_await(&mut self, owner: Val, value: Val) -> Result<bool, RunError> {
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
                let promise = self.new_promise()?;
                if !self.promise_resolve(promise, value) {
                    return Ok(false);
                }
                promise
            }
        };
        self.await_promise(owner, promise)?;
        Ok(true)
    }

    /// `awaitPromise(owner, promise)`: PerformPromiseThen on `promise` (one of ours) with
    /// a reaction that resumes `owner`'s task.
    pub(crate) fn await_promise(&mut self, owner: Val, promise: Val) -> Result<(), RunError> {
        let index = self
            .promise_index(promise)
            .ok_or(RunError::InvalidOperation("not a promise"))?;
        self.perform_then(index, Reaction::resume(owner));
        Ok(())
    }

    pub(crate) fn enqueue_thenable(&mut self, promise: Val, thenable: Val, then: Val) {
        self.promises.jobs.push_back(Job::Thenable {
            promise,
            thenable,
            then,
        });
    }

    pub(crate) fn enqueue_callback(&mut self, f: Val) {
        self.promises.jobs.push_back(Job::Callback { f });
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
            return Err(RunError::InvalidOperation("nextJob needs an array"));
        };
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
                    if reaction.resume {
                        let mode = if rejected { RESUME_REJECTED } else { RESUME_FULFILLED };
                        self.write_slots(slots, &[reaction.derived, argument, Val::num(mode)])?;
                        let kind = if self.is_promise(reaction.derived) { JOB_RESUME } else { JOB_RESUME_GENERATOR };
                        return Ok(Val::num(kind));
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
                    self.promises.current = Some(reaction);
                    self.write_slots(slots, &[handler, argument])?;
                    return Ok(Val::num(JOB_HANDLER));
                }
                Job::Thenable {
                    promise,
                    thenable,
                    then,
                } => {
                    // The original `then` on a promise of ours, whose species is
                    // `Promise`: what it would do, with the resolving functions' steps
                    // as a reaction that passes the outcome on. The same ticks.
                    if then == self.promises.then
                        && let Some(index) = self.promise_index(thenable)
                        && self.plain_species(thenable)
                    {
                        self.perform_then(index, Reaction::forward(promise));
                        continue;
                    }
                    self.write_slots(slots, &[promise, thenable, then])?;
                    return Ok(Val::num(JOB_THENABLE));
                }
                Job::Callback { f } => {
                    self.write_slots(slots, &[f])?;
                    return Ok(Val::num(JOB_CALLBACK));
                }
            }
        }
        Ok(Val::num(JOB_NONE))
    }

    /// `nextUnhandled(slots)`: whether a rejected promise is still unhandled, its reason
    /// in `slots[0]`. Either way the list is emptied.
    pub(crate) fn next_unhandled(&mut self, slots: Val) -> Result<bool, RunError> {
        let rejected = std::mem::take(&mut self.promises.rejected);
        let reason = rejected.iter().find_map(|&promise| {
            let index = self.promise_index(promise)?;
            let rec = &self.promises.items[index as usize];
            (!rec.handled).then_some(rec.result)
        });
        let mut rejected = rejected;
        rejected.clear();
        self.promises.rejected = rejected;
        match (reason, slots.unpack()) {
            (Some(reason), V::Array(slots)) => {
                self.write_slots(slots, &[reason])?;
                Ok(true)
            }
            _ => Ok(false),
        }
    }
}
