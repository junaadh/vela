//! First-class WebAssembly host module (`vela:node/wasm`) backed by pure-Rust `wasmi`.

use std::cell::Cell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};
use vela_host::Registry;
use vela_vm::{Cx, JsValue, Root, Throw, TypedArray};
use wasmi::core::ValType;
use wasmi::{
    AsContext, AsContextMut, Caller, Engine, Error as WasmError, Extern, ExternType, Func, FuncRef,
    Global, Instance, Linker, Memory, Module, Store, StoreContextMut, Table, Val,
};

static ENGINE: OnceLock<Engine> = OnceLock::new();
static NEXT_MOD_ID: AtomicU32 = AtomicU32::new(1);
static NEXT_INST_ID: AtomicU32 = AtomicU32::new(1);
static MODULES: OnceLock<Mutex<HashMap<u32, Module>>> = OnceLock::new();
static INSTANCES: OnceLock<Mutex<HashMap<u32, WasmInstance>>> = OnceLock::new();

fn engine() -> &'static Engine {
    ENGINE.get_or_init(Engine::default)
}

fn modules() -> &'static Mutex<HashMap<u32, Module>> {
    MODULES.get_or_init(|| Mutex::new(HashMap::new()))
}

fn instances() -> &'static Mutex<HashMap<u32, WasmInstance>> {
    INSTANCES.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Active re-entrant wasm store context on the current thread while a wasm import
/// callback is executing JavaScript. Linked on the Rust call stack so nested
/// wasm -> JS -> wasm -> JS calls reuse the live `StoreContextMut` instead of
/// deadlocking on the instance table.
struct ActiveFrame {
    inst_id: u32,
    instance: Instance,
    ctx: *mut (),
    prev: *mut ActiveFrame,
}

thread_local! {
    static ACTIVE: Cell<*mut ActiveFrame> = const { Cell::new(std::ptr::null_mut()) };
}

struct ActiveGuard {
    prev: *mut ActiveFrame,
}

impl Drop for ActiveGuard {
    fn drop(&mut self) {
        ACTIVE.with(|cell| cell.set(self.prev));
    }
}

struct CheckedOut {
    id: u32,
    inst: Option<WasmInstance>,
}

impl Drop for CheckedOut {
    fn drop(&mut self) {
        if let Some(inst) = self.inst.take() {
            instances().lock().unwrap().insert(self.id, inst);
        }
    }
}

