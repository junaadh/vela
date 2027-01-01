//! Which of a program's functions can run.
//!
//! A program carries the whole of Vela's library, most of which it never asks for. This
//! walks the IR from where a program starts and follows every function it can name. The
//! only edges left out are the lazy entries of Node's bootstrap: the table of built-in
//! modules that `require` reads, the globals that load their module when first read, and
//! what runs only for one way of starting (`defineStart`); what the library loads only for a
//! program that holds a name (`loadFor`); and the getters of exports nothing reads ([exports]).
//!
//! In the program's own code any property name or string may read a global. Vela's library
//! holds the names of all of them, so there only a read of the global object counts
//! ([GlobalObject]); `crates/vela/tests/reach.rs` checks where the library passes it on.

use crate::{Case, Function, Module, Op, Reg, Terminator};
use rustc_hash::{FxHashMap as HashMap, FxHashSet as HashSet};
use std::collections::BTreeSet;

mod exports;

use exports::Exports;

/// The file of Node's bootstrap, which holds the lazy entries.
const BOOTSTRAP: &str = "node:internal/bootstrap/node";

/// Stands for all names in [Asked::globals]: the program reads properties by names that cannot be
/// told, so what the library loads only for some names is not left out.
pub const ANY_NAME: &str = "*";

/// A way a program can start besides running its main file, as the bootstrap's `defineStart`
/// names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    /// The REPL of `-i`.
    Repl,
    /// An application of `--build-sea` that keeps no files.
    Embedding,
    /// `--check`.
    Check,
    /// `--test`.
    Test,
    /// `--bench`.
    Bench,
    /// The worker of the hooks of `module.register` and `--experimental-loader`.
    Hooks,
    /// A web worker.
    WebWorker,
    /// The code of `-e`, `-p`, stdin or a worker with `eval`.
    Evaluated,
    /// The built-in modules as globals for such code.
    EvalGlobals,
    /// `--frozen-intrinsics`.
    FrozenIntrinsics,
    /// A worker.
    Worker,
    /// By a program that keeps a channel to it (`NODE_CHANNEL_FD`), as `child_process.fork` does.
    Channel,
    /// By the primary of a cluster.
    ClusterWorker,
    /// As an executable whose files `node:fs` finds.
    Files,
}

impl Start {
    /// All of them.
    pub const ALL: [Start; 14] = [
        Start::Repl,
        Start::Embedding,
        Start::Check,
        Start::Test,
        Start::Bench,
        Start::Hooks,
        Start::WebWorker,
        Start::Evaluated,
        Start::EvalGlobals,
        Start::FrozenIntrinsics,
        Start::Worker,
        Start::Channel,
        Start::ClusterWorker,
        Start::Files,
    ];

    /// The name the bootstrap defines it by.
    fn name(self) -> &'static str {
        match self {
            Start::Repl => "repl",
            Start::Embedding => "embedding",
            Start::Check => "check",
            Start::Test => "test",
            Start::Bench => "bench",
            Start::Hooks => "hooks",
            Start::WebWorker => "webWorker",
            Start::Evaluated => "evaluated",
            Start::EvalGlobals => "evalGlobals",
            Start::FrozenIntrinsics => "frozenIntrinsics",
            Start::Worker => "worker",
            Start::Channel => "channel",
            Start::ClusterWorker => "clusterWorker",
            Start::Files => "files",
        }
    }
}

/// What a program asks of the library by means the IR given does not show.
///
/// A `require` or `import` of a literal specifier in that IR is one of its edges, and so is not
/// needed here. What is needed is what the program can ask for as it runs, and what its files
/// that are not in the module ask for (those compiled when they are first required).
#[derive(Clone, Copy, Debug, Default)]
pub struct Asked<'a> {
    /// Built-in modules the program asks for, as `"node:fs"`; `None` when it could ask for any:
    /// a `require` or `import` of a computed specifier, `process.getBuiltinModule`,
    /// `module.createRequire`, code made at run time, a native addon.
    pub modules: Option<&'a BTreeSet<String>>,
    /// Names of globals the program reads; `None` when it could read any (`globalThis[name]`,
    /// or code made at run time).
    pub globals: Option<&'a BTreeSet<String>>,
    /// The ways it can start besides by its main file; `None` when by any: it starts this
    /// program again with options of its own, as `child_process.fork` does.
    pub starts: Option<&'a [Start]>,
}

