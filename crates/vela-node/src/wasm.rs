//! WebAssembly for `vela:node/wasm`, run by wasmtime. `lib/internal/wasm.ts` is the
//! JavaScript API over it: it checks arguments and makes the objects.
//!
//! Each VM has one store, so that instances can share memories, tables, globals, tags and
//! functions. What is made in a store lives as long as the VM.

mod store;

use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;
use std::mem::MaybeUninit;
use std::rc::Rc;
use std::sync::{Arc, OnceLock};
use vela_host::{Registry, Resolver, Threads, Typed};
use crate::calls::Calls;
use store::{Memories, Shared};
use vela_sys::region::Region;
use vela_vm::{Arguments, ArrayBuffer, Cx, Invocation, JsValue, Kind, Root, Throw, TypedArray};
use wasmparser::{Parser, Payload, TypeRef, Validator, WasmFeatures};
use wasmtime::{
    AsContext, AsContextMut, Config, Engine, ExnRef, ExnRefPre, ExnType, Extern, ExternRef, ExternType, Func, FuncType,
    Global, GlobalType, HeapType, ImportType, Instance, Memory, MemoryType, Module,
    Mutability, OwnedRooted, Ref, RefType, RootScope, Rooted, SharedMemory, Store, Table, TableType, Tag, TagType,
    ThrownException, Trap, Val, ValRaw, ValType, WasmBacktrace,
};

/// The most pages a memory can have, as V8 has it.
const MAX_PAGES: u64 = 1 << 16;
/// What wasm code may use of the native stack.
const WASM_STACK: usize = 512 << 10;
/// What has to be left of it before wasm code runs: that, and room for what it calls.
const STACK_LEFT: usize = WASM_STACK + (256 << 10);

thread_local! {
    static STATES: RefCell<Vec<Rc<State>>> = const { RefCell::new(Vec::new()) };
    /// Compiled modules, by the number JavaScript holds: every VM's, as they belong to no store.
    static MODULES: RefCell<Vec<Rc<Compiled>>> = const { RefCell::new(Vec::new()) };
    /// Values whose last reference in a store is gone; [State::settle] frees them.
    static DROPPED: RefCell<Vec<Root>> = const { RefCell::new(Vec::new()) };
}

/// A JavaScript value that a store refers to (an `externref`).
struct Held(Root);

impl Drop for Held {
    fn drop(&mut self) {
        // The thread may be ending.
        let _ = DROPPED.try_with(|dropped| dropped.borrow_mut().push(self.0));
    }
}

/// On an exported function: what it calls.
struct WasmFunction(Func);

/// On an error made for a trap, which wasm code cannot catch, even thrown again by JavaScript.
struct WasmTrap;

/// On a `WebAssembly.Exception`: the exception.
struct WasmException(OwnedRooted<ExnRef>);

/// How modules are compiled and run, by the program and by what builds one.
fn config() -> Config {
    let mut config = Config::new();
    config
        .wasm_exceptions(true)
        .wasm_gc(true)
        .wasm_function_references(true)
        .wasm_tail_call(true)
        .wasm_threads(true)
        .shared_memory(true)
        .max_wasm_stack(WASM_STACK)
        .with_host_memory(Arc::new(Memories));
    config
}

fn engine() -> &'static Engine {
    static ENGINE: OnceLock<Engine> = OnceLock::new();
    ENGINE.get_or_init(|| Engine::new(&config()).expect("wasmtime runs on this machine"))
}

/// The machine code of module `bytes` for an executable, and what it is found by there: none for
/// bytes that are no module, which the program is told when it compiles them. It is for any
/// processor of this kind, not only for this one.
#[cfg(feature = "wasm-compile")]
pub fn precompile(bytes: &[u8]) -> Option<([u8; 32], Vec<u8>)> {
    static ENGINE: OnceLock<Option<Engine>> = OnceLock::new();
    let engine = ENGINE.get_or_init(|| {
        let mut config = config();
        let system = match std::env::consts::OS {
            "macos" => "apple-darwin",
            "linux" => "unknown-linux-gnu",
            "windows" => "pc-windows-msvc",
            _ => return None,
        };
        // A target that is named has none of this processor's own features.
        config.target(&format!("{}-{system}", std::env::consts::ARCH)).ok()?;
        Engine::new(&config).ok()
    });
    let code = engine.as_ref()?.precompile_module(bytes).ok()?;
    Some((crate::sha256(bytes), code))
}

/// The module of `bytes`, if this executable was built with its machine code.
fn ahead(bytes: &[u8]) -> Option<Module> {
    let application = vela_sys::embedded::application().ok().flatten()?;
    if application.wasm.is_empty() {
        return None;
    }
    let hash = crate::sha256(bytes);
    let &(_, code) = application.wasm.iter().find(|(of, _)| *of == hash)?;
    // One that does not load is compiled as if it were not there.
    store::deserialize(engine(), code).ok()
}

struct Compiled {
    module: Module,
    bytes: Vec<u8>,
}

/// The `ArrayBuffer` a memory shows now.
struct Shown {
    memory: Memory,
    buffer: Root,
    len: usize,
    resizable: bool,
}

enum Fatal {
    /// The end of the run.
    Run(Throw),
    /// A trap's error.
    Trap(Root),
}

impl From<Throw> for Fatal {
    fn from(throw: Throw) -> Self {
        Self::Run(throw)
    }
}

/// JavaScript functions the store needs, given by `setup`.
struct Helpers {
    /// `(kinds, values) => values` as ToWebAssemblyValue has them, numbers and BigInts.
    coerce: Root,
    /// `(message) => RuntimeError`.
    trap: Root,
    /// `() => Exception`, with nothing in it.
    exception: Root,
    /// `(iterable, count) => values`, for an import with several results.
    list: Root,
}

struct State {
    vm: u32,
    store: Shared,
    js_tag: Tag,
    helpers: Helpers,
    /// Memories, tables, globals and tags, by the number JavaScript holds.
    externs: RefCell<Vec<Extern>>,
    ids: RefCell<HashMap<(Kinds, u64), u32>>,
    /// Exported functions, by [Func::to_raw].
    functions: RefCell<HashMap<usize, Root>>,
    shown: RefCell<Vec<Shown>>,
    calls: Calls,
    /// What wasm code cannot catch, on its way out through it.
    fatal: RefCell<Option<Fatal>>,
    /// `WebAssembly.Exception`s thrown into wasm code, to come out as the same objects.
    thrown: RefCell<Vec<(OwnedRooted<ExnRef>, Root)>>,
    exn_type: OnceCell<ExnRefPre>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Kinds {
    Function,
    Table,
    Memory,
    Global,
    Tag,
}

impl Kinds {
    fn of(ty: &ExternType) -> Self {
        match ty {
            ExternType::Func(_) => Self::Function,
            ExternType::Table(_) => Self::Table,
            ExternType::Memory(_) => Self::Memory,
            ExternType::Global(_) => Self::Global,
            ExternType::Tag(_) => Self::Tag,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Function => "function",
            Self::Table => "table",
            Self::Memory => "memory",
            Self::Global => "global",
            Self::Tag => "tag",
        }
    }
}

/// How `coerce` converts a value for a type: `lib/internal/wasm.ts` has the same numbers.
fn coercion(ty: &ValType) -> f64 {
    match ty {
        ValType::I32 | ValType::F32 | ValType::F64 => 0.0,
        ValType::I64 => 1.0,
        _ => 2.0,
    }
}

fn state_of(vm: u32) -> Option<Rc<State>> {
    STATES.with_borrow(|states| states.iter().find(|state| state.vm == vm).cloned())
}

fn state(cx: &Cx<'_>) -> Result<Rc<State>, Throw> {
    state_of(cx.vm_id()).ok_or_else(|| Throw::type_error("WebAssembly is not set up"))
}

fn failed(error: wasmtime::Error) -> Throw {
    Throw::error(format!("WebAssembly: {error}"))
}

fn incompatible() -> Throw {
    Throw::type_error("type incompatibility when transforming from/to JS")
}

impl State {
    #[expect(clippy::mut_from_ref, reason = "see [Shared::get]")]
    fn store(&self) -> &mut Store<()> {
        self.store.get()
    }

