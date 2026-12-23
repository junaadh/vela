//! Async contexts: what `async_hooks` and `AsyncLocalStorage` see of an addon's callbacks.
//! The hooks and the ids are the library's (internal/node_api.ts); without it there are none.
use crate::napi::{object_in, pass, string_in};
use crate::*;

/// The library's functions, by their place in [NAMES].
#[derive(Clone, Copy)]
enum Function {
    New,
    Destroy,
    Enter,
    Leave,
    ThrowsUncaught,
}

const NAMES: [&str; 5] = ["newResource", "destroyResource", "enterScope", "leaveScope", "throwsUncaught"];

pub(crate) type Functions = [Root; NAMES.len()];

/// What callbacks run in, Node's `AsyncResource`: the library's object for it, if there is
/// a library. [Resource::destroy] ends it.
#[derive(Clone, Copy)]
pub(crate) struct Resource(Option<Root>);

fn function(env: &Env, cx: &mut Cx<'_>, which: Function) -> std::result::Result<Option<JsValue>, Throw> {
    let functions = match (env.async_functions.get(), env.library) {
        (Some(functions), _) => functions,
        (None, None) => return Ok(None),
        (None, Some(library)) => {
            let load = cx.rooted(library.node_api)?;
            let module = cx.call(load, cx.undefined(), &[])?;
            let module = cx.push_handle(module)?;
            let mut functions = [library.node_api; NAMES.len()];
            for (root, name) in functions.iter_mut().zip(NAMES) {
                let function = cx.get(cx.handle_at(module)?, name)?;
                *root = cx.root(function)?;
            }
            env.async_functions.set(Some(functions));
            functions
        }
    };
    cx.rooted(functions[which as usize]).map(Some)
}

impl Resource {
    /// One for `resource`, or a new object, named `name`: the `init` hooks hear of it.
    pub(crate) fn new(env: &Env, cx: &mut Cx<'_>, resource: napi_value, name: napi_value) -> Result<Resource> {
        let resource = if resource.is_null() {
            let made = cx.new_object()?;
            cx.push_handle(made)?
        } else {
            object_in(env, cx, resource)?
        };
        let name = string_in(env, cx, name)?;
        let Some(new) = function(env, cx, Function::New)? else {
            return Ok(Resource(None));
        };
        let made = cx.call(new, cx.undefined(), &[cx.handle_at(resource)?, cx.handle_at(name)?])?;
        Ok(Resource(Some(cx.root(made)?)))
    }

    /// The `destroy` hooks hear of it, later.
    pub(crate) fn destroy(self, env: &Env, cx: &mut Cx<'_>) -> std::result::Result<(), Throw> {
        if let Some(root) = self.0
            && let Some(destroy) = function(env, cx, Function::Destroy)?
        {
            let made = cx.rooted(root)?;
            cx.unroot(root);
            cx.call(destroy, cx.undefined(), &[made])?;
        }
        Ok(())
    }

    /// Opens a callback scope of it, which [leave] closes.
    pub(crate) fn enter(self, env: &Env, cx: &mut Cx<'_>) -> std::result::Result<(), Throw> {
        enter(env, cx, self, None)
    }
}

fn enter(env: &Env, cx: &mut Cx<'_>, resource: Resource, receiver: Option<Handle>) -> std::result::Result<(), Throw> {
    // The first one loads the library, which ends the values had before.
    if let Some(enter) = function(env, cx, Function::Enter)? {
        let made = resource.0.map(|root| cx.rooted(root)).transpose()?.unwrap_or(cx.undefined());
        let receiver = receiver.map(|at| cx.handle_at(at)).transpose()?.unwrap_or(cx.undefined());
        cx.call(enter, cx.undefined(), &[made, receiver])?;
    }
    Ok(())
}

/// Closes the callback scope opened last; when what ran in it `failed`, the `after` hooks do
/// not hear of it. One whose exception goes uncaught stays open for the listeners, and closes
/// after them.
pub(crate) fn leave(env: &Env, cx: &mut Cx<'_>, failed: bool) -> std::result::Result<(), Throw> {
    if let Some(leave) = function(env, cx, Function::Leave)? {
        cx.call(leave, cx.undefined(), &[cx.boolean(failed)])?;
    }
    Ok(())
}

