// Async contexts, callback scopes, async work and thread-safe functions as async_hooks and
// AsyncLocalStorage see them: see async.cjs.
#include <node_api.h>
#include <stdlib.h>

#define ROOM 8
static napi_async_context contexts[ROOM];
static int made = 0;

static napi_value number(napi_env env, int value) {
  napi_value out;
  napi_create_int32(env, value, &out);
  return out;
}

static napi_value null_if_undefined(napi_env env, napi_value value) {
  napi_valuetype type;
  napi_typeof(env, value, &type);
  return type == napi_undefined ? NULL : value;
}

static int integer(napi_env env, napi_value value) {
  int out = 0;
  napi_get_value_int32(env, value, &out);
  return out;
}

// init(resource, name): the number of the context, or the negated status.
static napi_value init(napi_env env, napi_callback_info info) {
  size_t argc = 2;
  napi_value args[2];
  bool pending = false;
  napi_get_cb_info(env, info, &argc, args, NULL, NULL);
  napi_status status = napi_async_init(env, null_if_undefined(env, args[0]), args[1], &contexts[made]);
  napi_is_exception_pending(env, &pending);
  if (pending) return NULL;
  return number(env, status == napi_ok ? made++ : -(int)status);
}

static napi_value destroy(napi_env env, napi_callback_info info) {
  size_t argc = 1;
  napi_value context;
  napi_get_cb_info(env, info, &argc, &context, NULL, NULL);
  return number(env, napi_async_destroy(env, contexts[integer(env, context)]));
}

// make(context or -1, receiver, function, ...args): what napi_make_callback gives, or its status.
static napi_value make(napi_env env, napi_callback_info info) {
  size_t argc = ROOM;
  napi_value args[ROOM], out = NULL;
  bool pending = false;
  napi_get_cb_info(env, info, &argc, args, NULL, NULL);
  int at = integer(env, args[0]);
  napi_status status = napi_make_callback(env, at < 0 ? NULL : contexts[at], args[1], args[2], argc - 3, args + 3, &out);
  if (status == napi_ok) return out;
  napi_is_exception_pending(env, &pending);
  return pending ? NULL : number(env, -(int)status);
}

// scoped(context, function): the function called in a callback scope of the context.
static napi_value scoped(napi_env env, napi_callback_info info) {
  size_t argc = 2;
  napi_value args[2], receiver, out = NULL;
  napi_callback_scope scope;
  napi_get_cb_info(env, info, &argc, args, &receiver, NULL);
  napi_status status = napi_open_callback_scope(env, NULL, contexts[integer(env, args[0])], &scope);
  if (status != napi_ok) return number(env, -(int)status);
  napi_call_function(env, receiver, args[1], 0, NULL, &out);
  status = napi_close_callback_scope(env, scope);
  return status == napi_ok ? out : number(env, -(int)status);
}

// Closing a scope when none is open.
static napi_value mismatch(napi_env env, napi_callback_info info) {
  return number(env, napi_close_callback_scope(env, (napi_callback_scope)&made));
}

typedef struct { napi_async_work work; napi_ref callback; } Job;

static void execute(napi_env env, void* data) {}

static void complete(napi_env env, napi_status status, void* data) {
  Job* job = data;
  napi_value callback, receiver;
  napi_get_reference_value(env, job->callback, &callback);
  napi_get_undefined(env, &receiver);
  napi_call_function(env, receiver, callback, 0, NULL, NULL);
  napi_delete_reference(env, job->callback);
  napi_delete_async_work(env, job->work);
  free(job);
}

// work(resource, name, callback)
static napi_value work(napi_env env, napi_callback_info info) {
  size_t argc = 3;
  napi_value args[3];
  Job* job = malloc(sizeof *job);
  napi_get_cb_info(env, info, &argc, args, NULL, NULL);
  napi_create_reference(env, args[2], 1, &job->callback);
  napi_status status = napi_create_async_work(env, null_if_undefined(env, args[0]), args[1], execute, complete, job, &job->work);
  if (status != napi_ok) {
    free(job);
    return number(env, -(int)status);
  }
  return number(env, napi_queue_async_work(env, job->work));
}

static void finalize(napi_env env, void* data, void* hint) {
  napi_value callback, receiver;
  napi_get_reference_value(env, data, &callback);
  napi_get_undefined(env, &receiver);
  napi_call_function(env, receiver, callback, 0, NULL, NULL);
  napi_delete_reference(env, data);
}

// threadsafe(resource, name, callback, finalizer): called twice from here, then released.
static napi_value threadsafe(napi_env env, napi_callback_info info) {
  size_t argc = 4;
  napi_value args[4];
  napi_ref last;
  napi_threadsafe_function function;
  napi_get_cb_info(env, info, &argc, args, NULL, NULL);
  napi_create_reference(env, args[3], 1, &last);
  napi_status status = napi_create_threadsafe_function(env, args[2], null_if_undefined(env, args[0]), args[1], 0, 1, last, finalize, NULL, NULL, &function);
  if (status != napi_ok) return number(env, -(int)status);
  napi_call_threadsafe_function(function, NULL, napi_tsfn_nonblocking);
  napi_call_threadsafe_function(function, NULL, napi_tsfn_nonblocking);
  return number(env, napi_release_threadsafe_function(function, napi_tsfn_release));
}

NAPI_MODULE_INIT() {
#define EXPORT(NAME, FUNCTION) { napi_value f; \
    napi_create_function(env, NAME, NAPI_AUTO_LENGTH, FUNCTION, NULL, &f); napi_set_named_property(env, exports, NAME, f); }
  EXPORT("init", init) EXPORT("destroy", destroy) EXPORT("make", make) EXPORT("scoped", scoped)
  EXPORT("mismatch", mismatch) EXPORT("work", work) EXPORT("threadsafe", threadsafe)
  return exports;
}