    /// What JavaScript must see before it runs again: buffers of memories that grew are
    /// detached, and values the store no longer refers to are free.
    fn settle(&self, cx: &mut Cx<'_>) -> Result<(), Throw> {
        while let Some(root) = DROPPED.with_borrow_mut(Vec::pop) {
            cx.unroot(root);
        }
        if !store::grew() {
            return Ok(());
        }
        let store = self.store();
        let mut result = Ok(());
        self.shown.borrow_mut().retain_mut(|shown| {
            let len = shown.memory.data_size(&*store);
            if len == shown.len || result.is_err() {
                return true;
            }
            result = self.regrown(cx, shown, len);
            shown.resizable
        });
        result
    }

    /// The buffer of a memory that has `len` bytes now follows it, or is detached.
    fn regrown(&self, cx: &mut Cx<'_>, shown: &mut Shown, len: usize) -> Result<(), Throw> {
        let buffer = cx.rooted(shown.buffer)?;
        let Some(buffer) = cx.as_array_buffer(buffer)? else { return Ok(()) };
        if shown.resizable {
            shown.len = len;
            return cx.move_buffer(buffer, self.region(&shown.memory)?);
        }
        cx.unroot(shown.buffer);
        cx.detach_buffer(buffer)
    }

    fn region(&self, memory: &Memory) -> Result<Region, Throw> {
        store::region(self.store(), memory).ok_or_else(|| Throw::range_error("Array buffer allocation failed"))
    }

    /// The number of `item`, which is not a function: the same for the same one.
    fn id(&self, item: Extern) -> f64 {
        let key = match &item {
            Extern::Table(table) => (Kinds::Table, table.debug_index_in_store()),
            Extern::Memory(memory) => (Kinds::Memory, memory.debug_index_in_store()),
            // Apart from the store's own memories, which count from 0.
            Extern::SharedMemory(memory) => (Kinds::Memory, u64::MAX - memory.data().as_ptr().addr() as u64),
            Extern::Global(global) => (Kinds::Global, global.debug_index_in_store()),
            Extern::Tag(tag) => (Kinds::Tag, tag.debug_index_in_store()),
            Extern::Func(_) => unreachable!("functions are objects of their own"),
        };
        let mut externs = self.externs.borrow_mut();
        let id = *self.ids.borrow_mut().entry(key).or_insert_with(|| {
            externs.push(item);
            externs.len() as u32 - 1
        });
        f64::from(id)
    }

    fn item(&self, id: f64) -> Result<Extern, Throw> {
        self.externs.borrow().get(id as usize).cloned().ok_or_else(|| Throw::type_error("Illegal invocation"))
    }

    fn table(&self, id: f64) -> Result<Table, Throw> {
        self.item(id)?.into_table().ok_or_else(|| Throw::type_error("Illegal invocation"))
    }

    fn global(&self, id: f64) -> Result<Global, Throw> {
        self.item(id)?.into_global().ok_or_else(|| Throw::type_error("Illegal invocation"))
    }

    fn tag(&self, id: f64) -> Result<Tag, Throw> {
        self.item(id)?.into_tag().ok_or_else(|| Throw::type_error("Illegal invocation"))
    }
}

fn module(id: f64) -> Result<Rc<Compiled>, Throw> {
    MODULES.with_borrow(|modules| modules.get(id as usize).cloned()).ok_or_else(|| Throw::type_error("Illegal invocation"))
}

/// ToInt32.
fn to_int32(n: f64) -> i32 {
    if n.abs() < 9_223_372_036_854_775_808.0 {
        n as i64 as i32
    } else if n.is_finite() {
        n.trunc().rem_euclid(4_294_967_296.0) as i64 as i32
    } else {
        0
    }
}

/// The function `value` is, if wasm code exported it.
fn exported(cx: &mut Cx<'_>, value: JsValue) -> Option<Func> {
    if !cx.hosts::<WasmFunction>(value) {
        return None;
    }
    let hosted = cx.take_hosted::<WasmFunction>(value).ok()?;
    let func = hosted.0;
    cx.put_hosted(value, hosted);
    Some(func)
}

/// ToWebAssemblyValue where no JavaScript has to run: `None` when it does.
fn quick(cx: &mut Cx<'_>, mut store: impl AsContextMut, value: JsValue, ty: &ValType) -> Result<Option<Val>, Throw> {
    let number = |cx: &Cx<'_>| -> Result<Option<f64>, Throw> {
        Ok(match cx.kind(value)? {
            Kind::Undefined => Some(f64::NAN),
            Kind::Null => Some(0.0),
            _ => match cx.as_number(value)? {
                Some(n) => Some(n),
                None => cx.as_bool(value)?.map(f64::from),
            },
        })
    };
    Ok(match ty {
        ValType::I32 => number(cx)?.map(|n| Val::I32(to_int32(n))),
        ValType::F32 => number(cx)?.map(|n| Val::F32((n as f32).to_bits())),
        ValType::F64 => number(cx)?.map(|n| Val::F64(n.to_bits())),
        ValType::I64 => cx.bigint_bits(value)?.map(|bits| Val::I64(bits as i64)),
        ValType::Ref(ty) => Some(reference(cx, &mut store, value, ty)?.into()),
        ValType::V128 => return Err(incompatible()),
    })
}

fn reference(cx: &mut Cx<'_>, store: impl AsContextMut, value: JsValue, ty: &RefType) -> Result<Ref, Throw> {
    if matches!(cx.kind(value)?, Kind::Null) {
        return if ty.is_nullable() { Ok(Ref::null(ty.heap_type())) } else { Err(incompatible()) };
    }
    match ty.heap_type() {
        HeapType::Extern => {
            let held = Held(cx.root(value)?);
            Ok(ExternRef::new(store, held).map_err(failed)?.into())
        }
        HeapType::Func | HeapType::ConcreteFunc(_) => {
            let func = exported(cx, value).ok_or_else(incompatible)?;
            match ValType::Ref(RefType::new(false, HeapType::ConcreteFunc(func.ty(&store)))).matches(&ValType::Ref(ty.clone())) {
                true => Ok(func.into()),
                false => Err(incompatible()),
            }
        }
        // Objects of the garbage collection proposal have no JavaScript form here yet.
        _ => Err(incompatible()),
    }
}

/// ToWebAssemblyValue of each of `values`, in order; one that is missing is `undefined`.
fn to_wasm(
    cx: &mut Cx<'_>,
    state: &State,
    mut store: impl AsContextMut,
    values: &[JsValue],
    types: &[ValType],
) -> Result<Vec<Val>, Throw> {
    let undefined = cx.undefined();
    let mut out = Vec::with_capacity(types.len());
    for (i, ty) in types.iter().enumerate() {
        match quick(cx, &mut store, values.get(i).copied().unwrap_or(undefined), ty)? {
            Some(value) => out.push(value),
            None => return coerced(cx, state, store, values, types),
        }
    }
    Ok(out)
}

/// [to_wasm] when JavaScript has to run (`valueOf`), or to throw.
#[cold]
fn coerced(
    cx: &mut Cx<'_>,
    state: &State,
    mut store: impl AsContextMut,
    values: &[JsValue],
    types: &[ValType],
) -> Result<Vec<Val>, Throw> {
    let undefined = cx.undefined();
    let all: Vec<_> = (0..types.len()).map(|i| values.get(i).copied().unwrap_or(undefined)).collect();
    let all = cx.array_of(&all)?;
    let kinds: Vec<_> = types.iter().map(|ty| cx.number(coercion(ty))).collect();
    let kinds = cx.array_of(&kinds)?;
    let coerce = cx.rooted(state.helpers.coerce)?;
    let undefined = cx.undefined();
    let made = cx.call(coerce, undefined, &[kinds.value(), all.value()])?;
    let made = cx.as_array(made)?.ok_or_else(incompatible)?;
    let mut out = Vec::with_capacity(types.len());
    for (i, ty) in types.iter().enumerate() {
        let value = cx.index(made, i)?;
        out.push(quick(cx, &mut store, value, ty)?.ok_or_else(incompatible)?);
    }
    Ok(out)
}

