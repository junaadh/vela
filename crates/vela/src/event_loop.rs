//! Node's event loop, run by the host: a [Run] goes through the phases in Node's order,
//! calling the prelude's `loopTurn` (through `vela_front::TURN`) for the timers and
//! check phases, and settling the promises of async host functions in the poll phase.
//!
//! Nothing locks. A [Resolver] sends its completion through a std channel that the loop
//! only drains with `try_recv`, and wakes the loop; the loop sleeps in [crate::sleep_until]
//! until its next timer, a wake or a socket that is ready. The worker pool's threads are scoped to
//! [Run::run_until_idle], each with its own channel that it drains the same way.

use crate::{Completion, Cx, Error, FromJs, IntoArgs, IntoJs, Registry, Resolver, Rt, Task, Value};
#[cfg(feature = "napi")]
use vela_napi::uv;
use vela_vm::{Instant, Program, Root, RunError};

/// What [Run::poll] leaves to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Poll {
    /// More is ready to run: poll again.
    Ready,
    /// Nothing to run until this time (the next timer), or until a resolver settles a
    /// promise or a socket is ready: sleep with [crate::sleep_until]. `None`: no timer.
    Wait(Option<Instant>),
    /// Nothing keeps the program alive: the run is done.
    Idle,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Timers,
    Poll,
    Check,
}

/// The most calls an addon's callbacks take before the loop goes on, as Node's.
#[cfg(feature = "napi")]
const MAX_ADDON_CALLS: usize = 1000;

/// What the prelude's `loopTurn` returns: immediates are queued...
const IMMEDIATES: u32 = 1;
/// ...and one of them keeps the loop alive.
const REFED_IMMEDIATES: u32 = 2;
/// Native ones are queued.
const NATIVE_IMMEDIATES: u32 = 4;

/// A program started by [Rt::start], with its event loop to run.
pub struct Run<'rt> {
    rt: &'rt Rt,
    program: &'rt Program,
    /// The program has the prelude, so a loop (`TURN`).
    turns: bool,
    phase: Phase,
    interactive: bool,
    first: bool,
    /// What the last turn left (`IMMEDIATES`, `REFED_IMMEDIATES`).
    left: u32,
    /// The loop ran out of work and ran 'exit' (phase 4 of `loopTurn`).
    exited: bool,
    /// An 'uncaughtException' listener handled a throw.
    handled: bool,
    /// The timers phase did not end: a throw left it, and it runs again.
    timer_threw: bool,
    jobs: Vec<Job<'rt>>,
    /// The loop slept since it last took events: the next were not waiting for it.
    slept: bool,
    /// The poll phase asked the kernel which sockets are ready.
    #[cfg(feature = "node")]
    looked: bool,
}

/// A task for the worker pool, with the resolver its result settles.
pub struct Job<'rt> {
    threads: vela_host::Threads,
    task: Task,
    resolver: Resolver<'rt, ()>,
}

impl Job<'_> {
    /// The task as work for pools that may outlive the run.
    pub(crate) fn detach(self) -> (vela_host::Threads, vela_host::Work) {
        (self.threads, self.resolver.background_task(self.task))
    }

    /// Runs the task, on any thread, and settles its promise.
    pub fn run(self) {
        let settle = (self.task)();
        vela_host::settle_task(self.resolver, settle);
    }
}

impl<'rt> Run<'rt> {
    pub(crate) fn start(rt: &'rt Rt, program: &'rt Program, entry: &str) -> Result<Self, Error> {
        rt.host.clear_interrupt();
        // Resolvers of an earlier run send completions that this one ignores.
        rt.host.next_run();
        rt.exit_code.set(None);
        if let Some(modules) = program.kept() {
            rt.runtime_loader.borrow().starts(modules);
        }
        #[cfg(feature = "node")]
        vela_node::reached(vela_node::Milestone::Environment);
        let started = rt.vm()?.start(program, entry, &[], &rt.host, rt.limits);
        let mut run = Self::new(rt, program, false);
        // Node runs a worker's program when its loop polls, so the check phase comes next.
        #[cfg(feature = "node")]
        if vela_node::in_worker() {
            run.phase = Phase::Check;
            vela_host::loop_turned();
        }
        if let Err(error) = started {
            run.recover(Box::new(error))?;
        } else if run.phase == Phase::Check && run.turns {
            run.turn(2).or_else(|error| run.recover(error))?;
        }
        Ok(run)
    }