/// Runs `f` with mutable access to instance `inst_id`'s store, reusing the active
/// `Caller` context if this thread is currently inside an import callback for `inst_id`,
/// or temporarily checking the instance out of `INSTANCES` otherwise.
fn with_instance<R>(
    inst_id: u32,
    f: impl FnOnce(StoreContextMut<'_, HostState>, Instance) -> R,
) -> Option<R> {
    let active = ACTIVE.with(|cell| {
        let mut ptr = cell.get();
        while !ptr.is_null() {
            // SAFETY: `ActiveFrame` nodes live on active stack frames of this thread
            // and are unlinked by `ActiveGuard::drop` before their frame returns.
            let frame = unsafe { &*ptr };
            if frame.inst_id == inst_id {
                return Some((frame.ctx, frame.instance));
            }
            ptr = frame.prev;
        }
        None
    });
    if let Some((ctx_ptr, instance)) = active {
        // SAFETY: `ctx_ptr` points to a live `StoreContextMut<'_, HostState>` on an
        // enclosing `Func::new` frame that is currently suspended inside `cx.call`.
        let ctx = unsafe { &mut *(ctx_ptr as *mut StoreContextMut<'_, HostState>) };
        return Some(f(ctx.as_context_mut(), instance));
    }
    let inst = instances().lock().unwrap().remove(&inst_id)?;
    let mut checked = CheckedOut { id: inst_id, inst: Some(inst) };
    let inst_ref = checked.inst.as_mut().unwrap();
    let instance = inst_ref.instance;
    Some(f(inst_ref.store.as_context_mut(), instance))
}

#[derive(Default)]
struct HostState {
    inst_id: u32,
    instance: Option<Instance>,
    /// Raw pointer to active `&mut Cx<'_>` while inside `instantiate` or `callFunc`.
    /// Stored as `usize` so `Store<HostState>` remains `Send + Sync`.
    cx_ptr: usize,
    /// Active memory and rooted JS Uint8Array view during `callFunc`, so JS import
    /// callbacks see up-to-date linear memory.
    active_mem: Option<Memory>,
    active_view: Option<Root>,
    /// The JavaScript exception an import threw, kept to rethrow when the trap reaches
    /// the caller of the export (the trap itself carries only text).
    thrown: Option<Root>,
}

struct WasmInstance {
    store: Store<HostState>,
    instance: Instance,
}

fn extern_kind(ty: &ExternType) -> &'static str {
    match ty {
        ExternType::Func(_) => "function",
        ExternType::Table(_) => "table",
        ExternType::Memory(_) => "memory",
        ExternType::Global(_) => "global",
    }
}

fn js_to_val(v: f64, ty: ValType) -> Val {
    match ty {
        ValType::I32 => Val::I32(v as i64 as i32),
        ValType::I64 => Val::I64(v as i64),
        ValType::F32 => Val::F32((v as f32).into()),
        ValType::F64 => Val::F64(v.into()),
        _ => Val::I32(v as i32),
    }
}

fn val_to_js(v: &Val) -> (f64, bool) {
    match v {
        Val::I32(n) => (f64::from(*n), false),
        Val::I64(n) => (*n as f64, true),
        Val::F32(f) => (f64::from(f.to_float()), false),
        Val::F64(f) => (f.to_float(), false),
        _ => (0.0, false),
    }
}

fn find_memory(
    store: impl AsContext<Data = HostState>,
    instance: &Instance,
    mem_name: &str,
) -> Option<Memory> {
    let ctx = store.as_context();
    if !mem_name.is_empty() {
        return instance.get_memory(&ctx, mem_name);
    }
    for exp in instance.exports(&ctx) {
        if let Extern::Memory(m) = exp.into_extern() {
            return Some(m);
        }
    }
    None
}

pub(crate) fn install(registry: &mut Registry) {
    registry
        .module("vela:node/wasm")
        .function("validate", |cx: &mut Cx, bytes: TypedArray<u8>| -> Result<bool, Throw> {
            let data = cx.slice(bytes)?;
            Ok(Module::validate(engine(), data).is_ok())
        })
        .and_then(|m| {
            m.function("compile", |cx: &mut Cx, bytes: TypedArray<u8>| -> Result<(bool, String, f64), Throw> {
                let data = cx.slice(bytes)?.to_vec();
                match Module::new(engine(), &data) {
                    Ok(module) => {
                        let id = NEXT_MOD_ID.fetch_add(1, Ordering::Relaxed);
                        modules().lock().unwrap().insert(id, module);
                        Ok((true, String::new(), f64::from(id)))
                    }
                    Err(err) => Ok((false, format!("{err}"), 0.0)),
                }
            })
        })
        .and_then(|m| {
            m.function("moduleExports", |_: &mut Cx, mod_id: f64| -> Vec<String> {
                let map = modules().lock().unwrap();
                let Some(module) = map.get(&(mod_id as u32)) else {
                    return Vec::new();
                };
                let mut out = Vec::new();
                for exp in module.exports() {
                    out.push(exp.name().to_string());
                    out.push(extern_kind(exp.ty()).to_string());
                }
                out
            })
        })
        .and_then(|m| {
            m.function("moduleImports", |_: &mut Cx, mod_id: f64| -> Vec<String> {
                let map = modules().lock().unwrap();
                let Some(module) = map.get(&(mod_id as u32)) else {
                    return Vec::new();
                };
                let mut out = Vec::new();
                for imp in module.imports() {
                    out.push(imp.module().to_string());
                    out.push(imp.name().to_string());
                    out.push(extern_kind(imp.ty()).to_string());
                }
                out
            })
        })
        .and_then(|m| {
            m.function(
                "instantiate",
                |cx: &mut Cx,
                 mod_id: f64,
                 import_obj: Option<JsValue>|
                 -> Result<(bool, String, f64, Vec<String>, String, f64), Throw> {
                    let module = {
                        let map = modules().lock().unwrap();
                        map.get(&(mod_id as u32)).cloned()
                    };
                    let Some(module) = module else {
                        return Ok((false, "Invalid WebAssembly.Module".into(), 0.0, Vec::new(), String::new(), 0.0));
                    };

                    let mut store = Store::new(engine(), HostState::default());
                    let mut linker = <Linker<HostState>>::new(engine());

                    // Root `import_obj` so property lookups (which may invoke JS getters) stay valid.
                    let import_root = match import_obj {
                        Some(v) if !matches!(cx.kind(v)?, vela_vm::Kind::Undefined | vela_vm::Kind::Null) => {
                            Some(cx.root(v)?)
                        }
                        _ => None,
                    };

                    for imp in module.imports() {
                        let mod_name = imp.module();
                        let field_name = imp.name();
                        let Some(root) = import_root else {
                            return Ok((
                                false,
                                format!("WebAssembly.Instance: missing import {mod_name}.{field_name}"),
                                0.0,
                                Vec::new(),
                                String::new(),
                                0.0,
                            ));
                        };
                        let imp_val = cx.rooted(root)?;
                        let mod_key = cx.string(mod_name)?;
                        let ns = cx.get_value(imp_val, mod_key)?;
                        if matches!(cx.kind(ns)?, vela_vm::Kind::Undefined | vela_vm::Kind::Null) {
                            cx.unroot(root);
                            return Ok((
                                false,
                                format!("WebAssembly.Instance: missing import module '{mod_name}'"),
                                0.0,
                                Vec::new(),
                                String::new(),
                                0.0,
                            ));
                        }
                        let field_key = cx.string(field_name)?;
                        let val = cx.get_value(ns, field_key)?;

                        match imp.ty() {
                            ExternType::Func(func_ty) => {
                                if cx.as_function(val)?.is_none() {
                                    cx.unroot(root);
                                    return Ok((
                                        false,
                                        format!("WebAssembly.Instance: import {mod_name}.{field_name} is not a function"),
                                        0.0,
                                        Vec::new(),
                                        String::new(),
                                        0.0,
                                    ));
                                }
                                let fn_root = cx.root(val)?;
                                let res_types: Vec<ValType> = func_ty.results().to_vec();
                                let host_fn = Func::new(
                                    &mut store,
                                    func_ty.clone(),
                                    move |mut caller: Caller<'_, HostState>,
                                          params: &[Val],
                                          results: &mut [Val]|
                                          -> Result<(), WasmError> {
                                        let cx_ptr = caller.data().cx_ptr;
                                        if cx_ptr == 0 {
                                            return Err(WasmError::new("WebAssembly: no active JS context"));
                                        }
                                        // SAFETY: `cx_ptr` is set to `&mut Cx` for the duration of
                                        // `instantiate`/`callFunc` and cleared immediately on return.
                                        let cx = unsafe { &mut *(cx_ptr as *mut Cx<'_>) };

                                        // Sync wasmi memory -> JS view before entering JS callback.
                                        let active_mem = caller.data().active_mem;
                                        let active_view = caller.data().active_view;
                                        if let (Some(mem), Some(vr)) = (active_mem, active_view)
                                            && let Ok(view_val) = cx.rooted(vr)
                                            && let Ok(Some(ta)) = cx.as_typed_array::<u8>(view_val)
                                            && let Ok(dst) = cx.slice_mut(ta)
                                        {
                                            let src = mem.data(&caller);
                                            let n = src.len().min(dst.len());
                                            dst[..n].copy_from_slice(&src[..n]);
                                        }

                                        let callee = cx
                                            .rooted(fn_root)
                                            .map_err(|e| WasmError::new(format!("{e:?}")))?;
                                        let mut js_args = Vec::with_capacity(params.len());
                                        for p in params {
                                            let (num, _is_i64) = val_to_js(p);
                                            js_args.push(cx.number(num));
                                        }
                                        let ret = if let Some(instance) = caller.data().instance {
                                            let inst_id = caller.data().inst_id;
                                            let mut store_ctx = caller.as_context_mut();
                                            let mut frame = ActiveFrame {
                                                inst_id,
                                                instance,
                                                ctx: (&raw mut store_ctx).cast::<()>(),
                                                prev: std::ptr::null_mut(),
                                            };
                                            let prev = ACTIVE.with(|cell| {
                                                let p = cell.get();
                                                frame.prev = p;
                                                cell.set(&raw mut frame);
                                                p
                                            });
                                            let _guard = ActiveGuard { prev };
                                            cx.call(callee, cx.undefined(), &js_args)
                                        } else {
                                            cx.call(callee, cx.undefined(), &js_args)
                                        };
                                        let ret = match ret {
                                            Ok(ret) => ret,
                                            Err(Throw::Value(value)) => {
                                                if let Ok(root) = cx.root(value) {
                                                    caller.data_mut().thrown = Some(root);
                                                }
                                                return Err(WasmError::new("JavaScript exception in an import"));
                                            }
                                            Err(e) => return Err(WasmError::new(format!("{e}"))),
                                        };

                                        // Sync JS view -> wasmi memory after JS callback returns.
                                        if let (Some(mem), Some(vr)) = (active_mem, active_view)
                                            && let Ok(view_val) = cx.rooted(vr)
                                            && let Ok(Some(ta)) = cx.as_typed_array::<u8>(view_val)
                                            && let Ok(src) = cx.slice(ta)
                                        {
                                            let dst = mem.data_mut(&mut caller);
                                            let n = src.len().min(dst.len());
                                            dst[..n].copy_from_slice(&src[..n]);
                                        }

                                        if !results.is_empty() {
                                            let num = cx.as_number(ret).ok().flatten().unwrap_or(0.0);
                                            results[0] = js_to_val(num, res_types[0]);
                                        }
                                        Ok(())
                                    },
                                );
                                let _ = linker.define(mod_name, field_name, Extern::Func(host_fn));
                            }
                            ExternType::Memory(mem_ty) => {
                                match Memory::new(&mut store, *mem_ty) {
                                    Ok(mem) => {
                                        let _ = linker.define(mod_name, field_name, Extern::Memory(mem));
                                    }
                                    Err(e) => {
                                        cx.unroot(root);
                                        return Ok((false, format!("{e}"), 0.0, Vec::new(), String::new(), 0.0));
                                    }
                                }
                            }
                            ExternType::Global(glob_ty) => {
                                let num = cx.as_number(val).ok().flatten().unwrap_or(0.0);
                                let init = js_to_val(num, glob_ty.content());
                                let glob = Global::new(&mut store, init, glob_ty.mutability());
                                let _ = linker.define(mod_name, field_name, Extern::Global(glob));
                            }
                            ExternType::Table(tab_ty) => {
                                match Table::new(&mut store, *tab_ty, Val::FuncRef(FuncRef::null())) {
                                    Ok(tab) => {
                                        let _ = linker.define(mod_name, field_name, Extern::Table(tab));
                                    }
                                    Err(e) => {
                                        cx.unroot(root);
                                        return Ok((false, format!("{e}"), 0.0, Vec::new(), String::new(), 0.0));
                                    }
                                }
                            }
                        }
                    }
                    if let Some(root) = import_root {
                        cx.unroot(root);
                    }

                    store.data_mut().cx_ptr = (cx as *mut Cx<'_>) as usize;
                    let pre = match linker.instantiate(&mut store, &module) {
                        Ok(p) => p,
                        Err(e) => {
                            store.data_mut().cx_ptr = 0;
                            if let Some(root) = store.data_mut().thrown.take() {
                                let value = cx.rooted(root)?;
                                cx.unroot(root);
                                return Err(Throw::Value(value));
                            }
                            return Ok((false, format!("{e}"), 0.0, Vec::new(), String::new(), 0.0));
                        }
                    };
                    let instance = match pre.start(&mut store) {
                        Ok(i) => i,
                        Err(e) => {
                            store.data_mut().cx_ptr = 0;
                            if let Some(root) = store.data_mut().thrown.take() {
                                let value = cx.rooted(root)?;
                                cx.unroot(root);
                                return Err(Throw::Value(value));
                            }
                            return Ok((false, format!("{e}"), 0.0, Vec::new(), String::new(), 0.0));
                        }
                    };
                    store.data_mut().cx_ptr = 0;

                    let mut exp_list = Vec::new();
                    let mut primary_mem_name = String::new();
                    let mut primary_mem_bytes = 0usize;
                    for exp in instance.exports(&store) {
                        let name = exp.name().to_string();
                        let kind = match exp.into_extern() {
                            Extern::Func(_) => "function",
                            Extern::Table(_) => "table",
                            Extern::Global(_) => "global",
                            Extern::Memory(mem) => {
                                if primary_mem_name.is_empty() {
                                    primary_mem_name = name.clone();
                                    primary_mem_bytes = mem.data(&store).len();
                                }
                                "memory"
                            }
                        };
                        exp_list.push(name);
                        exp_list.push(kind.to_string());
                    }

                    let id = NEXT_INST_ID.fetch_add(1, Ordering::Relaxed);
                    store.data_mut().inst_id = id;
                    store.data_mut().instance = Some(instance);
                    instances().lock().unwrap().insert(id, WasmInstance { store, instance });
                    Ok((true, String::new(), f64::from(id), exp_list, primary_mem_name, primary_mem_bytes as f64))
                },
            )
        })
        .and_then(|m| {
            m.function(
                "memorySyncToJs",
                |cx: &mut Cx, inst_id: f64, mem_name: String, view: TypedArray<u8>| -> Result<bool, Throw> {
                    with_instance(inst_id as u32, |ctx, instance| {
                        let Some(mem) = find_memory(&ctx, &instance, &mem_name) else {
                            return Ok(false);
                        };
                        let src = mem.data(&ctx);
                        let dst = cx.slice_mut(view)?;
                        let n = src.len().min(dst.len());
                        dst[..n].copy_from_slice(&src[..n]);
                        Ok(true)
                    })
                    .unwrap_or(Ok(false))
                },
            )
        })
        .and_then(|m| {
            m.function(
                "memorySyncFromJs",
                |cx: &mut Cx, inst_id: f64, mem_name: String, view: TypedArray<u8>| -> Result<bool, Throw> {
                    with_instance(inst_id as u32, |mut ctx, instance| {
                        let Some(mem) = find_memory(&ctx, &instance, &mem_name) else {
                            return Ok(false);
                        };
                        let src = cx.slice(view)?;
                        let dst = mem.data_mut(&mut ctx);
                        let n = src.len().min(dst.len());
                        dst[..n].copy_from_slice(&src[..n]);
                        Ok(true)
                    })
                    .unwrap_or(Ok(false))
                },
            )
        })
        .and_then(|m| {
            m.function(
                "memoryGrow",
                |cx: &mut Cx, inst_id: f64, mem_name: String, delta: f64, view: Option<TypedArray<u8>>| -> Result<(bool, f64, f64), Throw> {
                    with_instance(inst_id as u32, |mut ctx, instance| {
                        let Some(mem) = find_memory(&ctx, &instance, &mem_name) else {
                            return Ok((false, -1.0, 0.0));
                        };
                        if let Some(v) = view {
                            let src = cx.slice(v)?;
                            let dst = mem.data_mut(&mut ctx);
                            let n = src.len().min(dst.len());
                            dst[..n].copy_from_slice(&src[..n]);
                        }
                        match mem.grow(&mut ctx, delta as u32) {
                            Ok(prev) => {
                                let new_bytes = mem.data(&ctx).len();
                                Ok((true, prev as f64, new_bytes as f64))
                            }
                            Err(_) => Ok((false, -1.0, mem.data(&ctx).len() as f64)),
                        }
                    })
                    .unwrap_or(Ok((false, -1.0, 0.0)))
                },
            )
        })
        .and_then(|m| {
            m.function(
                "globalGet",
                |_: &mut Cx, inst_id: f64, name: String| -> (bool, f64, bool) {
                    with_instance(inst_id as u32, |ctx, instance| {
                        let Some(g): Option<Global> = instance.get_global(&ctx, &name) else {
                            return (false, 0.0, false);
                        };
                        let (v, is_i64) = val_to_js(&g.get(&ctx));
                        (true, v, is_i64)
                    })
                    .unwrap_or((false, 0.0, false))
                },
            )
        })
        .and_then(|m| {
            m.function(
                "globalSet",
                |_: &mut Cx, inst_id: f64, name: String, value: f64| -> (bool, String) {
                    with_instance(inst_id as u32, |mut ctx, instance| {
                        let Some(g) = instance.get_global(&ctx, &name) else {
                            return (false, "Global not found".into());
                        };
                        let ty = g.ty(&ctx).content();
                        let val = js_to_val(value, ty);
                        match g.set(&mut ctx, val) {
                            Ok(()) => (true, String::new()),
                            Err(e) => (false, format!("{e}")),
                        }
                    })
                    .unwrap_or_else(|| (false, "Invalid instance".into()))
                },
            )
        })
        .and_then(|m| {
            // `[length, ...]` of an exported table's elements: `1` for a function, else `0`.
            m.function("tableElements", |_: &mut Cx, inst_id: f64, name: String| -> Vec<f64> {
                with_instance(inst_id as u32, |ctx, instance| {
                    let Some(table) = instance.get_table(&ctx, &name) else {
                        return Vec::new();
                    };
                    (0..table.size(&ctx))
                        .map(|i| match table.get(&ctx, i) {
                            Some(Val::FuncRef(r)) if r.func().is_some() => 1.0,
                            _ => 0.0,
                        })
                        .collect()
                })
                .unwrap_or_default()
            })
        })
        .and_then(|m| {
            m.function(
                "callFunc",
                |cx: &mut Cx,
                 inst_id: f64,
                 name: String,
                 table_index: f64,
                 args: Vec<f64>,
                 mem_name: String,
                 mem_view: Option<TypedArray<u8>>|
                 -> Result<(bool, String, Vec<f64>, f64), Throw> {
                    // Root `mem_view` BEFORE calling into wasm so handles survive re-entrant JS callbacks.
                    let view_root = match mem_view {
                        Some(v) => Some(cx.root(v)?),
                        None => None,
                    };

                    let res = with_instance(inst_id as u32, |mut ctx, instance| -> Result<(bool, String, Vec<f64>, f64), Throw> {
                        // Sync JS ArrayBuffer -> wasmi Memory before call
                        let mem_opt = find_memory(&ctx, &instance, &mem_name);
                        if let (Some(mem), Some(vr)) = (mem_opt, view_root) {
                            let view_val = cx.rooted(vr)?;
                            if let Some(ta) = cx.as_typed_array::<u8>(view_val)? {
                                let src = cx.slice(ta)?;
                                let dst = mem.data_mut(&mut ctx);
                                let n = src.len().min(dst.len());
                                dst[..n].copy_from_slice(&src[..n]);
                            }
                        }

                        // `table_index >= 0`: the function in element `table_index` of the exported
                        // table `name` (an indirect call, as emscripten's glue makes them).
                        let target = if table_index >= 0.0 {
                            instance
                                .get_table(&ctx, &name)
                                .and_then(|table| table.get(&ctx, table_index as u32))
                                .and_then(|val| match val {
                                    Val::FuncRef(r) => r.func().copied(),
                                    _ => None,
                                })
                        } else {
                            instance.get_func(&ctx, &name)
                        };
                        let Some(func) = target else {
                            return Ok((false, format!("Export '{name}' is not a function"), Vec::new(), 0.0));
                        };
                        let fty = func.ty(&ctx);
                        let wasm_args: Vec<Val> = fty
                            .params()
                            .iter()
                            .enumerate()
                            .map(|(i, &ty)| js_to_val(args.get(i).copied().unwrap_or(0.0), ty))
                            .collect();
                        let mut results = vec![Val::I32(0); fty.results().len()];

                        let (prev_cx, prev_mem, prev_view) = {
                            let data = ctx.data_mut();
                            let prev = (data.cx_ptr, data.active_mem, data.active_view);
                            data.cx_ptr = (cx as *mut Cx<'_>) as usize;
                            data.active_mem = mem_opt;
                            data.active_view = view_root;
                            prev
                        };
                        let call_res = func.call(&mut ctx, &wasm_args, &mut results);
                        {
                            let data = ctx.data_mut();
                            data.cx_ptr = prev_cx;
                            data.active_mem = prev_mem;
                            data.active_view = prev_view;
                        }

                        if let Err(err) = call_res {
                            if let Some(root) = ctx.data_mut().thrown.take() {
                                let value = cx.rooted(root)?;
                                cx.unroot(root);
                                return Err(Throw::Value(value));
                            }
                            return Ok((false, format!("{err}"), Vec::new(), 0.0));
                        }

                        // Sync wasmi Memory -> JS ArrayBuffer after call
                        let mut new_mem_len = 0usize;
                        if let Some(mem) = mem_opt {
                            let src = mem.data(&ctx);
                            new_mem_len = src.len();
                            if let Some(vr) = view_root {
                                let view_val = cx.rooted(vr)?;
                                if let Some(ta) = cx.as_typed_array::<u8>(view_val)? {
                                    let dst = cx.slice_mut(ta)?;
                                    if dst.len() == src.len() {
                                        dst.copy_from_slice(src);
                                    }
                                }
                            }
                        }

                        let js_results: Vec<f64> = results.iter().map(|v| val_to_js(v).0).collect();
                        Ok((true, String::new(), js_results, new_mem_len as f64))
                    });

                    if let Some(vr) = view_root {
                        cx.unroot(vr);
                    }
                    match res {
                        Some(r) => r,
                        None => Ok((false, "Invalid WebAssembly.Instance".into(), Vec::new(), 0.0)),
                    }
                },
            )
        })
        .expect("vela:node/wasm installs");
}