/// ToJSValue.
fn to_js(cx: &mut Cx<'_>, state: &State, mut store: impl AsContextMut, value: &Val) -> Result<JsValue, Throw> {
    Ok(match value {
        Val::I32(n) => cx.number(f64::from(*n)),
        Val::I64(n) => cx.bigint_from(*n),
        Val::F32(bits) => cx.number(f64::from(f32::from_bits(*bits))),
        Val::F64(bits) => cx.number(f64::from_bits(*bits)),
        Val::FuncRef(Some(func)) => function(cx, state, &store, *func, None)?,
        Val::ExternRef(Some(value)) => {
            let value = value.to_rooted(&mut store).map_err(failed)?;
            match value.data(&store).map_err(failed)?.and_then(|data| data.downcast_ref::<Held>()) {
                Some(held) => cx.rooted(held.0)?,
                None => return Err(incompatible()),
            }
        }
        Val::FuncRef(None) | Val::ExternRef(None) | Val::AnyRef(None) => cx.null(),
        Val::AnyRef(_) | Val::ExnRef(_) | Val::ContRef(_) | Val::V128(_) => return Err(incompatible()),
    })
}

fn all_to_js(cx: &mut Cx<'_>, state: &State, mut store: impl AsContextMut, values: &[Val]) -> Result<JsValue, Throw> {
    match values {
        [] => Ok(cx.undefined()),
        [value] => to_js(cx, state, store, value),
        _ => {
            let values = values.iter().map(|value| to_js(cx, state, &mut store, value)).collect::<Result<Vec<_>, _>>()?;
            Ok(cx.array_of(&values)?.value())
        }
    }
}

/// The JavaScript function for `func`, always the same one. `name` is its index in its
/// module, where that is known.
fn function(cx: &mut Cx<'_>, state: &State, store: impl AsContext, func: Func, name: Option<u32>) -> Result<JsValue, Throw> {
    let raw = func.to_raw(&store).addr();
    if let Some(&root) = state.functions.borrow().get(&raw) {
        return cx.rooted(root);
    }
    let ty = func.ty(&store);
    let params: Rc<[ValType]> = ty.params().collect();
    let results = ty.results().len();
    let name = name.map(|name| name.to_string()).unwrap_or_default();
    let vm = state.vm;
    let types = params.clone();
    let numbers = Numbers::of(&ty);
    let made = cx.new_method(&name, params.len() as u32, move |cx: &mut Cx<'_>, call: Invocation| {
        let state = state_of(vm).ok_or_else(incompatible)?;
        if let Some(numbers) = &numbers
            && let Some(made) = invoke_numbers(cx, &state, func, numbers, call.args)?
        {
            return Ok(made);
        }
        invoke(cx, &state, func, &types, results, call.args)
    })?;
    let made = made.value();
    cx.attach(made, WasmFunction(func))?;
    let root = cx.root(made)?;
    state.functions.borrow_mut().insert(raw, root);
    Ok(made)
}

/// A type of a value that is a number to the host: it needs no store.
#[derive(Clone, Copy)]
enum Number {
    I32,
    I64,
    F32,
    F64,
}

impl Number {
    fn of(ty: ValType) -> Option<Self> {
        match ty {
            ValType::I32 => Some(Self::I32),
            ValType::I64 => Some(Self::I64),
            ValType::F32 => Some(Self::F32),
            ValType::F64 => Some(Self::F64),
            ValType::V128 | ValType::Ref(_) => None,
        }
    }

    /// `value` as this type, where no JavaScript has to run and nothing is to be thrown: as
    /// [quick] has it.
    fn from_js(self, cx: &Cx<'_>, value: JsValue) -> Result<Option<ValRaw>, Throw> {
        if let Self::I64 = self {
            return Ok(cx.bigint_bits(value)?.map(|bits| ValRaw::i64(bits as i64)));
        }
        let number = match cx.as_number(value)? {
            Some(n) => n,
            None => match cx.kind(value)? {
                Kind::Undefined => f64::NAN,
                Kind::Null => 0.0,
                _ => match cx.as_bool(value)? {
                    Some(b) => f64::from(b),
                    None => return Ok(None),
                },
            },
        };
        Ok(Some(match self {
            Self::I32 => ValRaw::i32(to_int32(number)),
            Self::F32 => ValRaw::f32((number as f32).to_bits()),
            _ => ValRaw::f64(number.to_bits()),
        }))
    }

    fn to_js(self, cx: &mut Cx<'_>, value: ValRaw) -> JsValue {
        match self {
            Self::I32 => cx.number(f64::from(value.get_i32())),
            Self::I64 => cx.bigint_from(value.get_i64()),
            Self::F32 => cx.number(f64::from(f32::from_bits(value.get_f32()))),
            Self::F64 => cx.number(f64::from_bits(value.get_f64())),
        }
    }
}

/// The most parameters [Numbers] has room for.
const FEW: usize = 8;

/// The type of a function of at most [FEW] numbers that gives one or none, looked at once: a call
/// of it allocates nothing.
struct Numbers {
    params: [Number; FEW],
    count: usize,
    result: Option<Number>,
}

impl Numbers {
    fn of(ty: &FuncType) -> Option<Self> {
        let (count, results) = (ty.params().len(), ty.results().len());
        if count > FEW || results > 1 {
            return None;
        }
        let mut params = [Number::I32; FEW];
        for (place, ty) in params.iter_mut().zip(ty.params()) {
            *place = Number::of(ty)?;
        }
        let result = match ty.results().next() {
            Some(ty) => Some(Number::of(ty)?),
            None => None,
        };
        Some(Self { params, count, result })
    }
}

/// [invoke] of a function of numbers: `None`, with nothing done, for arguments that are not.
fn invoke_numbers(cx: &mut Cx<'_>, state: &State, func: Func, numbers: &Numbers, args: Arguments) -> Result<Option<JsValue>, Throw> {
    enough_stack()?;
    let mut values = [ValRaw::i32(0); FEW];
    for (index, (value, of)) in values.iter_mut().zip(&numbers.params[..numbers.count]).enumerate() {
        let given = cx.argument(args, index)?;
        let Some(made) = of.from_js(cx, given)? else { return Ok(None) };
        *value = made;
    }
    let room = numbers.count.max(usize::from(numbers.result.is_some()));
    let result = state.calls.enter(cx, || store::call_numbers(state.store(), &func, &mut values[..room]));
    match result {
        Ok(()) => {
            state.settle(cx)?;
            let made = match numbers.result {
                Some(of) => of.to_js(cx, values[0]),
                None => cx.undefined(),
            };
            state.forget(cx);
            Ok(Some(made))
        }
        Err(error) => {
            let mut scope = RootScope::new(state.store());
            Err(thrown(cx, state, scope.as_context_mut(), error))
        }
    }
}

/// Calls `func` from JavaScript.
fn invoke(cx: &mut Cx<'_>, state: &State, func: Func, params: &[ValType], results: usize, args: Arguments) -> Result<JsValue, Throw> {
    enough_stack()?;
    let mut scope = RootScope::new(state.store());
    let mut few = [cx.undefined(); 8];
    let mut many = Vec::new();
    let given = if params.len() <= few.len() {
        &mut few[..params.len()]
    } else {
        many.resize(params.len(), cx.undefined());
        &mut many[..]
    };
    for (index, value) in given.iter_mut().enumerate() {
        *value = cx.argument(args, index)?;
    }
    let args = to_wasm(cx, state, &mut scope, given, params)?;
    let mut out = vec![Val::I32(0); results];
    let result = state.calls.enter(cx, || func.call(&mut scope, &args, &mut out));
    match result {
        Ok(()) => {
            state.settle(cx)?;
            let made = all_to_js(cx, state, &mut scope, &out);
            state.forget(cx);
            made
        }
        Err(error) => Err(thrown(cx, state, scope.as_context_mut(), error)),
    }
}