    pub(crate) fn new(rt: &'rt Rt, program: &'rt Program, interactive: bool) -> Self {
        let turns = program.has_function(vela_front::TURN);
        Run {
            rt,
            program,
            turns,
            phase: Phase::Timers,
            interactive,
            first: !interactive,
            left: if interactive && turns { IMMEDIATES } else { 0 },
            // An idle prompt is still a live process. Skip beforeExit and exit.
            exited: interactive,
            handled: false,
            timer_threw: false,
            jobs: Vec::new(),
            slept: false,
            #[cfg(feature = "node")]
            looked: false,
        }
    }

    /// A throw nothing caught, as Node takes one: its 'uncaughtException' listeners may
    /// handle it, and then the loop goes on; else 'exit' is emitted (the exit code is
    /// [Rt::exit_code]) and the run fails with the error. Other errors (a limit, an
    /// interrupt, `process.exit`) end the run as they are.
    fn recover(&mut self, error: Error) -> Result<(), Error> {
        let uncaught = |error: &RunError| match error {
            RunError::Traced { error, .. } => matches!(**error, RunError::Uncaught { .. }),
            error => matches!(error, RunError::Uncaught { .. }),
        };
        if !self.turns || self.exited || !error.downcast_ref::<RunError>().is_some_and(uncaught) {
            return Err(error);
        }
        free_dropped(&mut *self.rt.vm()?, self.program);
        let args = [Value::Number(5.0), Value::Boolean(self.first)];
        let code = self.rt.vm()?.call_with_uncaught(self.program, vela_front::TURN, &args, &self.rt.host, self.rt.limits)?;
        match code {
            Value::Number(code) if code < 0.0 => {
                // The turn that threw gave no count, and the callback may have queued
                // immediates before it threw: the next check phase tells.
                self.left = IMMEDIATES | REFED_IMMEDIATES;
                self.handled = true;
                Ok(())
            }
            code => {
                let mut error = error;
                if let Some(report) = self.rt.vm()?.take_uncaught_report()
                    && let Some(run) = error.downcast_mut::<RunError>()
                {
                    run.use_report(report);
                }
                self.exited = true;
                self.rt.exit_code.set(Some(match code {
                    Value::Number(code) => code as i32,
                    _ => 1,
                }));
                Err(error)
            }
        }
    }

    /// Runs the job queues, without going on to the loop's phases: for a host that calls
    /// into the program ([Run::call]) and otherwise leaves it as it is.
    pub fn run_jobs(&mut self) -> Result<(), Error> {
        self.turn(2)
    }

    /// Whether a top-level `await` of the program still waits.
    pub fn unsettled(&self) -> Result<bool, Error> {
        Ok(self.rt.vm()?.entry_unsettled(self.program))
    }

    /// The error that ended the program, once it is not [Run::unsettled].
    pub fn ended(&self) -> Result<(), Error> {
        Ok(self.rt.vm()?.ended(self.program)?)
    }

    /// What the program's entry returned (with what the loop did to it since).
    pub fn result(&self) -> Result<Value, Error> {
        match self.rt.vm()?.result(self.program) {
            // A listener handled what ended the entry, which gave nothing then.
            Err(RunError::Uncaught { .. }) if self.handled => Ok(Value::Undefined),
            result => Ok(result?),
        }
    }

    /// Runs the loop until nothing keeps the program alive, sleeping while it waits, with
    /// detached worker pools for [Resolver::spawn_blocking] so early exits (`process.exit`
    /// or uncaught exceptions) return immediately without waiting on blocked syscalls.
    pub fn run_until_idle(&mut self) -> Result<(), Error> {
        let before = self.rt.host.run_work(true);
        let ended = self.run_to_end();
        if !before {
            self.rt.host.run_work(false);
        }
        ended
    }

