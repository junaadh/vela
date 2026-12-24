//! Generators' own stacks (docs/async.md): a generator's frame moves to a stack of its own
//! at its first suspension, and each resumption swaps that stack in for the one that
//! resumed it, as a goroutine has its own stack. Nothing is copied after the first move.

use crate::value::Val;
use crate::{Catch, Frame};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TaskState {
    /// Suspended before its body ran (a generator before its first `next`).
    Start,
    /// Suspended at a `yield`.
    Suspended,
    /// Running: its stack is the VM's.
    Running,
    /// Its frame returned or threw.
    Done,
    /// Unused: on the free list.
    Free,
}

/// Caller receiver info saved on a task's first suspension (no property lookups).
#[derive(Clone, Copy)]
pub(crate) enum TaskReceiver {
    None,
    /// Direct `(this, callee)` from `CallThis`, `CallSpread`, `EachNext`, or `call_foreign`.
    Direct { this: Val, callee: Val },
    /// Raw `CallMethod`/`CallMethodSpread` state, resolved lazily if a trace is captured.
    Method {
        obj: Val,
        site_idx: u32,
        first_arg: Val,
        has_arg: bool,
        is_spread: bool,
    },
}

impl TaskReceiver {
    pub(crate) fn trace(&self, out: &mut Vec<Val>) {
        match *self {
            TaskReceiver::None => {}
            TaskReceiver::Direct { this, callee } => {
                out.push(this);
                out.push(callee);
            }
            TaskReceiver::Method { obj, first_arg, .. } => {
                out.push(obj);
                out.push(first_arg);
            }
        }
    }
}

/// Where a `for...of` over a generator goes on (see `Insn::StepNext`).
#[derive(Clone, Copy)]
pub(crate) struct Step {
    /// After a `yield`, whose value goes to this slot,
    pub dst: u16,
    pub value: u32,
    /// and after the end.
    pub done: u32,
}

/// A suspendable frame and the stack it runs on.
pub(crate) struct Task {
    /// Suspended: its stack, the frame at the bottom (`0..top`). Running: the stack of
    /// whoever resumed it, swapped out.
    pub regs: Vec<Val>,
    pub frames: Vec<Frame>,
    pub handlers: Vec<Catch>,
    /// Where `regs` is live up to: the frame's size, or the resumer's top.
    pub top: u32,
    /// Where it continues.
    pub pc: u32,
    /// Program whose bytecode contains the saved instruction.
    pub program_base: u32,
    /// Closure whose frame became the root at first suspension.
    pub closure: u64,
    /// Suspended: the `vm` realm its frame runs in. Running: that of the stack below.
    pub realm: Val,
    /// The slot that gets the value a resumption sends.
    pub dst: u16,
    pub state: TaskState,
    /// The object it belongs to (the generator): it lives as long as that.
    pub owner: u32,
    /// Running: where the resumption that runs it continues, and its result slot.
    pub resumer: Frame,
    /// Running: the frames of the stacks below it, for the call depth limit.
    pub depth: u32,
    /// An async generator's: resumed by its own modes and by `await`, never by a
    /// generator's `next`.
    pub asynchronous: bool,
    /// Running: resumed by the microtask loop, for an `await` of an async function.
    pub by_job: bool,
    /// For an async generator, its prelude state/queue record; for a sync generator
    /// being drained, the sink array (cleared on suspend/finish).
    pub data: Val,
    /// Running for a `for...of` that takes the value itself, not `{ value, done }`.
    pub step: Option<Step>,
    /// Caller receiver info saved at first suspension, for resumed and async stack traces.
    pub receiver: TaskReceiver,
}

impl Task {
    /// The values the collector must keep.
    pub(crate) fn live(&self) -> &[Val] {
        self.regs.get(..self.top as usize).unwrap_or_default()
    }

    /// Nothing runs on its stack any more.
    fn end(&mut self, state: TaskState) {
        self.state = state;
        self.top = 0;
        self.realm = Val::UNDEFINED;
        self.step = None;
        self.receiver = TaskReceiver::None;
        self.regs.clear();
        self.frames.clear();
        self.handlers.clear();
    }
}

/// Every task, by index, and the stacks finished ones left for reuse.
#[derive(Default)]
pub(crate) struct Tasks {
    pub items: Vec<Task>,
    free: Vec<u32>,
    spare: Vec<(Vec<Val>, Vec<Frame>, Vec<Catch>)>,
    /// The running tasks, innermost last.
    pub running: Vec<u32>,
}

impl Tasks {
    pub(crate) fn clear(&mut self) {
        self.items.clear();
        self.free.clear();
        self.running.clear();
    }

    /// A new task for `owner`, in state `Start`, with an empty stack.
    pub(crate) fn alloc(&mut self, owner: u32) -> u32 {
        if let Some(index) = self.free.pop() {
            // In place: an unused one is as [Self::release] left it.
            let task = &mut self.items[index as usize];
            task.owner = owner;
            task.state = TaskState::Start;
            if task.regs.capacity() == 0
                && let Some((regs, frames, handlers)) = self.spare.pop()
            {
                task.regs = regs;
                task.frames = frames;
                task.handlers = handlers;
            }
            return index;
        }
        let (regs, frames, handlers) = self.spare.pop().unwrap_or_default();
        self.items.push(Task {
            regs,
            frames,
            handlers,
            top: 0,
            pc: 0,
            program_base: 0,
            closure: 0,
            realm: Val::UNDEFINED,
            dst: 0,
            state: TaskState::Start,
            owner,
            resumer: Frame {
                closure: 0,
                ret_pc: 0,
                base: 0,
                top: 0,
                dst: 0,
                realm: Val::UNDEFINED,
            },
            depth: 0,
            asynchronous: false,
            by_job: false,
            data: Val::UNDEFINED,
            step: None,
            receiver: TaskReceiver::None,
        });
        (self.items.len() - 1) as u32
    }

    /// The task just resumed runs for `step`.
    #[cfg_attr(not(feature = "threaded"), allow(dead_code))]
    pub(crate) fn set_step(&mut self, step: Step) {
        if let Some(&index) = self.running.last() {
            self.items[index as usize].step = Some(step);
        }
    }

    /// Done: its stack goes back for reuse.
    pub(crate) fn finish(&mut self, index: u32) {
        let task = &mut self.items[index as usize];
        task.end(TaskState::Done);
        if !task.asynchronous {
            task.data = Val::UNDEFINED;
        }
        self.spare.push((std::mem::take(&mut task.regs), std::mem::take(&mut task.frames), std::mem::take(&mut task.handlers)));
    }

    /// Its owner is gone. What is left of its stack stays, for the next task here.
    pub(crate) fn release(&mut self, index: u32) {
        let task = &mut self.items[index as usize];
        task.end(TaskState::Free);
        task.asynchronous = false;
        task.by_job = false;
        task.data = Val::UNDEFINED;
        (task.pc, task.program_base, task.closure) = (0, 0, 0);
        self.free.push(index);
    }

    /// Bytes its stacks hold, for the heap limit.
    pub(crate) fn bytes(&self) -> usize {
        self.items
            .iter()
            // An unused one's is room to fill, not something held.
            .filter(|task| task.state != TaskState::Free)
            .map(|task| task.regs.capacity() * size_of::<Val>())
            .sum()
    }
}