fn enough_stack() -> Result<(), Throw> {
    match stacker::remaining_stack() {
        Some(left) if left < STACK_LEFT => Err(Throw::range_error("Maximum call stack size exceeded")),
        _ => Ok(()),
    }
}

impl State {
    /// Once no wasm code runs, no exception is on its way through it.
    fn forget(&self, cx: &mut Cx<'_>) {
        if self.calls.none() && !self.thrown.borrow().is_empty() {
            for (_, root) in self.thrown.borrow_mut().drain(..) {
                cx.unroot(root);
            }
        }
    }
}

/// What JavaScript is to catch for `error`, which ended a call into wasm code.
#[cold]
fn thrown(cx: &mut Cx<'_>, state: &State, mut store: wasmtime::StoreContextMut<'_, ()>, error: wasmtime::Error) -> Throw {
    let fatal = state.fatal.take().map(|fatal| match fatal {
        Fatal::Run(throw) => throw,
        Fatal::Trap(root) => {
            let value = cx.rooted(root);
            cx.unroot(root);
            value.map_or_else(|throw| throw, Throw::Value)
        }
    });
    let throw = fatal.unwrap_or_else(|| {
        let made = if error.is::<ThrownException>() {
            match store.take_pending_exception() {
                Some(exn) => exception(cx, state, &mut store, exn),
                None => Err(failed(error)),
            }
        } else {
            trapped(cx, state, &error)
        };
        made.map_or_else(|throw| throw, Throw::Value)
    });
    // Handles are spent by JavaScript that runs, and settling runs none.
    if let Err(throw) = state.settle(cx) {
        return throw;
    }
    state.forget(cx);
    throw
}

/// The value that `exn` is to JavaScript.
fn exception(cx: &mut Cx<'_>, state: &State, mut store: impl AsContextMut, exn: Rooted<ExnRef>) -> Result<JsValue, Throw> {
    let tag = exn.tag(&store).map_err(failed)?;
    if Tag::eq(&tag, &state.js_tag, &store) {
        let value = exn.field(&mut store, 0).map_err(failed)?;
        return to_js(cx, state, store, &value);
    }
    let known = state.thrown.borrow().iter().find_map(|(other, root)| {
        let other = other.to_rooted(&mut store);
        Rooted::ref_eq(&store, &other, &exn).unwrap_or(false).then_some(*root)
    });
    if let Some(root) = known {
        return cx.rooted(root);
    }
    let make = cx.rooted(state.helpers.exception)?;
    let undefined = cx.undefined();
    let made = cx.call(make, undefined, &[])?;
    cx.attach(made, WasmException(exn.to_owned_rooted(store).map_err(failed)?))?;
    Ok(made)
}

/// The error JavaScript catches for a trap, with V8's message.
fn trapped(cx: &mut Cx<'_>, state: &State, error: &wasmtime::Error) -> Result<JsValue, Throw> {
    let message = match error.downcast_ref::<Trap>() {
        Some(Trap::StackOverflow) => return Err(Throw::range_error("Maximum call stack size exceeded")),
        Some(trap) => trap_message(*trap, trapped_at(error)),
        None => error.to_string(),
    };
    let message = cx.string(&message)?;
    let trap = cx.rooted(state.helpers.trap)?;
    let undefined = cx.undefined();
    let made = cx.call(trap, undefined, &[message.value()])?;
    cx.attach(made, WasmTrap)?;
    Ok(made)
}

fn trap_message(trap: Trap, opcode: Option<u8>) -> String {
    match trap {
        Trap::UnreachableCodeReached => "unreachable",
        Trap::MemoryOutOfBounds => "memory access out of bounds",
        Trap::HeapMisaligned => "operation does not support unaligned accesses",
        Trap::TableOutOfBounds => "table index is out of bounds",
        Trap::IndirectCallToNull | Trap::BadSignature => "function signature mismatch",
        // i32.rem_s, i32.rem_u, i64.rem_s, i64.rem_u
        Trap::IntegerDivisionByZero if matches!(opcode, Some(0x6f | 0x70 | 0x81 | 0x82)) => "remainder by zero",
        Trap::IntegerDivisionByZero => "divide by zero",
        // i32.div_s, i64.div_s; the rest are conversions
        Trap::IntegerOverflow if matches!(opcode, Some(0x6d | 0x7f)) => "divide result unrepresentable",
        Trap::IntegerOverflow | Trap::BadConversionToInteger => "float unrepresentable in integer range",
        Trap::NullReference => "dereferencing a null pointer",
        Trap::CastFailure => "illegal cast",
        Trap::ArrayOutOfBounds => "array element access out of bounds",
        Trap::AllocationTooLarge => "requested new array is too large",
        Trap::AtomicWaitNonSharedMemory => "Atomics.wait cannot be called in this context",
        other => return other.to_string(),
    }
    .into()
}

/// The instruction `error` came from.
fn trapped_at(error: &wasmtime::Error) -> Option<u8> {
    let frame = error.downcast_ref::<WasmBacktrace>()?.frames().first()?;
    MODULES.with_borrow(|modules| {
        let compiled = modules.iter().find(|compiled| Module::same(&compiled.module, frame.module()))?;
        compiled.bytes.get(frame.module_offset()?).copied()
    })
}

/// Makes `throw`, from an import, the exception wasm code sees.
#[cold]
fn raise(cx: &mut Cx<'_>, state: &State, mut store: wasmtime::StoreContextMut<'_, ()>, throw: Throw) -> wasmtime::Error {
    let make = |cx: &mut Cx<'_>, mut store: &mut wasmtime::StoreContextMut<'_, ()>| -> Result<Rooted<ExnRef>, Fatal> {
        let value = cx.catch(throw)?;
        if cx.hosts::<WasmTrap>(value) {
            return Err(Fatal::Trap(cx.root(value)?));
        }
        if cx.hosts::<WasmException>(value)
            && let Ok(hosted) = cx.take_hosted::<WasmException>(value)
        {
            let owned = hosted.0.clone();
            cx.put_hosted(value, hosted);
            let exn = owned.to_rooted(&mut store);
            state.thrown.borrow_mut().push((owned, cx.root(value)?));
            return Ok(exn);
        }
        let payload = reference(cx, &mut store, value, &RefType::EXTERNREF)?;
        let kind = match state.exn_type.get() {
            Some(kind) => kind,
            None => {
                let ty = ExnType::from_tag_type(&state.js_tag.ty(&store)).map_err(failed)?;
                let made = ExnRefPre::new(&mut store, ty);
                state.exn_type.get_or_init(|| made)
            }
        };
        Ok(ExnRef::new(&mut store, kind, &state.js_tag, &[payload.into()]).map_err(failed)?)
    };
    match make(cx, &mut store) {
        Ok(exn) => match store.throw::<()>(exn) {
            Ok(()) => wasmtime::Error::msg("nothing was thrown"),
            Err(error) => error,
        },
        Err(fatal) => {
            state.fatal.replace(Some(fatal));
            wasmtime::Error::msg("not for wasm code")
        }
    }
}

