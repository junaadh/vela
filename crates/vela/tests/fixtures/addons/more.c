// Scripts, objects made with their properties and cleanup hooks that end later.
#define NAPI_EXPERIMENTAL
#define NODE_API_EXPERIMENTAL_NOGC_ENV_OPT_OUT
#include <node_api.h>
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <unistd.h>

// Node 22's headers do not have it.
NAPI_EXTERN napi_status NAPI_CDECL node_api_create_object_with_properties(
    napi_env env, napi_value prototype_or_null, const napi_value* property_names,
    const napi_value* property_values, size_t property_count, napi_value* result);

#define ARGS(n)                                                       \
  napi_value args[n] = {0};                                           \
  size_t argc = n;                                                    \
  napi_get_cb_info(env, info, &argc, args, NULL, NULL);

static napi_value number(napi_env env, int32_t n) {
  napi_value result;
  napi_create_int32(env, n, &result);
  return result;
}

// run(code): [status, whether an exception is pending, the result or the exception]
static napi_value Run(napi_env env, napi_callback_info info) {
  ARGS(1);
  napi_value value = NULL, list, flag;
  bool pending;
  napi_status status = napi_run_script(env, args[0], &value);
  napi_is_exception_pending(env, &pending);
  if (pending) napi_get_and_clear_last_exception(env, &value);
  napi_create_array(env, &list);
  napi_set_element(env, list, 0, number(env, status));
  napi_get_boolean(env, pending, &flag);
  napi_set_element(env, list, 1, flag);
  if (value) napi_set_element(env, list, 2, value);
  return list;
}

// make(prototype, names, values): the object, or a status. No prototype is NULL.
static napi_value Make(napi_env env, napi_callback_info info) {
  ARGS(3);
  napi_value names[8], values[8], result;
  uint32_t count;
  napi_valuetype type;
  napi_get_array_length(env, args[1], &count);
  for (uint32_t i = 0; i < count; i++) {
    napi_get_element(env, args[1], i, &names[i]);
    napi_get_element(env, args[2], i, &values[i]);
  }
  napi_typeof(env, args[0], &type);
  napi_status status = node_api_create_object_with_properties(env, type == napi_undefined ? NULL : args[0], names, values, count, &result);
  return status == napi_ok ? result : number(env, -(int32_t)status);
}

static void say(const char* text) {
  puts(text);
  fflush(stdout);
}

static void* later(void* handle) {
  usleep(30000);
  say("done on a thread");
  napi_remove_async_cleanup_hook(handle);
  return NULL;
}

static void at_once(napi_async_cleanup_hook_handle handle, void* arg) {
  say(arg);
  napi_remove_async_cleanup_hook(handle);
}

static void on_thread(napi_async_cleanup_hook_handle handle, void* arg) {
  say(arg);
  pthread_t thread;
  pthread_create(&thread, NULL, later, handle);
  pthread_detach(thread);
}

static void plain(void* arg) { say(arg); }

// hooks(threads)
static napi_value Hooks(napi_env env, napi_callback_info info) {
  ARGS(1);
  bool threads = false;
  napi_get_value_bool(env, args[0], &threads);
  napi_async_cleanup_hook_handle handle;
  napi_add_env_cleanup_hook(env, plain, "plain, added first");
  napi_add_async_cleanup_hook(env, at_once, "ends at once", NULL);
  napi_add_async_cleanup_hook(env, at_once, "never: removed", &handle);
  napi_status removed = napi_remove_async_cleanup_hook(handle);
  if (threads) napi_add_async_cleanup_hook(env, on_thread, "ends later", NULL);
  napi_add_env_cleanup_hook(env, plain, "plain, added last");
  printf("%d %d %d\n", removed, napi_remove_async_cleanup_hook(NULL), napi_add_async_cleanup_hook(env, NULL, NULL, NULL));
  fflush(stdout);
  return NULL;
}

NAPI_MODULE_INIT() {
  napi_value fn;
  napi_create_function(env, "run", NAPI_AUTO_LENGTH, Run, NULL, &fn);
  napi_set_named_property(env, exports, "run", fn);
  napi_create_function(env, "make", NAPI_AUTO_LENGTH, Make, NULL, &fn);
  napi_set_named_property(env, exports, "make", fn);
  napi_create_function(env, "hooks", NAPI_AUTO_LENGTH, Hooks, NULL, &fn);
  napi_set_named_property(env, exports, "hooks", fn);
  return exports;
}
