//! Node's event loop, run by the host: a [Run] goes through the phases in Node's order,
//! calling the prelude's `loopTurn` (through `vela_front::TURN`) for the timers and
//! check phases, and settling the promises of async host functions in the poll phase.
//!
//! Nothing locks. A [Resolver] sends its completion through a std channel that the loop
//! only drains with `try_recv`, and wakes the loop with `unpark`; the loop sleeps with
//! `park_timeout` until its next timer. The worker pool's threads are scoped to
//! [Run::run_until_idle], each with its own channel that it drains the same way.

use crate::{Completion, Cx, Error, FromJs, IntoArgs, IntoJs, Registry, Resolver, Rt, Task, Value};
use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use vela_vm::{Program, RunError};

/// What [Run::poll] leaves to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Poll {
    /// More is ready to run: poll again.
    Ready,
    /// Nothing to run until this time (the next timer), or until a resolver settles a
    /// promise (it unparks the loop's thread). `None`: no timer; only a resolver can.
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

/// What the prelude's `loopTurn` returns: immediates are queued...
const IMMEDIATES: u32 = 1;
/// ...and one of them keeps the loop alive.
const REFED_IMMEDIATES: u32 = 2;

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
    jobs: Vec<Job<'rt>>,
    /// The loop slept since it last took events: the next were not waiting for it.
    slept: bool,
}

/// A task for the worker pool, with the resolver its result settles.
pub struct Job<'rt> {
    task: Task,
    resolver: Resolver<'rt, ()>,
}