/// A call of an imported JavaScript function of numbers. The parameters are in `values`, which
/// gets the result.
fn import_numbers(
    cx: &mut Cx<'_>,
    state: &State,
    callee: Root,
    numbers: &Numbers,
    values: &mut [MaybeUninit<ValRaw>],
) -> Result<(), Throw> {
    state.settle(cx)?;
    for (index, (of, value)) in numbers.params[..numbers.count].iter().zip(values.iter()).enumerate() {
        // SAFETY: wasmtime wrote each parameter.
        let value = of.to_js(cx, unsafe { value.assume_init() });
        cx.pass(index, value)?;
    }
    let callee = cx.rooted(callee)?;
    let undefined = cx.undefined();
    let made = cx.call_passed(callee, undefined, numbers.count)?;
    let (Some(of), Some(place)) = (numbers.result, values.first_mut()) else { return Ok(()) };
    let value = match of.from_js(cx, made)? {
        Some(value) => value,
        // `valueOf` runs, or it is the wrong kind of value.
        None => {
            let ty = match of {
                Number::I32 => ValType::I32,
                Number::I64 => ValType::I64,
                Number::F32 => ValType::F32,
                Number::F64 => ValType::F64,
            };
            let value = coerced(cx, state, state.store(), &[made], std::slice::from_ref(&ty))?.remove(0);
            match value {
                Val::I32(n) => ValRaw::i32(n),
                Val::I64(n) => ValRaw::i64(n),
                Val::F32(bits) => ValRaw::f32(bits),
                Val::F64(bits) => ValRaw::f64(bits),
                _ => return Err(incompatible()),
            }
        }
    };
    place.write(value);
    Ok(())
}

/// A function that calls JavaScript function `value`, for an import of type `ty`.
fn import_function(cx: &mut Cx<'_>, state: &State, value: JsValue, ty: &FuncType) -> Result<Func, Throw> {
    let callee = cx.root(value)?;
    let vm = state.vm;
    let results: Vec<ValType> = ty.results().collect();
    if let Some(numbers) = Numbers::of(ty) {
        return Ok(store::host_numbers(state.store(), ty.clone(), move |mut caller, values| {
            let state = state_of(vm).ok_or_else(|| wasmtime::Error::msg("the VM is gone"))?;
            let called = state.calls.with(|cx| {
                import_numbers(cx, &state, callee, &numbers, values)
                    .map_err(|throw| raise(cx, &state, caller.as_context_mut(), throw))
            });
            called.unwrap_or_else(|| Err(wasmtime::Error::msg("WebAssembly code ran outside a call")))
        }));
    }
    Ok(Func::new(state.store(), ty.clone(), move |mut caller, params, out| {
        let state = state_of(vm).ok_or_else(|| wasmtime::Error::msg("the VM is gone"))?;
        let called = state.calls.with(|cx| {
            let mut call = |cx: &mut Cx<'_>| -> Result<(), Throw> {
                state.settle(cx)?;
                let args = params.iter().map(|value| to_js(cx, &state, &mut caller, value)).collect::<Result<Vec<_>, _>>()?;
                let callee = cx.rooted(callee)?;
                let undefined = cx.undefined();
                let made = cx.call(callee, undefined, &args)?;
                match (results.as_slice(), &mut *out) {
                    ([], _) => {}
                    ([ty], [out]) => match quick(cx, &mut caller, made, ty)? {
                        Some(value) => *out = value,
                        None => out.clone_from(&coerced(cx, &state, &mut caller, &[made], &results)?[0]),
                    },
                    (_, out) => {
                        let count = cx.number(results.len() as f64);
                        let list = cx.rooted(state.helpers.list)?;
                        let undefined = cx.undefined();
                        let made = cx.call(list, undefined, &[made, count])?;
                        let made = cx.as_array(made)?.ok_or_else(incompatible)?;
                        let values = (0..results.len()).map(|i| cx.index(made, i)).collect::<Result<Vec<_>, _>>()?;
                        out.clone_from_slice(&to_wasm(cx, &state, &mut caller, &values, &results)?);
                    }
                }
                Ok(())
            };
            call(cx).map_err(|throw| raise(cx, &state, caller.as_context_mut(), throw))
        });
        called.unwrap_or_else(|| Err(wasmtime::Error::msg("WebAssembly code ran outside a call")))
    }))
}

/// Checks import `at`, `item`: `value` (`id` is its number, if it is an object of ours) against `ty`.
/// `Err(Ok(message))` is a `LinkError`'s.
fn import(
    cx: &mut Cx<'_>,
    state: &State,
    (at, wanted): (usize, &ImportType<'_>),
    value: JsValue,
    id: f64,
) -> Result<Extern, Result<String, Throw>> {
    let link = |message: &str| Err(Ok(format!("Import #{at} \"{}\" \"{}\": {message}", wanted.module(), wanted.name())));
    let item = if id >= 0.0 { Some(state.item(id).map_err(Err)?) } else { None };
    match &wanted.ty() {
        ExternType::Func(ty) => {
            if let Some(func) = exported(cx, value) {
                return match func.ty(state.store()).matches(ty) {
                    true => Ok(func.into()),
                    false => link("imported function does not match the expected type"),
                };
            }
            if cx.as_function(value).map_err(Err)?.is_none() {
                return link("function import requires a callable");
            }
            Ok(import_function(cx, state, value, ty).map_err(Err)?.into())
        }
        ExternType::Global(ty) => {
            let mutable = ty.mutability() == Mutability::Var;
            if let Some(Extern::Global(global)) = item {
                let given = global.ty(state.store());
                if given.mutability() != ty.mutability() {
                    return link("imported global does not match the expected mutability");
                }
                let matches = given.content().matches(ty.content()) && (!mutable || ty.content().matches(given.content()));
                return if matches { Ok(global.into()) } else { link("imported global does not match the expected type") };
            }
            if mutable {
                return link("imported mutable global must be a WebAssembly.Global object");
            }
            let fits = match ty.content() {
                ValType::I32 | ValType::F32 | ValType::F64 => cx.as_number(value).map_err(Err)?.is_some(),
                ValType::I64 => cx.bigint_bits(value).map_err(Err)?.is_some(),
                _ => true,
            };
            let made = if fits { quick(cx, state.store(), value, ty.content()).ok().flatten() } else { None };
            let Some(made) = made else {
                return link("global import must be a number, valid Wasm reference, or WebAssembly.Global object");
            };
            Global::new(state.store(), ty.clone(), made).map(Into::into).map_err(|error| Err(failed(error)))
        }
        ExternType::Memory(ty) => {
            let (item, given, pages) = match item {
                Some(Extern::Memory(memory)) => (memory.into(), memory.ty(state.store()), memory.size(state.store())),
                Some(Extern::SharedMemory(memory)) => {
                    let (ty, size) = (memory.ty(), memory.size());
                    (Extern::SharedMemory(memory), ty, size)
                }
                _ => return link("memory import must be a WebAssembly.Memory object"),
            };
            if pages < ty.minimum() {
                let least = ty.minimum();
                return link(&format!("memory import has {pages} pages which is smaller than the declared initial of {least}"));
            }
            if let Some(most) = ty.maximum() {
                match given.maximum() {
                    None => return link("memory import has no maximum limit, expected at most 4294967295"),
                    Some(max) if max > most => {
                        return link(&format!(
                            "memory import has a larger maximum size {max} than the module's declared maximum {most}"
                        ));
                    }
                    _ => {}
                }
            }
            if given.is_shared() != ty.is_shared() {
                let (declared, imported) = (u8::from(ty.is_shared()), u8::from(given.is_shared()));
                return link(&format!(
                    "mismatch in shared state of memory, declared = {declared}, imported = {imported}"
                ));
            }
            Ok(item)
        }
        ExternType::Table(ty) => {
            let Some(Extern::Table(table)) = item else { return link("table import requires a WebAssembly.Table") };
            let (given, size) = (table.ty(state.store()), table.size(state.store()));
            if size < ty.minimum() {
                let least = ty.minimum();
                return Err(Ok(format!("table import {at} is smaller than initial {least}, got {size}")));
            }
            if let Some(most) = ty.maximum() {
                match given.maximum() {
                    None => return Err(Ok(format!("table import {at} has no maximum length; required: {most}"))),
                    Some(max) if max > most => {
                        return Err(Ok(format!(
                            "table import {at} has a larger maximum size {max} than the module's declared maximum {most}"
                        )));
                    }
                    _ => {}
                }
            }
            if !given.element().matches(ty.element()) || !ty.element().matches(given.element()) {
                return link("imported table does not match the expected type");
            }
            Ok(table.into())
        }
        ExternType::Tag(ty) => match item {
            Some(Extern::Tag(tag)) if tag.ty(state.store()).ty().matches(ty.ty()) => Ok(tag.into()),
            Some(Extern::Tag(_)) => link("imported tag does not match the expected type"),
            _ => link("tag import requires a WebAssembly.Tag"),
        },
    }
}

/// A LEB128 number at `at`, which moves past it.
fn leb(bytes: &[u8], at: &mut usize) -> Option<usize> {
    let mut n = 0usize;
    for shift in (0..35).step_by(7) {
        let byte = *bytes.get(*at)?;
        *at += 1;
        n |= usize::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Some(n);
        }
    }
    None
}

