//! Native module registration and TypeScript declarations.

use std::collections::BTreeMap;
use std::fmt::Write;
use std::marker::PhantomData;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::Thread;
use vela_vm::{Args, Host, Value, ValueRef};

pub trait IntoJs {
    const TS_TYPE: &'static str;
    fn into_js(self) -> Value;
}

impl IntoJs for () {
    const TS_TYPE: &'static str = "void";
    fn into_js(self) -> Value {
        Value::Undefined
    }
}

impl IntoJs for f64 {
    const TS_TYPE: &'static str = "number";
    fn into_js(self) -> Value {
        Value::Number(self)
    }
}

impl IntoJs for bool {
    const TS_TYPE: &'static str = "boolean";
    fn into_js(self) -> Value {
        Value::Boolean(self)
    }
}

impl IntoJs for Value {
    const TS_TYPE: &'static str = "unknown";
    fn into_js(self) -> Value {
        self
    }
}

impl IntoJs for String {
    const TS_TYPE: &'static str = "string";
    fn into_js(self) -> Value {
        Value::from(self.as_str())
    }
}

type Callback = dyn Fn(Args<'_>) -> Result<Value, String>;
type AsyncCallback = dyn for<'a> Fn(Args<'_>, Resolver<'a, Value>) -> Result<(), String>;

enum Call {
    Sync(Box<Callback>),
    Async(Box<AsyncCallback>),
}

struct Export {
    call: Call,
    /// The declared result type: for an async export, what its promise settles with.
    result: &'static str,
}

/// Work for the worker pool: runs off the loop's thread, and its result settles a promise.
pub type Task = Box<dyn FnOnce() -> Result<Value, String> + Send>;

/// What a [Resolver] sends the loop's thread, for the run it was made in.
pub enum Completion {
    /// Settle the promise in `slot`.
    Settle(Slot, Result<Value, String>),
    /// Run a task on the worker pool, then settle the promise in `slot` with its result.
    Spawn(Slot, Task),
}

/// A host promise: its slot in the heap's table, in the run that made it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot {
    pub run: u32,
    pub index: u32,
}

/// What the loop's thread shares with resolvers and interrupters, on other threads too.
/// Nothing locks: completions go through a channel the loop only ever drains with
/// `try_recv` (std's unbounded channel is a lock-free list then), and the loop sleeps
/// with `park`, woken by `unpark`.
struct Shared {
    sender: Sender<Completion>,
    /// The thread that made the registry, which runs its loop: the registry holds
    /// callbacks that are not `Send`, so it stays there.
    waker: Thread,
    interrupt: AtomicBool,
}

pub struct Registry {
    modules: BTreeMap<String, BTreeMap<String, u32>>,
    exports: Vec<Export>,
    shared: Shared,
    receiver: Receiver<Completion>,
    /// Counts runs, so that a completion from an earlier one is told apart.
    run: std::cell::Cell<u32>,
}

impl Default for Registry {
    fn default() -> Self {
        let (sender, receiver) = channel();
        Self {
            modules: BTreeMap::new(),
            exports: Vec::new(),
            shared: Shared {
                sender,
                waker: std::thread::current(),
                interrupt: AtomicBool::new(false),
            },
            receiver,
            run: std::cell::Cell::new(0),
        }
    }
}

/// Settles the promise an async host function returned, once. `Send`: it can move to
/// a thread that borrows the runtime (a scoped one). Dropping it unsettled rejects the
/// promise, so that nothing waits for it forever.
pub struct Resolver<'a, R = Value> {
    shared: &'a Shared,
    slot: Slot,
    settled: bool,
    result: PhantomData<fn(R)>,
}

impl<'a, R: IntoJs> Resolver<'a, R> {
    pub fn resolve(self, value: R) {
        self.settle(Ok(value));
    }

    /// Rejects the promise with an `Error` of `message`.
    pub fn reject(self, message: impl Into<String>) {
        self.settle(Err(message.into()));
    }

    pub fn settle(mut self, outcome: Result<R, String>) {
        self.send(Completion::Settle(self.slot, outcome.map(IntoJs::into_js)));
    }

