//! Node's event loop, run by the host: a [Run] goes through the phases in Node's order,
//! calling the prelude's `loopTurn` (through `vela_front::TURN`) for the timers and
//! check phases, and settling the promises of async host functions in the poll phase.
//!
//! Nothing locks. A [Resolver] sends its completion through a std channel that the loop
//! only drains with `try_recv`, and wakes the loop with `unpark`; the loop sleeps with
//! `park_timeout` until its next timer. The worker pool's threads are scoped to
//! [Run::run_until_idle], each with its own channel that it drains the same way.

use crate::{Completion, Cx, Error, FromJs, IntoArgs, IntoJs, Registry, Resolver, Rt, Task, Value};
use std::sync::mpsc::{Sender, TryRecvError, channel};
use std::thread::{Scope, ScopedJoinHandle};
use std::time::Instant;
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
    first: bool,
    /// What the last turn left (`IMMEDIATES`, `REFED_IMMEDIATES`).
    left: u32,
    jobs: Vec<Job<'rt>>,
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
        rt.vm()?.start(program, entry, &[], &rt.host, rt.limits)?;
        let turns = program.has_function(vela_front::TURN);
        Ok(Run {
            rt,
            program,
            turns,
            phase: Phase::Timers,
            first: true,
            // The main module may have queued immediates: the first turn tells.
            left: if turns { IMMEDIATES | REFED_IMMEDIATES } else { 0 },
            jobs: Vec::new(),
        })
    }

    /// What the program's entry returned (with what the loop did to it since).
    pub fn result(&self) -> Result<Value, Error> {
        Ok(self.rt.vm()?.result(self.program)?)
    }

    /// Runs the loop until nothing keeps the program alive, sleeping while it waits, with
    /// a worker pool for [Resolver::spawn_blocking]. Its threads end with the loop, after
    /// the tasks they were given.
    pub fn run_until_idle(&mut self) -> Result<(), Error> {
        std::thread::scope(|scope| {
            let mut pool = Pool::new(scope);
            let outcome = loop {
                let state = match self.poll() {
                    Ok(state) => state,
                    Err(error) => break Err(error),
                };
                for job in self.jobs.drain(..) {
                    pool.dispatch(job);
                }
                match state {
                    Poll::Idle => break Ok(()),
                    Poll::Ready => {}
                    Poll::Wait(Some(deadline)) => {
                        let now = Instant::now();
                        if deadline > now {
                            std::thread::park_timeout(deadline - now);
                        }
                    }
                    Poll::Wait(None) => std::thread::park(),
                }
            };
            pool.stop();
            outcome
        })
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
                    if !self.alive()? {
                        return Ok(Poll::Idle);
                    }
                    self.turn(0)?;
                    self.first = false;
                    self.phase = Phase::Poll;
                }
                Phase::Poll => {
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
                        deadline => return Ok(Poll::Wait(deadline)),
                    }
                }
                Phase::Check => {
                    if self.left & IMMEDIATES != 0 {
                        self.turn(1)?;
                    }
                    self.phase = Phase::Timers;
                    return Ok(Poll::Ready);
                }
            }
        }
    }

    /// Whether a timer, an immediate or a host's unsettled promise keeps the loop going.
    fn alive(&self) -> Result<bool, Error> {
        let vm = self.rt.vm()?;
        Ok(
            vm.timers_alive()
                || self.left & REFED_IMMEDIATES != 0
                || vm.pending_host_promises() > 0,
        )
    }

    fn turn(&mut self, phase: u8) -> Result<(), Error> {
        free_dropped(&mut *self.rt.vm()?, self.program);
        if !self.turns {
            return Ok(());
        }
        let args = [Value::Number(phase.into()), Value::Boolean(self.first)];
        let left = self.rt.vm()?.call_in_run(
            self.program,
            vela_front::TURN,
            &args,
            &self.rt.host,
            self.rt.limits,
        )?;
        self.left = match left {
            Value::Number(left) => left as u32,
            _ => 0,
        };
        Ok(())
    }

    /// Takes what resolvers sent: settles promises, and keeps tasks for the pool.
    /// Whether it settled any.
    fn drain(&mut self) -> Result<bool, Error> {
        let host: &'rt Registry = &self.rt.host;
        let mut settled = false;
        while let Some(completion) = host.try_completion() {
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

/// The worker pool: threads started as tasks come (at most `WORKERS`, as libuv's
/// default), each parked until the loop hands it a task through its own channel.
struct Pool<'scope, 'env: 'scope, 'rt: 'env> {
    scope: &'scope Scope<'scope, 'env>,
    workers: Vec<(Sender<Job<'rt>>, ScopedJoinHandle<'scope, ()>)>,
    next: usize,
}

const WORKERS: usize = 4;

impl<'scope, 'env, 'rt> Pool<'scope, 'env, 'rt> {
    fn new(scope: &'scope Scope<'scope, 'env>) -> Self {
        Pool {
            scope,
            workers: Vec::new(),
            next: 0,
        }
    }

    fn dispatch(&mut self, job: Job<'rt>) {
        if self.workers.len() < WORKERS && self.next == self.workers.len() {
            let (sender, receiver) = channel::<Job<'rt>>();
            let handle = self.scope.spawn(move || {
                loop {
                    match receiver.try_recv() {
                        Ok(job) => job.run(),
                        Err(TryRecvError::Empty) => std::thread::park(),
                        Err(TryRecvError::Disconnected) => break,
                    }
                }
            });
            self.workers.push((sender, handle));
        }
        let (sender, handle) = &self.workers[self.next];
        let _ = sender.send(job);
        handle.thread().unpark();
        self.next = (self.next + 1) % WORKERS;
    }

    /// Lets the workers end once their channels are empty.
    fn stop(self) {
        for (sender, handle) in self.workers {
            drop(sender);
            handle.thread().unpark();
        }
    }
}