/// The parts of a valid module.
fn payloads(bytes: &[u8]) -> impl Iterator<Item = Payload<'_>> {
    Parser::new(0).parse_all(bytes).map_while(Result::ok)
}

/// The index each export has among what is of its kind, in order.
fn export_indices(bytes: &[u8]) -> Vec<u32> {
    let section = payloads(bytes).find_map(|payload| match payload {
        Payload::ExportSection(section) => Some(section),
        _ => None,
    });
    section.into_iter().flatten().map(|export| export.map_or(0, |export| export.index)).collect()
}

/// V8's words for what is wrong with `bytes`, which wasmtime refused.
fn compile_error(bytes: &[u8], error: &wasmtime::Error) -> String {
    let hex = |bytes: &[u8]| bytes.iter().map(|byte| format!("{byte:02x}")).collect::<Vec<_>>().join(" ");
    for (at, what, want) in [(0, "magic word", *b"\0asm"), (4, "version", [1, 0, 0, 0])] {
        match bytes.get(at..at + 4) {
            Some(found) if found == want => {}
            Some(found) => return format!("expected {what} {}, found {} @+{at}", hex(&want), hex(found)),
            None => return format!("expected 4 bytes, fell off end @+{at}"),
        }
    }
    if let Some(message) = cut_short(bytes) {
        return message;
    }
    let Err(error) = Validator::new_with_features(WasmFeatures::all()).validate_all(bytes) else {
        return error.root_cause().to_string();
    };
    let (message, offset) = (error.message(), error.offset());
    match function_at(bytes, offset) {
        Some(function) => format!("Compiling function #{function} failed: {message} @+{offset}"),
        None => format!("{message} @+{offset}"),
    }
}

/// What is wrong when a section goes on after the end of `bytes`.
fn cut_short(bytes: &[u8]) -> Option<String> {
    const NAMES: [&str; 14] = [
        "Unknown", "Type", "Import", "Function", "Table", "Memory", "Global", "Export", "Start", "Element", "Code",
        "Data", "DataCount", "Tag",
    ];
    let mut at = 8;
    while let Some(&id) = bytes.get(at) {
        let start = at;
        at += 1;
        let Some(len) = leb(bytes, &mut at) else {
            return Some(format!("reached end while decoding section length @+{}", bytes.len()));
        };
        let left = bytes.len() - at;
        if len > left {
            let name = NAMES.get(usize::from(id))?;
            return Some(format!(
                "section (code {id}, \"{name}\") extends past end of the module (length {len}, remaining bytes {left}) @+{start}"
            ));
        }
        at += len;
    }
    None
}

/// The index of the function whose code has the byte at `offset`.
fn function_at(bytes: &[u8], offset: u64) -> Option<usize> {
    let mut function = 0;
    for payload in payloads(bytes) {
        match payload {
            Payload::ImportSection(section) => {
                let imports = section.into_imports().filter_map(Result::ok);
                function += imports.filter(|import| matches!(import.ty, TypeRef::Func(_))).count();
            }
            Payload::CodeSectionEntry(body) if body.range().contains(&offset) => return Some(function),
            Payload::CodeSectionEntry(_) => function += 1,
            _ => {}
        }
    }
    None
}

fn value_type(name: &str) -> Option<ValType> {
    Some(match name {
        "i32" => ValType::I32,
        "i64" => ValType::I64,
        "f32" => ValType::F32,
        "f64" => ValType::F64,
        "externref" => ValType::EXTERNREF,
        "anyfunc" | "funcref" => ValType::FUNCREF,
        _ => return None,
    })
}

fn value_types(names: &[String]) -> Result<Vec<ValType>, Throw> {
    names.iter().map(|name| value_type(name).ok_or_else(incompatible)).collect()
}

/// `value` for a place of type `ty`, or its default when it is `undefined` (which for an
/// `externref` is `undefined`).
fn value_or_default(cx: &mut Cx<'_>, state: &State, value: JsValue, ty: &ValType) -> Result<Val, Throw> {
    if matches!(cx.kind(value)?, Kind::Undefined)
        && !ty.matches(&ValType::EXTERNREF)
        && let Some(value) = Val::default_for_ty(ty)
    {
        return Ok(value);
    }
    Ok(to_wasm(cx, state, state.store(), &[value], std::slice::from_ref(ty))?.remove(0))
}

fn table_value(cx: &mut Cx<'_>, state: &State, table: &Table, value: JsValue) -> Result<Ref, Throw> {
    let ty = ValType::Ref(table.ty(state.store()).element().clone());
    value_or_default(cx, state, value, &ty)?.ref_().ok_or_else(incompatible)
}

fn setup(cx: &mut Cx, coerce: JsValue, trap: JsValue, exception: JsValue, list: JsValue) -> Result<f64, Throw> {
    let helpers = Helpers {
        coerce: cx.root(coerce)?,
        trap: cx.root(trap)?,
        exception: cx.root(exception)?,
        list: cx.root(list)?,
    };
    let mut store = Store::new(engine(), ());
    let ty = TagType::new(FuncType::new(engine(), [ValType::EXTERNREF], []));
    let js_tag = Tag::new(&mut store, &ty).map_err(failed)?;
    let state = Rc::new(State {
        vm: cx.vm_id(),
        store: Shared::new(store),
        js_tag,
        helpers,
        externs: RefCell::default(),
        ids: RefCell::default(),
        functions: RefCell::default(),
        shown: RefCell::default(),
        calls: Calls::new(),
        fatal: RefCell::default(),
        thrown: RefCell::default(),
        exn_type: OnceCell::new(),
    });
    let id = state.id(js_tag.into());
    STATES.with_borrow_mut(|states| {
        // What an earlier run of this VM left.
        states.retain(|state| state.vm != cx.vm_id());
        states.push(state);
    });
    Ok(id)
}

/// Compiles on any thread; the error is `CompileError`'s message.
fn compile(bytes: Vec<u8>) -> Result<Compiled, String> {
    if let Some(module) = ahead(&bytes) {
        return Ok(Compiled { module, bytes });
    }
    #[cfg(feature = "wasm-compile")]
    let made = Module::new(engine(), &bytes);
    // What is wrong with a module is said as ever; one that is right has no code here.
    #[cfg(not(feature = "wasm-compile"))]
    let made: wasmtime::Result<Module> = Module::validate(engine(), &bytes).and_then(|()| {
        Err(wasmtime::Error::msg("this executable has no compiler, and was not built with the code of this module"))
    });
    match made {
        Ok(module) => Ok(Compiled { module, bytes }),
        Err(error) => Err(compile_error(&bytes, &error)),
    }
}

/// What JavaScript gets for it: `[module, ""]` or `[-1, message]`.
fn keep(compiled: Result<Compiled, String>) -> (f64, String) {
    match compiled {
        Ok(compiled) => MODULES.with_borrow_mut(|modules| {
            modules.push(Rc::new(compiled));
            ((modules.len() - 1) as f64, String::new())
        }),
        Err(message) => (-1.0, message),
    }
}