    /// Runs `work` on the worker pool and settles the promise with what it returns.
    pub fn spawn_blocking(mut self, work: impl FnOnce() -> Result<R, String> + Send + 'static)
    where
        R: 'static,
    {
        let task: Task = Box::new(move || work().map(IntoJs::into_js));
        self.send(Completion::Spawn(self.slot, task));
    }

    fn send(&mut self, completion: Completion) {
        self.settled = true;
        // The receiver lives in the registry, which outlives every resolver.
        let _ = self.shared.sender.send(completion);
        self.shared.waker.unpark();
    }
}

impl<R> Drop for Resolver<'_, R> {
    fn drop(&mut self) {
        if !self.settled {
            let _ = self.shared.sender.send(Completion::Settle(
                self.slot,
                Err("the host dropped the promise's resolver without settling it".into()),
            ));
            self.shared.waker.unpark();
        }
    }
}

/// Stops a run from another thread: see [Registry::interrupter].
#[derive(Clone, Copy)]
pub struct Interrupter<'a> {
    shared: &'a Shared,
}

impl Interrupter<'_> {
    /// Asks the run to stop. Running JavaScript notices within a few thousand steps, a
    /// loop waiting for a timer or the host at once; the run fails with
    /// `RunError::Interrupted`.
    pub fn interrupt(&self) {
        self.shared.interrupt.store(true, Ordering::Relaxed);
        self.shared.waker.unpark();
    }
}

pub struct Module<'a> {
    names: &'a mut BTreeMap<String, u32>,
    exports: &'a mut Vec<Export>,
}

#[derive(Debug)]
pub struct RegistrationError(String);

impl std::fmt::Display for RegistrationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for RegistrationError {}

impl Registry {
    pub fn module(&mut self, name: impl Into<String>) -> Module<'_> {
        Module {
            names: self.modules.entry(name.into()).or_default(),
            exports: &mut self.exports,
        }
    }

    /// A handle that stops the run in progress, from any thread borrowing the registry.
    pub fn interrupter(&self) -> Interrupter<'_> {
        Interrupter { shared: &self.shared }
    }

    /// Whether an interrupt was asked for since [Registry::clear_interrupt].
    pub fn interrupt_requested(&self) -> bool {
        self.shared.interrupt.load(Ordering::Relaxed)
    }

    pub fn clear_interrupt(&self) {
        self.shared.interrupt.store(false, Ordering::Relaxed);
    }

    /// The next completion a resolver sent, without waiting.
    pub fn try_completion(&self) -> Option<Completion> {
        self.receiver.try_recv().ok()
    }

    /// Starts a new run: completions for earlier ones are no longer current.
    pub fn next_run(&self) {
        self.run.set(self.run.get().wrapping_add(1));
    }

    /// Whether `completion` is for the current run.
    pub fn is_current(&self, completion: &Completion) -> bool {
        let (Completion::Settle(slot, _) | Completion::Spawn(slot, _)) = completion;
        slot.run == self.run.get()
    }

    /// A resolver for the promise in `slot`.
    pub fn resolver(&self, slot: Slot) -> Resolver<'_, Value> {
        Resolver {
            shared: &self.shared,
            slot,
            settled: false,
            result: PhantomData,
        }
    }

    /// The names of the registered modules.
    pub fn names(&self) -> Vec<String> {
        self.modules.keys().cloned().collect()
    }

    pub fn declaration(&self, name: &str) -> Option<String> {
        let exports = self.modules.get(name)?;
        let mut output = format!("declare module {} {{\n", quote(name));
        for (index, (name, &id)) in exports.iter().enumerate() {
            let export = &self.exports[id as usize];
            let result = match export.call {
                Call::Sync(_) => export.result.to_string(),
                Call::Async(_) => format!("Promise<{}>", export.result),
            };
            writeln!(output, "  function __vela_{index}(arg: string): {result};").unwrap();
            writeln!(output, "  export {{ __vela_{index} as {} }};", quote(name)).unwrap();
        }
        output.push_str("}\n");
        Some(output)
    }
}

fn quote(text: &str) -> String {
    let mut output = String::from("\"");
    for ch in text.chars() {
        match ch {
            '"' | '\\' => {
                output.push('\\');
                output.push(ch);
            }
            ch if ch.is_control() || matches!(ch, '\u{2028}' | '\u{2029}') => {
                write!(output, "\\u{:04x}", ch as u32).unwrap()
            }
            ch => output.push(ch),
        }
    }
    output.push('"');
    output
}

