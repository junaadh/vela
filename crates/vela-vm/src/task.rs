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
    /// Caller receiver info saved at first suspension, for resumed and async stack traces.
    pub receiver: TaskReceiver,
}

impl Task {
    /// The values the collector must keep.
    pub(crate) fn live(&self) -> &[Val] {
        self.regs.get(..self.top as usize).unwrap_or_default()
    }
}

/// Every task, by index, and the stacks finished ones left for reuse.
#[derive(Default)]
pub(crate) struct Tasks {
    pub items: Vec<Task>,
    free: Vec<u32>,
    spare: Vec<(Vec<Val>, Vec<Catch>)>,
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
        let (regs, handlers) = self.spare.pop().unwrap_or_default();
        let task = Task {
            regs,
            frames: Vec::new(),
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
            receiver: TaskReceiver::None,
        };
        match self.free.pop() {
            Some(index) => {
                self.items[index as usize] = task;
                index
            }
            None => {
                self.items.push(task);
                (self.items.len() - 1) as u32
            }
        }
    }

    /// Done: its stack goes back for reuse.
    pub(crate) fn finish(&mut self, index: u32) {
        let task = &mut self.items[index as usize];
        task.state = TaskState::Done;
        task.top = 0;
        task.realm = Val::UNDEFINED;
        task.receiver = TaskReceiver::None;
        if !task.asynchronous {
            task.data = Val::UNDEFINED;
        }
        task.frames.clear();
        let mut regs = std::mem::take(&mut task.regs);
        regs.clear();
        let mut handlers = std::mem::take(&mut task.handlers);
        handlers.clear();
        self.spare.push((regs, handlers));
    }

    /// Its owner is gone.
    pub(crate) fn release(&mut self, index: u32) {
        if self.items[index as usize].state != TaskState::Done {
            self.finish(index);
        }
        self.items[index as usize].state = TaskState::Free;
        self.items[index as usize].data = Val::UNDEFINED;
        self.free.push(index);
    }

    /// Bytes its stacks hold, for the heap limit.
    pub(crate) fn bytes(&self) -> usize {
        self.items
            .iter()
            .map(|task| task.regs.capacity() * size_of::<Val>())
            .sum()
    }
}