/// Instantiates `module` with `values`; `ids` are the numbers of those that are objects of
/// ours, else -1. `["", exports]` with a function or a number for each export, or what is
/// wrong with an import.
fn instantiate(cx: &mut Cx, module: f64, values: JsValue, ids: Vec<f64>) -> Result<(String, Vec<JsValue>), Throw> {
    let state = state(cx)?;
    let compiled = self::module(module)?;
    enough_stack()?;
    let values = cx.push_handle(values)?;
    let mut scope = RootScope::new(state.store());
    let mut externs = Vec::with_capacity(ids.len());
    // Imported wasm functions, to be exported as the same objects.
    let mut functions = Vec::new();
    let wanted: Vec<_> = compiled.module.imports().enumerate().collect();
    // As V8 does, memories are looked at before anything else is.
    let memories = wanted.iter().filter(|(_, item)| matches!(item.ty(), ExternType::Memory(_)));
    for (first, (i, item)) in memories.map(|item| (true, item)).chain(wanted.iter().map(|item| (false, item))) {
        let i = *i;
        let list = cx.handle_at(values)?;
        let list = cx.as_array(list)?.ok_or_else(incompatible)?;
        let value = cx.index(list, i)?;
        match import(cx, &state, (i, item), value, ids.get(i).copied().unwrap_or(-1.0)) {
            Ok(_) if first => continue,
            Ok(item) => externs.push(item),
            Err(Ok(message)) => return Ok((message, Vec::new())),
            Err(Err(throw)) => return Err(throw),
        }
        if matches!(item.ty(), ExternType::Func(_)) {
            functions.push(match exported(cx, value) {
                Some(_) => Some(cx.root(value)?),
                None => None,
            });
        }
    }
    let made = state.calls.enter(cx, || Instance::new(&mut scope, &compiled.module, &externs));
    let instance = match made {
        Ok(instance) => instance,
        Err(error) => return Err(thrown(cx, &state, scope.as_context_mut(), error)),
    };
    state.settle(cx)?;
    let indices = export_indices(&compiled.bytes);
    let exports: Vec<Extern> = instance.exports(&mut scope).map(|export| export.into_extern()).collect();
    let mut out = Vec::with_capacity(exports.len());
    for (i, item) in exports.into_iter().enumerate() {
        out.push(match item {
            Extern::Func(func) => {
                let index = indices.get(i).copied().unwrap_or(0);
                match functions.get(index as usize).copied().flatten() {
                    Some(root) => cx.rooted(root)?,
                    None => function(cx, &state, &scope, func, Some(index))?,
                }
            }
            other => {
                let id = state.id(other);
                cx.number(id)
            }
        });
    }
    for root in functions.into_iter().flatten() {
        cx.unroot(root);
    }
    state.forget(cx);
    Ok((String::new(), out))
}

/// The buffer of memory `id`, the same until it grows. `resizable`: 1 for one that follows
/// the memory (over `target`, a resizable buffer), 0 for one that does not, -1 for either.
fn memory_buffer(cx: &mut Cx, id: f64, resizable: f64, target: Option<JsValue>) -> Result<JsValue, Throw> {
    let state = state(cx)?;
    let memory = match state.item(id)? {
        Extern::Memory(memory) => memory,
        Extern::SharedMemory(memory) => {
            let region = store::shared_region(memory).ok_or_else(|| Throw::range_error("Array buffer allocation failed"))?;
            return Ok(cx.new_region_buffer(region)?.value());
        }
        _ => return Err(incompatible()),
    };
    state.settle(cx)?;
    let len = memory.data_size(state.store());
    let key = memory.debug_index_in_store();
    let at = state.shown.borrow().iter().position(|shown| shown.memory.debug_index_in_store() == key);
    if let Some(at) = at {
        let (buffer, now) = {
            let shown = &state.shown.borrow()[at];
            (shown.buffer, shown.resizable)
        };
        let value = cx.rooted(buffer)?;
        if resizable < 0.0 || now == (resizable > 0.0) {
            return Ok(value);
        }
        state.shown.borrow_mut().remove(at);
        cx.unroot(buffer);
        if let Some(buffer) = cx.as_array_buffer(value)? {
            cx.detach_buffer(buffer)?;
        }
    }
    let region = state.region(&memory)?;
    let buffer = match target {
        Some(target) => {
            let buffer = cx.as_array_buffer(target)?.ok_or_else(incompatible)?;
            cx.move_buffer(buffer, region)?;
            buffer
        }
        None => cx.new_region_buffer(region)?,
    };
    let shown = Shown { memory, buffer: cx.root(buffer)?, len, resizable: target.is_some() };
    state.shown.borrow_mut().push(shown);
    Ok(buffer.value())
}

/// Grows memory `id` by `delta` pages: how many it had, or -1.
fn memory_grow(cx: &mut Cx, id: f64, delta: f64) -> Result<f64, Throw> {
    let state = state(cx)?;
    let before = match state.item(id)? {
        Extern::SharedMemory(memory) => return Ok(memory.grow(delta as u64).map_or(-1.0, |pages| pages as f64)),
        Extern::Memory(memory) => {
            let limit = memory.ty(state.store()).maximum().unwrap_or(MAX_PAGES).min(MAX_PAGES);
            if delta as u64 > limit.saturating_sub(memory.size(state.store())) {
                return Ok(-1.0);
            }
            let Ok(before) = memory.grow(state.store(), delta as u64) else { return Ok(-1.0) };
            // Growing by nothing gives a new buffer too.
            if let Some(shown) = state.shown.borrow_mut().iter_mut().find(|shown| {
                delta == 0.0 && shown.memory.debug_index_in_store() == memory.debug_index_in_store()
            }) {
                shown.len = usize::MAX;
                store::note_growth();
            }
            before
        }
        _ => return Err(incompatible()),
    };
    state.settle(cx)?;
    Ok(before as f64)
}