/// Decodes UTF-16 for a callback. Strings up to 256 UTF-8 bytes are decoded on the
/// stack. Returns `None` for lone surrogates.
fn with_utf8<R>(units: &[u16], f: impl FnOnce(&str) -> R) -> Option<R> {
    let mut buffer = [0u8; 256];
    let mut len = 0;
    for ch in char::decode_utf16(units.iter().copied()) {
        let ch = ch.ok()?;
        if len + ch.len_utf8() > buffer.len() {
            let owned = String::from_utf16(units).ok()?;
            return Some(f(&owned));
        }
        len += ch.encode_utf8(&mut buffer[len..]).len();
    }
    Some(f(std::str::from_utf8(&buffer[..len]).expect("valid UTF-8")))
}

impl Module<'_> {
    /// Registers a native function accepting one string. The conversion rejects
    /// missing arguments, non-strings, and strings containing lone surrogates.
    /// Extra arguments are ignored, as they are for ordinary JS functions.
    pub fn function<R: IntoJs>(
        &mut self,
        name: impl Into<String>,
        callback: impl Fn(&str) -> R + 'static,
    ) -> Result<(), RegistrationError> {
        self.export(
            name.into(),
            Export {
                result: R::TS_TYPE,
                call: Call::Sync(Box::new(move |args| {
                    with_string(args, |value| callback(value).into_js())
                })),
            },
        )
    }

    /// Registers an async native function accepting one string, converted as for
    /// [Module::function]. Its caller gets a promise, which `callback` settles through
    /// the [Resolver], now or later: from another thread, or with
    /// [Resolver::spawn_blocking] on the worker pool. The promise keeps the event loop
    /// running until it is settled.
    pub fn async_function<R: IntoJs + 'static>(
        &mut self,
        name: impl Into<String>,
        callback: impl Fn(&str, Resolver<'_, R>) + 'static,
    ) -> Result<(), RegistrationError> {
        self.export(
            name.into(),
            Export {
                result: R::TS_TYPE,
                call: Call::Async(Box::new(move |args, resolver: Resolver<'_, Value>| {
                    let resolver = resolver.typed::<R>();
                    with_string(args, |value| callback(value, resolver))
                })),
            },
        )
    }

    fn export(&mut self, name: String, export: Export) -> Result<(), RegistrationError> {
        match self.names.entry(name) {
            std::collections::btree_map::Entry::Occupied(entry) => Err(RegistrationError(format!(
                "host export {} already registered",
                entry.key()
            ))),
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert(self.exports.len() as u32);
                self.exports.push(export);
                Ok(())
            }
        }
    }
}

impl<'a> Resolver<'a, Value> {
    fn typed<R>(mut self) -> Resolver<'a, R> {
        self.settled = true;
        Resolver {
            shared: self.shared,
            slot: self.slot,
            settled: false,
            result: PhantomData,
        }
    }
}

/// `f` with the first argument, which must be a string without lone surrogates.
fn with_string<T>(args: Args<'_>, f: impl FnOnce(&str) -> T) -> Result<T, String> {
    let Some(ValueRef::String(units)) = args.get(0) else {
        return Err("expected a string argument".into());
    };
    with_utf8(units, f).ok_or_else(|| "string contains a lone surrogate".into())
}

impl Host for Registry {
    fn resolve(&self, module: &str, export: &str) -> Option<u32> {
        self.modules.get(module)?.get(export).copied()
    }

    fn call(&self, id: u32, args: Args<'_>) -> Result<Value, String> {
        match &self.exports[id as usize].call {
            Call::Sync(call) => call(args),
            Call::Async(_) => Err("an async export called synchronously".into()),
        }
    }

    fn is_async(&self, id: u32) -> bool {
        matches!(self.exports[id as usize].call, Call::Async(_))
    }

    fn call_async(&self, id: u32, args: Args<'_>, slot: u32) -> Result<(), String> {
        match &self.exports[id as usize].call {
            Call::Async(call) => call(
                args,
                self.resolver(Slot {
                    run: self.run.get(),
                    index: slot,
                }),
            ),
            Call::Sync(_) => Err("not an async export".into()),
        }
    }

    fn interrupted(&self) -> bool {
        self.interrupt_requested()
    }
}
