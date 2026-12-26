// Thread-safe functions called from threads beside many that nobody calls: see ready.cjs.
#include <node_api.h>
#include <pthread.h>
#include <stdlib.h>

#define THREADS 3

struct shared {
  napi_threadsafe_function function;
  napi_ref ended;
  int each;
  int waiting; // Calls that came once the function was given up.
  pthread_t threads[THREADS];
};

static void call(napi_env env, napi_value callback, void* context, void* data) {
  struct shared* shared = context;
  if (env == NULL) {
    shared->waiting++;
    return;
  }
  napi_value receiver, value;
  napi_get_undefined(env, &receiver);
  napi_create_int32(env, (int)(intptr_t)data, &value);
  napi_call_function(env, receiver, callback, 1, &value, NULL);
}

static void ended(napi_env env, void* data, void* hint) {
  struct shared* shared = data;
  napi_value receiver, callback, waiting;
  napi_get_undefined(env, &receiver);
  napi_get_reference_value(env, shared->ended, &callback);
  napi_create_int32(env, shared->waiting, &waiting);
  for (int i = 0; i < THREADS && shared->each; i++) pthread_join(shared->threads[i], NULL);
  napi_call_function(env, receiver, callback, 1, &waiting, NULL);
  napi_delete_reference(env, shared->ended);
  free(shared);
}

static void* caller(void* data) {
  struct shared* shared = data;
  napi_threadsafe_function function = shared->function;
  int each = shared->each;
  for (int i = 1; i <= each; i++) napi_call_threadsafe_function(function, (void*)(intptr_t)i, napi_tsfn_blocking);
  napi_release_threadsafe_function(function, napi_tsfn_release);
  return NULL;
}

static struct shared* make(napi_env env, napi_value callback, napi_value end, int limit, int users) {
  struct shared* shared = calloc(1, sizeof *shared);
  napi_value name;
  napi_create_string_utf8(env, "ready", NAPI_AUTO_LENGTH, &name);
  napi_create_reference(env, end, 1, &shared->ended);
  napi_create_threadsafe_function(env, callback, NULL, name, limit, users, shared, ended, shared, call, &shared->function);
  return shared;
}

// threads(callback, ended, each): each of three threads calls it that often.
static napi_value threads(napi_env env, napi_callback_info info) {
  size_t argc = 3;
  napi_value args[3];
  napi_get_cb_info(env, info, &argc, args, NULL, NULL);
  struct shared* shared = make(env, args[0], args[1], 0, THREADS);
  napi_get_value_int32(env, args[2], &shared->each);
  for (int i = 0; i < THREADS; i++) pthread_create(&shared->threads[i], NULL, caller, shared);
  return NULL;
}

// abort(callback, ended): called twice and then given up at once.
static napi_value give_up(napi_env env, napi_callback_info info) {
  size_t argc = 2;
  napi_value args[2];
  napi_get_cb_info(env, info, &argc, args, NULL, NULL);
  struct shared* shared = make(env, args[0], args[1], 0, 1);
  napi_call_threadsafe_function(shared->function, NULL, napi_tsfn_nonblocking);
  napi_call_threadsafe_function(shared->function, NULL, napi_tsfn_nonblocking);
  napi_release_threadsafe_function(shared->function, napi_tsfn_abort);
  return NULL;
}

// idle(callback): one that does not keep the program running.
static napi_value idle(napi_env env, napi_callback_info info) {
  size_t argc = 1;
  napi_value callback;
  napi_get_cb_info(env, info, &argc, &callback, NULL, NULL);
  napi_unref_threadsafe_function(env, make(env, callback, callback, 0, 1)->function);
  return NULL;
}

// names(object): napi_get_property_names.
static napi_value names(napi_env env, napi_callback_info info) {
  size_t argc = 1;
  napi_value object, out;
  napi_get_cb_info(env, info, &argc, &object, NULL, NULL);
  napi_get_property_names(env, object, &out);
  return out;
}

NAPI_MODULE_INIT() {
#define EXPORT(NAME, FUNCTION) { napi_value f; \
    napi_create_function(env, NAME, NAPI_AUTO_LENGTH, FUNCTION, NULL, &f); napi_set_named_property(env, exports, NAME, f); }
  EXPORT("threads", threads) EXPORT("abort", give_up) EXPORT("idle", idle) EXPORT("names", names)
  return exports;
}