    fn run_to_end(&mut self) -> Result<(), Error> {
        loop {
            let state = match self.poll() {
                Ok(state) => state,
                Err(error) => match self.recover(error) {
                    Ok(()) => Poll::Ready,
                    Err(error) => return Err(error),
                },
            };
            // Those asked for before the loop ran by itself.
            for job in std::mem::take(&mut self.jobs) {
                let (threads, work) = job.detach();
                self.rt.host.submit(threads, work);
            }
            if let Poll::Wait(_) = state {
                self.rt.save_code(false);
            }
            match state {
                Poll::Idle => return Ok(()),
                Poll::Ready => {}
                Poll::Wait(deadline) => vela_host::sleep_until(deadline),
            }
        }
    }

    /// `f` with access to the heap between turns: handles from `cx` are good until
    /// JavaScript runs again (keep a value longer with [crate::Persistent]).
    pub fn enter<R>(&mut self, f: impl FnOnce(&mut Cx<'_>) -> R) -> Result<R, Error> {
        let mut vm = self.rt.vm()?;
        free_dropped(&mut vm, self.program);
        Ok(f(&mut vm.cx(self.program)))
    }

    /// Calls the JavaScript function `function` (a [crate::Function] handle, or a
    /// [crate::Persistent] of one) with `args`, a tuple, then runs the job queues, as
    /// Node does after a callback from its loop. A throw nothing caught is the error.
    pub fn call<R: FromJs>(&mut self, function: impl IntoJs, args: impl IntoArgs) -> Result<R, Error> {
        let result = self.apply(function, args)?;
        let jobs = self.turn(2);
        let result = self.returned(result);
        jobs?;
        result
    }

    /// Calls `function`: its result, for [Run::returned].
    fn apply(&mut self, function: impl IntoJs, args: impl IntoArgs) -> Result<Root, Error> {
        let mut vm = self.rt.vm()?;
        free_dropped(&mut vm, self.program);
        let (function, this, args) = {
            let mut cx = vm.cx(self.program);
            let function = function.into_js(&mut cx)?;
            let args = args.into_args(&mut cx)?;
            (function, cx.undefined(), args)
        };
        let result = vm.call_function(
            self.program,
            vela_front::APPLY,
            function,
            this,
            &args,
            &self.rt.host,
            self.rt.limits,
        )?;
        // Kept while the job queues run.
        Ok(vm.cx(self.program).root(result)?)
    }

    fn returned<R: FromJs>(&mut self, result: Root) -> Result<R, Error> {
        let mut vm = self.rt.vm()?;
        let mut cx = vm.cx(self.program);
        let value = cx.rooted(result);
        cx.unroot(result);
        Ok(R::from_js(&mut cx, value?)?)
    }

    /// Does what this thread is asked for by another process, or by `--process-timeout`, while no
    /// script runs. The library's functions for it run without the job queues.
    #[cfg(feature = "node")]
    fn attend(&mut self) -> Result<(), Error> {
        if vela_node::in_worker()
            && let Some((answer, asked)) = self.enter(vela_node::idle_request)?
        {
            let result = self.apply(answer, (asked,))?;
            self.returned::<crate::JsValue>(result)?;
        }
        if vela_node::process_timeout::takes_over() {
            let kept = match self.enter(vela_node::report::tells_kept)? {
                Some(function) => self.apply(function, ()).and_then(|kept| self.returned(kept)).unwrap_or_default(),
                None => Default::default(),
            };
            let (host, limit) = (&self.rt.host, self.rt.limits.heap_bytes);
            self.enter(|cx| vela_node::process_timeout::tell(cx, host, &[], kept, limit))?;
            return Err(Box::new(RunError::Interrupted));
        }
        Ok(())
    }

    /// Tasks resolvers handed to the worker pool, for a host that runs the loop with
    /// [Run::poll]: run each ([Job::run]) on a thread of its own.
    pub fn take_jobs(&mut self) -> Vec<Job<'rt>> {
        std::mem::take(&mut self.jobs)
    }