pub(crate) fn install(registry: &mut Registry) {
    let mut module = registry.module("vela:node/wasm");
    let result = (|| {
        module
            .function("setup", setup)?
            .function("validate", |cx: &mut Cx, bytes: TypedArray<u8>| -> Result<bool, Throw> {
                Ok(Module::validate(engine(), cx.slice(bytes)?).is_ok())
            })?
            .function("compile", |cx: &mut Cx, bytes: TypedArray<u8>| -> Result<(f64, String), Throw> {
                Ok(keep(compile(cx.slice(bytes)?.to_vec())))
            })?
            .async_function("compileAsync", |bytes: Typed<u8>, resolver: Resolver<(f64, String)>| {
                resolver.spawn_blocking_map(Threads::Many, move || compile(bytes.0), keep);
            })?
            .function("moduleExports", |id: f64| -> Result<Vec<String>, Throw> {
                let compiled = self::module(id)?;
                Ok(compiled
                    .module
                    .exports()
                    .flat_map(|export| [export.name().to_string(), Kinds::of(&export.ty()).name().into()])
                    .collect())
            })?
            .function("moduleImports", |id: f64| -> Result<Vec<String>, Throw> {
                let compiled = self::module(id)?;
                Ok(compiled
                    .module
                    .imports()
                    .flat_map(|import| {
                        [import.module().to_string(), import.name().to_string(), Kinds::of(&import.ty()).name().into()]
                    })
                    .collect())
            })?
            .function("customSections", |cx: &mut Cx, id: f64, wanted: String| -> Result<Vec<ArrayBuffer>, Throw> {
                let compiled = self::module(id)?;
                let mut out = Vec::new();
                for payload in payloads(&compiled.bytes) {
                    if let Payload::CustomSection(section) = payload
                        && section.name() == wanted
                    {
                        out.push(cx.new_array_buffer(section.data())?);
                    }
                }
                Ok(out)
            })?
            .function("instantiate", instantiate)?
            .function("memoryNew", |cx: &mut Cx, initial: f64, maximum: f64, shared: bool| -> Result<f64, Throw> {
                let state = state(cx)?;
                let most = (maximum >= 0.0).then_some(maximum as u32);
                let none = |_| Throw::range_error("WebAssembly.Memory(): could not allocate memory");
                let item: Extern = if shared {
                    let ty = MemoryType::shared(initial as u32, most.unwrap_or(0)).map_err(failed)?;
                    SharedMemory::new(engine(), ty).map_err(none)?.into()
                } else {
                    let ty = MemoryType::new(initial as u32, most).map_err(failed)?;
                    Memory::new(state.store(), ty).map_err(none)?.into()
                };
                Ok(state.id(item))
            })?
            .function("memoryBuffer", memory_buffer)?
            .function("memoryGrow", memory_grow)?
            // The most pages memory `id` can have, and whether it is shared.
            .function("memoryLimit", |cx: &mut Cx, id: f64| -> Result<(f64, bool), Throw> {
                let state = state(cx)?;
                let ty = match state.item(id)? {
                    Extern::Memory(memory) => memory.ty(state.store()),
                    Extern::SharedMemory(memory) => memory.ty(),
                    _ => return Err(incompatible()),
                };
                Ok((ty.maximum().unwrap_or(MAX_PAGES) as f64, ty.is_shared()))
            })?
            .function("globalNew", |cx: &mut Cx, kind: String, mutable: bool, value: JsValue| -> Result<f64, Throw> {
                let state = state(cx)?;
                let ty = value_type(&kind).ok_or_else(incompatible)?;
                let value = value_or_default(cx, &state, value, &ty)?;
                let ty = GlobalType::new(ty, if mutable { Mutability::Var } else { Mutability::Const });
                Ok(state.id(Global::new(state.store(), ty, value).map_err(failed)?.into()))
            })?
            .function("globalGet", |cx: &mut Cx, id: f64| -> Result<JsValue, Throw> {
                let state = state(cx)?;
                let global = state.global(id)?;
                let mut scope = RootScope::new(state.store());
                let value = global.get(&mut scope);
                to_js(cx, &state, &mut scope, &value)
            })?
            .function("globalMutable", |cx: &mut Cx, id: f64| -> Result<bool, Throw> {
                let state = state(cx)?;
                Ok(state.global(id)?.ty(state.store()).mutability() == Mutability::Var)
            })?
            .function("globalSet", |cx: &mut Cx, id: f64, value: JsValue| -> Result<(), Throw> {
                let state = state(cx)?;
                let global = state.global(id)?;
                let ty = global.ty(state.store()).content().clone();
                let mut scope = RootScope::new(state.store());
                let value = to_wasm(cx, &state, &mut scope, &[value], &[ty])?.remove(0);
                global.set(&mut scope, value).map_err(failed)
            })?
            .function("tableNew", |cx: &mut Cx, kind: String, initial: f64, maximum: f64, value: JsValue| -> Result<f64, Throw> {
                let state = state(cx)?;
                let Some(ValType::Ref(element)) = value_type(&kind) else { return Err(incompatible()) };
                let value = value_or_default(cx, &state, value, &ValType::Ref(element.clone()))?;
                let most = (maximum >= 0.0).then_some(maximum as u32);
                let ty = TableType::new(element, initial as u32, most).map_err(failed)?;
                let value = value.ref_().ok_or_else(incompatible)?;
                let table = Table::new(state.store(), ty, value)
                    .map_err(|_| Throw::range_error("WebAssembly.Table(): could not allocate table"))?;
                Ok(state.id(table.into()))
            })?
            // How many elements table `id` has, and V8's name for their type.
            .function("tableInfo", |cx: &mut Cx, id: f64| -> Result<(f64, String), Throw> {
                let state = state(cx)?;
                let table = state.table(id)?;
                let name = table.ty(state.store()).element().to_string();
                let name = name.trim_matches(['(', ')']).trim_start_matches("ref null ").to_string();
                let name = if name == "func" || name == "extern" { format!("{name}ref") } else { name };
                Ok((table.size(state.store()) as f64, name))
            })?
            .function("tableGet", |cx: &mut Cx, id: f64, at: f64| -> Result<JsValue, Throw> {
                let state = state(cx)?;
                let table = state.table(id)?;
                let mut scope = RootScope::new(state.store());
                let value = table.get(&mut scope, at as u64).ok_or_else(incompatible)?;
                to_js(cx, &state, &mut scope, &value.into())
            })?
            .function("tableSet", |cx: &mut Cx, id: f64, at: f64, value: JsValue| -> Result<(), Throw> {
                let state = state(cx)?;
                let table = state.table(id)?;
                let _scope = RootScope::new(state.store());
                let value = table_value(cx, &state, &table, value)?;
                table.set(state.store(), at as u64, value).map_err(failed)
            })?
            // How many elements table `id` had, or -1.
            .function("tableGrow", |cx: &mut Cx, id: f64, delta: f64, value: JsValue| -> Result<f64, Throw> {
                let state = state(cx)?;
                let table = state.table(id)?;
                let _scope = RootScope::new(state.store());
                let value = table_value(cx, &state, &table, value)?;
                Ok(table.grow(state.store(), delta as u64, value).map_or(-1.0, |size| size as f64))
            })?
            .function("tagNew", |cx: &mut Cx, params: Vec<String>| -> Result<f64, Throw> {
                let state = state(cx)?;
                let ty = TagType::new(FuncType::new(engine(), value_types(&params)?, []));
                Ok(state.id(Tag::new(state.store(), &ty).map_err(failed)?.into()))
            })?
            // How many values an exception with tag `id` has.
            .function("tagArity", |cx: &mut Cx, id: f64| -> Result<f64, Throw> {
                let state = state(cx)?;
                Ok(state.tag(id)?.ty(state.store()).ty().params().len() as f64)
            })?
            // Makes `target` an exception with tag `id` and `values`.
            .function("exceptionNew", |cx: &mut Cx, target: JsValue, id: f64, values: Vec<JsValue>| -> Result<(), Throw> {
                let state = state(cx)?;
                let tag = state.tag(id)?;
                let target = cx.push_handle(target)?;
                let mut scope = RootScope::new(state.store());
                let ty = tag.ty(&scope);
                let types: Vec<ValType> = ty.ty().params().collect();
                let values = to_wasm(cx, &state, &mut scope, &values, &types)?;
                let kind = ExnRefPre::new(&mut scope, ExnType::from_tag_type(&ty).map_err(failed)?);
                let exn = ExnRef::new(&mut scope, &kind, &tag, &values).map_err(failed)?;
                let exn = exn.to_owned_rooted(&mut scope).map_err(failed)?;
                let target = cx.handle_at(target)?;
                cx.attach(target, WasmException(exn))
            })?
            // Value `at` of exception `target` if its tag is `id`; `at` -1 asks only that.
            .function("exceptionGet", |cx: &mut Cx, target: JsValue, id: f64, at: f64| -> Result<(bool, JsValue), Throw> {
                let state = state(cx)?;
                let tag = state.tag(id)?;
                let hosted = cx.take_hosted::<WasmException>(target).map_err(|_| Throw::type_error("Illegal invocation"))?;
                let owned = hosted.0.clone();
                cx.put_hosted(target, hosted);
                let mut scope = RootScope::new(state.store());
                let exn = owned.to_rooted(&mut scope);
                let same = Tag::eq(&exn.tag(&scope).map_err(failed)?, &tag, &scope);
                if !same || at < 0.0 {
                    return Ok((same, cx.undefined()));
                }
                let value = exn.field(&mut scope, at as usize).map_err(failed)?;
                Ok((true, to_js(cx, &state, &mut scope, &value)?))
            })?;
        Ok::<_, vela_host::RegistrationError>(())
    })();
    result.expect("vela:node/wasm installs");
}

#[cfg(all(test, feature = "wasm-compile"))]
mod tests {
    use super::*;

    /// Code made ahead of time loads in the engine that runs programs, and what is no module
    /// has none.
    #[test]
    fn code_made_ahead_loads() {
        let (_, code) = precompile(b"\0asm\x01\0\0\0").unwrap();
        let module = store::deserialize(engine(), code.leak()).unwrap();
        assert_eq!(module.imports().len(), 0);
        assert!(precompile(b"\0asm").is_none());
    }
}