/// The functions that can run, by their index in [Module::functions].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reached {
    functions: Vec<bool>,
    count: usize,
    unread: BTreeSet<String>,
}

impl Reached {
    /// Whether function `index` can run.
    pub fn contains(&self, index: usize) -> bool {
        self.functions.get(index).copied().unwrap_or(false)
    }

    /// How many functions can run.
    pub fn len(&self) -> usize {
        self.count
    }

    /// The lazy globals that are not read, and so load nothing.
    pub fn unread_globals(&self) -> &BTreeSet<String> {
        &self.unread
    }

    /// Whether no function can run: the module is empty.
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }
}

/// Whether the function named `name` is a library module's (`L12:open`), neither the
/// program's own nor the prelude's.
fn of_library(name: &str) -> bool {
    let Some((unit, _)) = name.split_once(':') else { return false };
    unit.strip_prefix('L').is_some_and(|number| !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()))
}

/// Whether the function named `name` is of the program's own files (`0:open`), whose reads of
/// globals load what is lazy.
fn of_program(name: &str) -> bool {
    name.split_once(':').is_some_and(|(unit, _)| !unit.is_empty() && unit.bytes().all(|b| b.is_ascii_digit()))
}

/// Which functions of `module` can run when the program asks for no more than `asked`.
///
/// It starts at every function whose name begins with `@`, which the VM calls itself, at all
/// of the program's own, and at all of the prelude's, which code compiled while the program
/// runs may call by name. A function with no blocks is a stub whose code is not here, so
/// what it calls is unknown: with one reached, every function is.
pub fn reachable(module: &Module, asked: &Asked) -> Reached {
    let functions = &module.functions;
    let mut walk = Walk {
        functions,
        by_name: functions.iter().enumerate().map(|(index, f)| (f.name.as_str(), index)).collect(),
        asked: *asked,
        reached: vec![false; functions.len()],
        left: Vec::new(),
        mentioned: HashSet::default(),
        lazy: HashMap::default(),
        loads: HashMap::default(),
        stub: false,
        global: GlobalObject::of(module),
        exports: Exports::of(module),
        read: HashSet::default(),
        whole: HashSet::default(),
        getters: HashMap::default(),
    };
    for (index, function) in functions.iter().enumerate() {
        if function.name.starts_with('@') || !of_library(&function.name) {
            walk.reach(index);
        }
    }
    for name in asked.globals.into_iter().flatten() {
        walk.mention(name.encode_utf16().collect());
    }
    while let Some(index) = walk.left.pop() {
        walk.scan(&functions[index]);
    }
    let mut reached = walk.reached;
    if walk.stub {
        reached.fill(true);
    }
    let count = reached.iter().filter(|&&is| is).count();
    let unread = walk.lazy.keys().map(|name| String::from_utf16_lossy(name)).collect();
    Reached { functions: reached, count, unread }
}

/// Where the library and the prelude have the global object, to tell what they read of it.
#[derive(Debug, Default)]
pub struct GlobalObject {
    /// The global slots that hold it, and so also the module variables it was put in.
    slots: HashSet<u32>,
    /// The slots of the prelude's functions that read a global by the name they are given: what
    /// a name that nothing declares is, in a file of the library.
    lookups: HashSet<u32>,
}

fn is_named(name: &[u16], text: &str) -> bool {
    text.encode_utf16().eq(name.iter().copied())
}