    /// Runs the loop until it has to wait: a phase or more, never sleeping. Node's order:
    /// the timers due, then the poll phase (the promises resolvers settled, and their
    /// reactions), then the check phase (immediates).
    pub fn poll(&mut self) -> Result<Poll, Error> {
        loop {
            if self.rt.host.interrupt_requested() {
                return Err(Box::new(RunError::Interrupted));
            }
            #[cfg(feature = "node")]
            self.attend()?;
            match self.phase {
                Phase::Timers => {
                    vela_host::loop_turned();
                    // Read the actual immediate count after entry and its jobs.
                    // An unref'ed callback alone must not start the first turn.
                    if self.first && self.turns && !self.timer_threw {
                        self.turn(2)?;
                        // Node's native immediates run once even if nothing keeps the loop.
                        if self.left & NATIVE_IMMEDIATES != 0 {
                            self.turn(7)?;
                        }
                    }
                    if !self.alive()? {
                        if self.turns && !self.exited {
                            // Node's 'beforeExit': its listeners may queue more work, and
                            // then the loop goes on.
                            self.turn(3)?;
                            if self.alive()? {
                                continue;
                            }
                            // Node's 'exit': what it gives is the process's exit code.
                            vela_host::count_loop(|metrics| metrics.ended = Some(Instant::now()));
                            let unsettled = self.rt.vm()?.entry_unsettled(self.program);
                            // A listener that throws is an uncaught throw as any: 'exit' is not
                            // emitted again when that is handled, and the code is given then.
                            let code = loop {
                                match self.call_turn_with(4, Value::Boolean(unsettled)) {
                                    Ok(code) => break code,
                                    Err(error) => self.recover(error)?,
                                }
                            };
                            self.exited = true;
                            self.rt.exit_code.set(Some(code as i32));
                        }
                        return Ok(Poll::Idle);
                    }
                    #[cfg(feature = "node")]
                    vela_node::loop_delay::timers();
                    // Those of addons that are due before the program's.
                    #[cfg(feature = "napi")]
                    {
                        let due = self.rt.vm()?.next_timer();
                        if due.is_some() {
                            self.addon_phase(uv::Phase::Timers(due))?;
                        }
                    }
                    if self.first || self.timer_threw || self.rt.vm()?.next_timer().is_some_and(|d| d <= Instant::now()) {
                        #[cfg(feature = "node")]
                        let _timers = vela_node::process_timeout::Timers::run();
                        // The phase runs again after a throw, until it ends without one.
                        self.timer_threw = true;
                        self.turn(0)?;
                        self.timer_threw = false;
                    }
                    #[cfg(feature = "napi")]
                    for phase in [uv::Phase::Timers(None), uv::Phase::Idle, uv::Phase::Prepare] {
                        self.addon_phase(phase)?;
                    }
                    self.first = false;
                    #[cfg(feature = "node")]
                    self.monitor_poll()?;
                    self.phase = Phase::Poll;
                }
                Phase::Poll => {
                    #[cfg(feature = "napi")]
                    let called = {
                        let mut called = 0;
                        while called < MAX_ADDON_CALLS
                            && let Some(callback) = self.enter(|cx| vela_napi::ready(cx))?
                        {
                            self.call::<crate::JsValue>(callback, ())?;
                            called += 1;
                        }
                        self.addon_phase(uv::Phase::Poll)? || called > 0
                    };
                    // Finalizers run in the check phase.
                    #[cfg(feature = "napi")]
                    let called = called || self.enter(|cx| vela_napi::finalizing(cx))?.is_some();
                    #[cfg(not(feature = "napi"))]
                    let called = false;
                    // V8 posts these to the platform's queue, which wakes the loop.
                    let finalized = self.finalized()?;
                    if finalized {
                        self.turn(6)?;
                    }
                    // Node reads the signal pipe in the poll phase, and only while the
                    // loop would poll: a signal with nothing else pending waits. The
                    // prompt is still a live process, so the REPL hears them too.
                    #[cfg(feature = "node")]
                    if vela_node::has_signals() && (self.interactive || self.alive()?) {
                        vela_node::take_signals();
                    }
                    let served = self.serve_streams()?;
                    let settled = self.drain()?;
                    if settled {
                        self.turn(2)?;
                    }
                    if settled || called || served || finalized || self.left & IMMEDIATES != 0 || !self.alive()? {
                        self.look_at_streams()?;
                        self.phase = Phase::Check;
                        continue;
                    }
                    let deadline = self.rt.vm()?.next_timer();
                    #[cfg(feature = "napi")]
                    let deadline = match uv::wakes() {
                        // The addons' idle handles have the loop go round.
                        (true, _) => Some(Instant::now()),
                        (false, until) => deadline.into_iter().chain(until).min(),
                    };
                    #[cfg(feature = "node")]
                    let deadline = deadline.into_iter().chain(vela_node::loop_delay::next()).min();
                    #[cfg(feature = "node")]
                    let deadline = if vela_node::net::wakes() { Some(Instant::now()) } else { deadline };
                    match deadline {
                        Some(deadline) if deadline <= Instant::now() => {
                            self.look_at_streams()?;
                            self.phase = Phase::Check;
                        }
                        deadline => {
                            self.slept = true;
                            #[cfg(feature = "napi")]
                            uv::sleeps();
                            #[cfg(feature = "node")]
                            {
                                self.looked = true;
                            }
                            return Ok(Poll::Wait(deadline));
                        }
                    }
                }
                Phase::Check => {
                    #[cfg(feature = "node")]
                    vela_node::loop_delay::check();
                    if self.turns && self.rt.vm()?.has_collections() {
                        self.turn(10)?;
                    }
                    #[cfg(feature = "napi")]
                    while let Some(finalize) = self.enter(|cx| vela_napi::finalizing(cx))? {
                        self.call::<crate::JsValue>(finalize, ())?;
                    }
                    #[cfg(feature = "napi")]
                    self.addon_phase(uv::Phase::Check)?;
                    if self.left & IMMEDIATES != 0 {
                        self.turn(1)?;
                    }
                    #[cfg(feature = "node")]
                    if vela_node::net::closing() {
                        self.turn(9)?;
                    }
                    #[cfg(feature = "napi")]
                    self.addon_phase(uv::Phase::Closing)?;
                    self.phase = Phase::Timers;
                    if self.interactive && !self.alive()? {
                        return Ok(Poll::Idle);
                    }
                    return Ok(Poll::Ready);
                }
            }
        }
    }