/// Whether what a thread-safe function threw goes uncaught: if not, a warning told of it.
pub(crate) fn throws_uncaught(env: &Env, cx: &mut Cx<'_>) -> std::result::Result<bool, Throw> {
    let Some(throws) = function(env, cx, Function::ThrowsUncaught)? else {
        return Ok(true);
    };
    let answer = cx.call(throws, cx.undefined(), &[cx.number(f64::from(env.version))])?;
    Ok(cx.as_bool(answer)? != Some(false))
}

/// The number in a `napi_async_context`.
fn number(context: napi_async_context) -> Result<u32> {
    (context as usize).checked_sub(1).map(|at| at as u32).ok_or(Fail::Status(NAPI_INVALID_ARG))
}

fn context_at(env: &Env, context: napi_async_context) -> Result<Resource> {
    env.async_contexts.borrow_mut().get_mut(number(context)?).copied().ok_or(Fail::Status(NAPI_INVALID_ARG))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_async_init(env: napi_env, resource: napi_value, name: napi_value, result: *mut napi_async_context) -> napi_status {
    run(env, |env, cx| {
        if name.is_null() || result.is_null() {
            return Err(Fail::Status(NAPI_INVALID_ARG));
        }
        let made = Resource::new(env, cx, resource, name)?;
        let at = env.async_contexts.borrow_mut().insert(made);
        write(result, (at as usize + 1) as napi_async_context)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_async_destroy(env: napi_env, context: napi_async_context) -> napi_status {
    run(env, |env, cx| {
        let resource = env.async_contexts.borrow_mut().remove(number(context)?).ok_or(Fail::Status(NAPI_INVALID_ARG))?;
        Ok(resource.destroy(env, cx)?)
    })
}

/// The scope is that of `context`: Node ignores the resource given here.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_open_callback_scope(
    env: napi_env,
    _resource: napi_value,
    context: napi_async_context,
    result: *mut napi_callback_scope,
) -> napi_status {
    run(env, |env, cx| {
        if result.is_null() {
            return Err(Fail::Status(NAPI_INVALID_ARG));
        }
        context_at(env, context)?.enter(env, cx)?;
        let open = env.callback_scopes.get() + 1;
        env.callback_scopes.set(open);
        write(result, open as napi_callback_scope)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_close_callback_scope(env: napi_env, scope: napi_callback_scope) -> napi_status {
    // SAFETY: as in [run].
    match unsafe { env.as_ref() } {
        // Not the last error, as in Node.
        Some(env) if !scope.is_null() && env.callback_scopes.get() == 0 => return NAPI_CALLBACK_SCOPE_MISMATCH,
        _ => {}
    }
    run(env, |env, cx| {
        if scope.is_null() {
            return Err(Fail::Status(NAPI_INVALID_ARG));
        }
        env.callback_scopes.set(env.callback_scopes.get() - 1);
        Ok(leave(env, cx, false)?)
    })
}

/// Calls `func` in `context`, or in none. The loop runs the ticks and jobs after each
/// callback it calls, so whatever calls this is inside the outermost scope.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_make_callback(
    env: napi_env,
    context: napi_async_context,
    recv: napi_value,
    func: napi_value,
    argc: usize,
    argv: *const napi_value,
    result: *mut napi_value,
) -> napi_status {
    run_js(env, |env, cx| {
        let recv = object_in(env, cx, recv)?;
        let function = handle_of(func)?;
        if cx.kind(cx.handle_at(function)?)? != Kind::Function {
            return Err(Fail::Status(NAPI_INVALID_ARG));
        }
        let resource = if context.is_null() { Resource(None) } else { context_at(env, context)? };
        enter(env, cx, resource, Some(recv))?;
        let returned = pass(cx, argc, argv)
            .and_then(|()| Ok(cx.call_passed(cx.handle_at(function)?, cx.handle_at(recv)?, argc)?))
            .and_then(|returned| to_napi(cx, returned));
        let returned = match returned {
            // Pending, which keeps it while the scope closes.
            Err(Fail::Thrown(thrown)) => {
                env.throw(cx, thrown);
                Err(Fail::Status(NAPI_PENDING_EXCEPTION))
            }
            returned => returned,
        };
        leave(env, cx, returned.is_err())?;
        let returned = returned?;
        if !result.is_null() {
            write(result, returned)?;
        }
        Ok(())
    })
}