impl Job<'_> {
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
        let started = rt.vm()?.start(program, entry, &[], &rt.host, rt.limits);
        let mut run = Self::new(rt, program, false);
        if let Err(error) = started {
            run.recover(Box::new(error))?;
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
            jobs: Vec::new(),
            slept: false,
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

    /// What the program's entry returned (with what the loop did to it since).
    pub fn result(&self) -> Result<Value, Error> {
        Ok(self.rt.vm()?.result(self.program)?)
    }

    /// Runs the loop until nothing keeps the program alive, sleeping while it waits, with
    /// a detached worker pool for [Resolver::spawn_blocking] so early exits (`process.exit`
    /// or uncaught exceptions) return immediately without waiting on blocked syscalls.
    pub fn run_until_idle(&mut self) -> Result<(), Error> {
        let pool = Background::default();
        loop {
            let state = match self.poll() {
                Ok(state) => state,
                Err(error) => match self.recover(error) {
                    Ok(()) => Poll::Ready,
                    Err(error) => return Err(error),
                },
            };
            let jobs = std::mem::take(&mut self.jobs);
            if !jobs.is_empty() {
                pool.dispatch(jobs);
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
        let result = {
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
            vm.cx(self.program).root(result)?
        };
        let jobs = self.turn(2);
        let mut vm = self.rt.vm()?;
        let mut cx = vm.cx(self.program);
        let value = cx.rooted(result);
        cx.unroot(result);
        jobs?;
        Ok(R::from_js(&mut cx, value?)?)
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
            match self.phase {
                Phase::Timers => {
                    vela_host::loop_turned();
                    // Read the actual immediate count after entry and its jobs.
                    // An unref'ed callback alone must not start the first turn.
                    if self.first && self.turns {
                        self.turn(2)?;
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
                            self.exited = true;
                            vela_host::count_loop(|metrics| metrics.ended = Some(Instant::now()));
                            let code = self.call_turn(4)?;
                            self.rt.exit_code.set(Some(code as i32));
                        }
                        return Ok(Poll::Idle);
                    }
                    if self.first || self.rt.vm()?.next_timer().is_some_and(|d| d <= Instant::now()) {
                        self.turn(0)?;
                    }
                    self.first = false;
                    self.phase = Phase::Poll;
                }
                Phase::Poll => {
                    #[cfg(feature = "napi")]
                    if let Some(callback) = self.enter(|cx| vela_napi::threadsafe::ready(cx))? {
                        self.call::<crate::JsValue>(callback, ())?;
                        self.phase = Phase::Check;
                        continue;
                    }
                    // Node reads the signal pipe in the poll phase, and only while the
                    // loop would poll: a signal with nothing else pending waits. The
                    // prompt is still a live process, so the REPL hears them too.
                    #[cfg(feature = "node")]
                    if vela_node::has_signals() && (self.interactive || self.alive()?) {
                        vela_node::take_signals();
                    }
                    let settled = self.drain()?;
                    if settled {
                        self.turn(2)?;
                    }
                    if settled || self.left & IMMEDIATES != 0 || !self.alive()? {
                        self.phase = Phase::Check;
                        continue;
                    }
                    match self.rt.vm()?.next_timer() {
                        Some(deadline) if deadline <= Instant::now() => self.phase = Phase::Check,
                        deadline => {
                            self.slept = true;
                            return Ok(Poll::Wait(deadline));
                        }
                    }
                }
                Phase::Check => {
                    if self.left & IMMEDIATES != 0 {
                        self.turn(1)?;
                    }
                    self.phase = Phase::Timers;
                    if self.interactive && !self.alive()? {
                        return Ok(Poll::Idle);
                    }
                    return Ok(Poll::Ready);
                }
            }
        }
    }

    /// Whether a timer, an immediate or a host's unsettled promise keeps the loop going.
    fn alive(&self) -> Result<bool, Error> {
        let mut vm = self.rt.vm()?;
        // The prompt itself keeps the process alive, so unref'ed callbacks
        // can still run while the reader is waiting for the next line.
        #[cfg(feature = "napi")]
        if vela_napi::threadsafe::alive(&mut vm.cx(self.program)) {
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
                Completion::Spawn(slot, task) => self.jobs.push(Job {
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

/// Detached warm worker pool for blocking host tasks (`accept`, `read`, `wait`, etc.).
/// Workers stay alive briefly between tasks to avoid OS thread spawn/teardown churn,
/// and tasks can safely outlive the `Run` that dispatched them on early exit or REPL reset.
#[derive(Default)]
pub(crate) struct Background(Arc<BackgroundShared>);

#[derive(Default)]
struct BackgroundShared {
    queue: Mutex<BackgroundQueue>,
    wake: Condvar,
}

#[derive(Default)]
struct BackgroundQueue {
    pending: VecDeque<Box<dyn FnOnce() + Send>>,
    running: usize,
    idle: usize,
    closed: bool,
}

const MAX_WORKERS: usize = 64;
const WORKER_IDLE_TIMEOUT: Duration = Duration::from_secs(5);

impl Background {
    pub(crate) fn dispatch(&self, jobs: Vec<Job<'_>>) {
        let mut queue = self.0.queue.lock().unwrap();
        let mut to_spawn = 0usize;
        for job in jobs {
            queue.pending.push_back(Box::new(job.resolver.background_task(job.task)));
        }
        let needed = queue.pending.len().saturating_sub(queue.idle);
        if needed > 0 && queue.running < MAX_WORKERS {
            to_spawn = needed.min(MAX_WORKERS - queue.running);
            queue.running += to_spawn;
        }
        let wake_count = queue.pending.len().min(queue.idle);
        drop(queue);

        if wake_count == 1 {
            self.0.wake.notify_one();
        } else if wake_count > 1 {
            self.0.wake.notify_all();
        }

        for _ in 0..to_spawn {
            let shared = Arc::clone(&self.0);
            std::thread::spawn(move || loop {
                let task = {
                    let mut queue = shared.queue.lock().unwrap();
                    loop {
                        if let Some(task) = queue.pending.pop_front() {
                            break Some(task);
                        }
                        if queue.closed {
                            queue.running -= 1;
                            break None;
                        }
                        queue.idle += 1;
                        let (guard, timeout) =
                            shared.wake.wait_timeout(queue, WORKER_IDLE_TIMEOUT).unwrap();
                        queue = guard;
                        queue.idle -= 1;
                        if queue.pending.is_empty() && (queue.closed || timeout.timed_out()) {
                            queue.running -= 1;
                            break None;
                        }
                    }
                };
                let Some(task) = task else {
                    break;
                };
                task();
            });
        }
    }
}

impl Drop for Background {
    fn drop(&mut self) {
        // A finished run or cleared session has no consumer for queued work.
        let mut queue = self.0.queue.lock().unwrap();
        queue.closed = true;
        queue.pending.clear();
        drop(queue);
        self.0.wake.notify_all();
    }
}