    /// Tells the event loop's monitors for how long it may poll.
    #[cfg(feature = "node")]
    fn monitor_poll(&mut self) -> Result<(), Error> {
        if !vela_node::loop_delay::watched() {
            return Ok(());
        }
        let until = self.rt.vm()?.next_timer().into_iter().chain(vela_node::loop_delay::next()).min();
        let immediates = self.left & REFED_IMMEDIATES != 0;
        vela_node::loop_delay::prepare(if immediates {
            Some(std::time::Duration::ZERO)
        } else {
            until.map(|until| until.saturating_duration_since(Instant::now()))
        });
        Ok(())
    }

    /// Calls back for the sockets found ready: whether there were some.
    fn serve_streams(&mut self) -> Result<bool, Error> {
        #[cfg(feature = "node")]
        if vela_node::net::begin(self.slept) {
            self.turn(8)?;
            return Ok(true);
        }
        Ok(false)
    }

    /// The loop goes on without sleeping: serves the sockets that are ready by now, unless the
    /// kernel was asked in this phase already.
    fn look_at_streams(&mut self) -> Result<(), Error> {
        #[cfg(feature = "node")]
        if !std::mem::take(&mut self.looked) {
            vela_sys::poller::look();
            self.serve_streams()?;
        }
        Ok(())
    }

    /// Calls what addons' libuv handles have due in `phase`: whether there was something.
    #[cfg(feature = "napi")]
    fn addon_phase(&mut self, phase: uv::Phase) -> Result<bool, Error> {
        if !uv::begin(phase) {
            return Ok(false);
        }
        while let Some(callback) = self.enter(|cx| uv::next(cx))? {
            self.call::<crate::JsValue>(callback, ())?;
        }
        Ok(true)
    }