impl GlobalObject {
    pub fn of(module: &Module) -> Self {
        let by_name: HashMap<&str, &Function> = module.functions.iter().map(|f| (f.name.as_str(), f)).collect();
        let library: Vec<&Function> = module.functions.iter().filter(|f| !of_program(&f.name)).collect();
        let mut found = GlobalObject::default();
        for function in &library {
            for block in &function.blocks {
                let mut lookups = HashSet::default();
                let mut gets = HashMap::default();
                for instruction in &block.instructions {
                    match &instruction.op {
                        Op::Closure { function, .. } => {
                            let named = by_name.get(function.as_str()).map(|f| f.js_name.as_str());
                            if matches!(named, Some("mainGlobalGet" | "mainGlobalTypeof")) {
                                lookups.insert(instruction.dst);
                            }
                        }
                        Op::GlobalGet(slot) => {
                            gets.insert(instruction.dst, *slot);
                        }
                        Op::GlobalInit(slot, value) if lookups.contains(value) => {
                            found.lookups.insert(*slot);
                        }
                        // `globalThis.x` is read through the global object.
                        Op::GetProp(of, name) if is_named(name, "globalThis") => {
                            found.slots.extend(gets.get(of));
                        }
                        _ => {}
                    }
                }
            }
        }
        loop {
            let before = found.slots.len();
            for function in &library {
                for (block, registers) in function.blocks.iter().zip(found.registers(function)) {
                    for instruction in &block.instructions {
                        if let Op::GlobalInit(slot, value) | Op::GlobalSet(slot, value) = &instruction.op
                            && registers.contains(value)
                        {
                            found.slots.insert(*slot);
                        }
                    }
                }
            }
            if before == found.slots.len() {
                return found;
            }
        }
    }

    /// The registers of each block of `function` that hold the global object.
    pub fn registers(&self, function: &Function) -> Vec<HashSet<Reg>> {
        let mut locals = HashSet::default();
        loop {
            let before = locals.len();
            let blocks = function.blocks.iter().map(|block| {
                let mut global = HashSet::default();
                for instruction in &block.instructions {
                    let holds = match &instruction.op {
                        Op::GlobalGet(slot) => self.slots.contains(slot),
                        Op::GetProp(of, name) => is_named(name, "globalThis") || is_named(name, "global") && global.contains(of),
                        Op::LocalGet(local) => locals.contains(local),
                        Op::LocalInit(local, value) | Op::LocalSet(local, value) => {
                            if global.contains(value) {
                                locals.insert(*local);
                            }
                            false
                        }
                        _ => false,
                    };
                    if holds {
                        global.insert(instruction.dst);
                    }
                }
                global
            });
            let blocks: Vec<_> = blocks.collect();
            if before == locals.len() {
                return blocks;
            }
        }
    }

    /// The names `function` reads of the global object, where its text says which.
    pub fn reads<'f>(&self, function: &'f Function) -> Vec<&'f [u16]> {
        let mut reads = Vec::new();
        for (block, global) in function.blocks.iter().zip(self.registers(function)) {
            let mut strings: HashMap<Reg, &[u16]> = HashMap::default();
            let mut lookups = HashSet::default();
            for instruction in &block.instructions {
                match &instruction.op {
                    Op::ConstString(text) => {
                        strings.insert(instruction.dst, text);
                    }
                    Op::GlobalGet(slot) if self.lookups.contains(slot) => {
                        lookups.insert(instruction.dst);
                    }
                    Op::GetProp(of, name) if global.contains(of) => reads.push(name.as_slice()),
                    Op::CallMethod { object, name, .. } if global.contains(object) => reads.push(name.as_slice()),
                    Op::FreeGet { name, .. } => reads.push(name.as_slice()),
                    Op::GetIndex(of, key) if global.contains(of) => reads.extend(strings.get(key).copied()),
                    Op::CallValue { callee, args } if lookups.contains(callee) => {
                        reads.extend(args.iter().filter_map(|arg| strings.get(arg).copied()));
                    }
                    _ => {}
                }
            }
        }
        reads
    }
}