    /// Whether callbacks of `FinalizationRegistry`s wait.
    fn finalized(&self) -> Result<bool, Error> {
        Ok(self.turns && self.rt.vm()?.has_finalized())
    }

    /// Whether a timer, an immediate or a host's unsettled promise keeps the loop going.
    fn alive(&self) -> Result<bool, Error> {
        // They run before the program ends, as Node drains the platform's queue.
        if !self.exited && self.finalized()? {
            return Ok(true);
        }
        let mut vm = self.rt.vm()?;
        // The prompt itself keeps the process alive, so unref'ed callbacks
        // can still run while the reader is waiting for the next line.
        #[cfg(feature = "napi")]
        if vela_napi::alive(&mut vm.cx(self.program)) {
            return Ok(true);
        }
        #[cfg(feature = "node")]
        if vela_node::net::alive() {
            return Ok(true);
        }
        if self.interactive && (self.left & IMMEDIATES != 0 || vm.next_timer().is_some()) {
            return Ok(true);
        }
        let host_keeps_alive = vm.pending_host_promises() as i64 > i64::from(vm.unref_host_ops());
        Ok(vm.timers_alive() || self.left & REFED_IMMEDIATES != 0 || host_keeps_alive)
    }

    fn turn(&mut self, phase: u8) -> Result<(), Error> {
        if !self.turns {
            free_dropped(&mut *self.rt.vm()?, self.program);
            return Ok(());
        }
        self.left = self.call_turn(phase)? as u32;
        Ok(())
    }

    /// Calls the prelude's `loopTurn` for `phase`: what it returns.
    fn call_turn(&mut self, phase: u8) -> Result<f64, Error> {
        self.call_turn_with(phase, Value::Undefined)
    }

    /// Calls the prelude's `loopTurn` for `phase`, with `thrown`: what it returns.
    fn call_turn_with(&mut self, phase: u8, thrown: Value) -> Result<f64, Error> {
        free_dropped(&mut *self.rt.vm()?, self.program);
        let args = [Value::Number(phase.into()), Value::Boolean(self.first), thrown];
        let value = self.rt.vm()?.call_in_run(
            self.program,
            vela_front::TURN,
            &args,
            &self.rt.host,
            self.rt.limits,
        )?;
        Ok(match value {
            Value::Number(value) => value,
            _ => 0.0,
        })
    }

    /// Takes what resolvers sent: settles promises, and keeps tasks for the pool.
    /// Whether it settled any.
    fn drain(&mut self) -> Result<bool, Error> {
        let host: &'rt Registry = &self.rt.host;
        let mut settled = false;
        let slept = std::mem::take(&mut self.slept);
        while let Some(completion) = host.try_completion() {
            vela_host::count_loop(|metrics| {
                metrics.events += 1;
                metrics.waiting += u64::from(!slept);
            });
            match completion {
                completion if !host.is_current(&completion) => {}
                Completion::Settle(slot, outcome) => {
                    self.rt.vm()?.settle_with(self.program, slot.index, outcome)?;
                    settled = true;
                }
                Completion::Spawn(slot, threads, task) => self.jobs.push(Job {
                    threads,
                    task,
                    resolver: host.resolver(slot),
                }),
                Completion::Resume(_, resume) => resume(),
                Completion::Poll(future) => {
                    if let Some((slot, settle)) = host.poll_future(future.index) {
                        self.rt.vm()?.settle_with(self.program, slot.index, settle)?;
                        settled = true;
                    }
                }
            }
        }
        Ok(settled)
    }
}

/// Frees the roots of [crate::Persistent]s dropped on this thread.
fn free_dropped(vm: &mut vela_vm::Vm, program: &Program) {
    let dropped = vela_host::take_dropped(vm.id());
    if !dropped.is_empty() {
        let mut cx = vm.cx(program);
        for root in dropped {
            cx.unroot(root);
        }
    }
}