struct Walk<'a> {
    functions: &'a [Function],
    by_name: HashMap<&'a str, usize>,
    asked: Asked<'a>,
    reached: Vec<bool>,
    /// Reached, and not yet scanned.
    left: Vec<usize>,
    /// Strings and property names of the program: it may read a global by one.
    mentioned: HashSet<Vec<u16>>,
    /// Loaders of lazy globals not yet reached, by the name of each global they define.
    lazy: HashMap<Vec<u16>, Vec<usize>>,
    /// What `loadFor` holds back, by each of the names it is for.
    loads: HashMap<Vec<u16>, Vec<usize>>,
    stub: bool,
    global: GlobalObject,
    exports: Exports,
    /// The exports read by name: the slot of the object, and the name.
    read: HashSet<(u32, &'a [u16])>,
    /// The slots of the objects of exports that all can be read of.
    whole: HashSet<u32>,
    /// Getters of exports not yet read, by the slot of their object.
    getters: HashMap<u32, Vec<(&'a [u16], usize)>>,
}

impl<'a> Walk<'a> {
    fn reach(&mut self, index: usize) {
        if !std::mem::replace(&mut self.reached[index], true) {
            self.left.push(index);
        }
    }

    fn follow(&mut self, name: &str) {
        if let Some(&index) = self.by_name.get(name) {
            self.reach(index);
        }
    }

    /// The program holds `name`, so a lazy global of that name may be read.
    fn mention(&mut self, name: Vec<u16>) {
        let held = if is_named(&name, ANY_NAME) { Some(self.loads.drain().flat_map(|(_, loaders)| loaders).collect()) } else { self.loads.remove(&name) };
        for index in self.lazy.remove(&name).into_iter().chain(held).flatten() {
            self.reach(index);
        }
        self.mentioned.insert(name);
    }

    /// The function named `name` loads what only a program with one of `names` comes to.
    fn load_for(&mut self, name: &str, names: Vec<Vec<u16>>) {
        let Some(&index) = self.by_name.get(name) else { return };
        let any = self.asked.globals.is_none() || self.mentioned.iter().any(|name| is_named(name, ANY_NAME));
        if any || names.iter().any(|name| self.mentioned.contains(name)) {
            self.reach(index);
            return;
        }
        for name in names {
            self.loads.entry(name).or_default().push(index);
        }
    }

    /// Follows the getters that what `function` does with objects of exports runs.
    fn read_exports(&mut self, function: &'a Function) {
        for exports::Use { of, name } in self.exports.uses(function) {
            let run = match name {
                _ if self.whole.contains(&of) => continue,
                None => {
                    self.whole.insert(of);
                    self.getters.remove(&of).unwrap_or_default()
                }
                Some(name) => {
                    if !self.read.insert((of, name)) {
                        continue;
                    }
                    self.getters.get_mut(&of).map(|held| held.extract_if(.., |(held, _)| *held == name).collect()).unwrap_or_default()
                }
            };
            for (_, index) in run {
                self.reach(index);
            }
        }
    }

    /// Whether `function` is the `loadFor` of `node:internal/util`.
    fn is_load_for(&self, function: &str) -> bool {
        self.by_name.get(function).is_some_and(|&index| {
            let function = &self.functions[index];
            function.file == "node:internal/util" && function.js_name == "loadFor"
        })
    }

    /// The function named `name` loads the globals `names` when one is first read.
    fn lazy_global(&mut self, name: &str, names: Vec<Vec<u16>>) {
        let Some(&index) = self.by_name.get(name) else { return };
        if self.asked.globals.is_none() || names.iter().any(|name| self.mentioned.contains(name)) {
            self.reach(index);
            return;
        }
        for name in names {
            self.lazy.entry(name).or_default().push(index);
        }
    }

    /// Whether the program can start as the bootstrap's start named `name` runs.
    fn starts_as(&self, name: &[u16]) -> bool {
        let Some(starts) = self.asked.starts else { return true };
        let is = |start: &Start| start.name().encode_utf16().eq(name.iter().copied());
        // One that is not a [Start] is not known to be left out.
        starts.iter().any(is) || !Start::ALL.iter().any(is)
    }

    /// Whether the entry of the bootstrap's table under `key` is one the program can ask for.
    fn asks_module(&self, key: &str) -> bool {
        let Some(modules) = self.asked.modules else { return true };
        // Node's are listed without `node:`, Vela's own by their whole name.
        modules.contains(key) || (!key.starts_with("vela:") && modules.contains(&format!("node:{key}")))
    }

    /// Whether `function` is what the bootstrap's table holds under `key`: a closure of that
    /// name which only initializes a module and reads what it exports.
    fn is_table_entry(&self, function: &str, key: &[u16]) -> bool {
        let Some(&index) = self.by_name.get(function) else { return false };
        let function = &self.functions[index];
        let [block] = function.blocks.as_slice() else { return false };
        function.file == BOOTSTRAP
            && function.js_name.encode_utf16().eq(key.iter().copied())
            && block.params.is_empty()
            && matches!(block.terminator, Terminator::Return(_))
            && block.instructions.iter().all(|instruction| match &instruction.op {
                Op::Call { function, args } => args.is_empty() && function.ends_with(":@init"),
                Op::GlobalGet(_) => true,
                _ => false,
            })
    }

    /// The `js_name` of the function named `function` if it is the bootstrap's own.
    fn of_bootstrap(&self, function: &str) -> Option<&'a str> {
        let function = &self.functions[*self.by_name.get(function)?];
        (function.file == BOOTSTRAP).then_some(function.js_name.as_str())
    }

    /// Whether `function` is the `defineLazyProperties` of `node:internal/util`.
    fn defines_lazy_properties(&self, function: &str) -> bool {
        self.by_name.get(function).is_some_and(|&index| {
            let function = &self.functions[index];
            function.file == "node:internal/util" && function.js_name == "defineLazyProperties"
        })
    }

    fn scan(&mut self, function: &'a Function) {
        if function.blocks.is_empty() {
            self.stub = true;
        }
        if !of_program(&function.name) {
            for name in self.global.reads(function) {
                self.mention(name.to_vec());
            }
        }
        self.read_exports(function);
        let bootstrap = function.file == BOOTSTRAP;
        let library = of_library(&function.name);
        let program = of_program(&function.name);
        let getters = if library { self.exports.getters(function) } else { HashMap::default() };
        for block in &function.blocks {
            // What the block's registers hold, as far as the lazy entries need it. Registers
            // are local to a block, so one passed on to another is followed as any other.
            let mut closures: HashMap<_, &'a str> = HashMap::default();
            let mut strings: HashMap<_, &'a [u16]> = HashMap::default();
            let mut arrays: HashMap<_, &'a [_]> = HashMap::default();
            let mut global_this = HashSet::default();
            for instruction in &block.instructions {
                let dst = instruction.dst;
                match &instruction.op {
                    Op::Closure { function, .. } => {
                        if library {
                            closures.insert(dst, function.as_str());
                        } else {
                            self.follow(function);
                        }
                    }
                    Op::Call { function, args } => {
                        self.follow(function);
                        if bootstrap
                            && let [target, load, names, ..] = args.as_slice()
                            && global_this.contains(target)
                            && let Some(items) = arrays.get(names)
                            && let Some(names) = items.iter().map(|item| strings.get(item).copied()).collect::<Option<Vec<_>>>()
                            && self.defines_lazy_properties(function)
                            && let Some(load) = closures.remove(load)
                        {
                            self.lazy_global(load, names.into_iter().map(<[u16]>::to_vec).collect());
                        }
                        if library
                            && let [names, load] = args.as_slice()
                            && self.is_load_for(function)
                            && let Some(items) = arrays.get(names)
                            && let Some(names) = items.iter().map(|item| strings.get(item).copied()).collect::<Option<Vec<_>>>()
                            && let Some(load) = closures.remove(load)
                        {
                            self.load_for(load, names.into_iter().map(<[u16]>::to_vec).collect());
                        }
                        // `defineGlobalLoad(name, load)` and `defineStart(name, run)`.
                        if bootstrap
                            && let [name, entry] = args.as_slice()
                            && let Some(&name) = strings.get(name)
                        {
                            match self.of_bootstrap(function) {
                                Some("defineGlobalLoad") => {
                                    if let Some(load) = closures.remove(entry) {
                                        self.lazy_global(load, vec![name.to_vec()]);
                                    }
                                }
                                Some("defineStart") => {
                                    if let Some(run) = closures.remove(entry)
                                        && self.starts_as(name)
                                    {
                                        self.follow(run);
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                    Op::DefineProp(_, key, value) => {
                        if bootstrap
                            && let Some(&entry) = closures.get(value)
                            && self.is_table_entry(entry, key)
                        {
                            closures.remove(value);
                            if self.asks_module(&String::from_utf16_lossy(key)) {
                                self.follow(entry);
                            }
                        }
                    }
                    Op::Native { name, args } if name == "defineAccessor" => {
                        if let Some(getter) = args.get(2)
                            && let Some(&(of, name)) = getters.get(getter)
                            && !self.whole.contains(&of)
                            && !self.read.contains(&(of, name))
                            && let Some(&index) = closures.remove(getter).and_then(|getter| self.by_name.get(getter))
                        {
                            self.getters.entry(of).or_default().push((name, index));
                        }
                    }
                    Op::ConstString(text) => {
                        strings.insert(dst, text.as_slice());
                    }
                    Op::NewArray(items) => {
                        arrays.insert(dst, items.as_slice());
                    }
                    Op::GetProp(_, name) => {
                        if name.iter().copied().eq("globalThis".encode_utf16()) {
                            global_this.insert(dst);
                        }
                        if program {
                            self.mention(name.clone());
                        }
                    }
                    Op::CallMethod { name, .. }
                    | Op::CallMethodSpread { name, .. }
                    | Op::FreeGet { name, .. }
                    | Op::WithHas(_, name) => {
                        if program {
                            self.mention(name.clone());
                        }
                    }
                    // Every other op names no function and reads no property by name. There
                    // is no wildcard, so that a new op has to be put in one place or another.
                    Op::ConstNumber(_)
                    | Op::ConstBigInt(_)
                    | Op::Undefined
                    | Op::Null
                    | Op::ConstBoolean(_)
                    | Op::ToValue(_)
                    | Op::JsAdd(..)
                    | Op::NumberAdd(..)
                    | Op::NumberSub(..)
                    | Op::NumberMul(..)
                    | Op::NumberDiv(..)
                    | Op::NumberLess(..)
                    | Op::NumberNeg(_)
                    | Op::StringAdd(..)
                    | Op::JsSub(..)
                    | Op::JsMul(..)
                    | Op::JsDiv(..)
                    | Op::JsLess(..)
                    | Op::JsGreater(..)
                    | Op::Truthy(_)
                    | Op::Primitive(_)
                    | Op::PlainPart(_)
                    | Op::JsNeg(_)
                    | Op::JsLessEq(..)
                    | Op::JsGreaterEq(..)
                    | Op::NumberLessEq(..)
                    | Op::JsRem(..)
                    | Op::NumberRem(..)
                    | Op::StrictEq(..)
                    | Op::LooseEq(..)
                    | Op::Not(_)
                    | Op::TypeOf(_)
                    | Op::JsNumeric(..)
                    | Op::JsBitNot(_)
                    | Op::JsUnary(..)
                    | Op::TryEnter(..)
                    | Op::TryExit(_)
                    | Op::LocalDeclare(_)
                    | Op::LocalInit(..)
                    | Op::LocalSet(..)
                    | Op::LocalGet(_)
                    | Op::GlobalInit(..)
                    | Op::GlobalSet(..)
                    | Op::GlobalGet(_)
                    | Op::TypedGet(..)
                    | Op::TypedSet(..)
                    | Op::CallValue { .. }
                    | Op::HostCall { .. }
                    | Op::NewObject
                    | Op::FreeSet { .. }
                    | Op::NewPrototype(_)
                    | Op::SetProp(..)
                    | Op::GetIndex(..)
                    | Op::SetIndex(..)
                    | Op::HasProp(..)
                    | Op::IterLen(_)
                    | Op::This
                    | Op::Callee
                    | Op::Suspend(_)
                    | Op::Yield(_)
                    | Op::ResumeMode
                    | Op::Resume(..)
                    | Op::NewObjectProto(_)
                    | Op::NewInstance(..)
                    | Op::CallThis { .. }
                    | Op::ConstructResult(..)
                    | Op::InstanceOf(..)
                    | Op::MakeClass(_)
                    | Op::CopyProps { .. }
                    | Op::ArrayPush(..)
                    | Op::ArrayExtend(..)
                    | Op::CallSpread { .. }
                    | Op::ArmSuper
                    | Op::CallForward { .. }
                    | Op::Intrinsics(_)
                    | Op::Native { .. }
                    | Op::AsyncStep { .. }
                    | Op::Stack => {}
                }
            }
            // Closures no lazy entry took.
            for function in closures.into_values() {
                self.follow(function);
            }
            if !program {
                continue;
            }
            for text in strings.into_values() {
                self.mention(text.to_vec());
            }
            if let Terminator::Switch { cases, .. } = &block.terminator {
                for (case, _) in cases {
                    if let Case::String(text) = case {
                        self.mention(text.clone());
                    }
                }
            }
        }
    }
}
