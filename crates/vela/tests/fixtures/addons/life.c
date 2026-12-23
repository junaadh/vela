// References, finalizers, instance data and cleanup hooks: how long things live.
#include <node_api.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define COUNT(a) (sizeof(a) / sizeof((a)[0]))
#define ARGS(n)                                                       \
  napi_value args[n] = {0};                                           \
  size_t argc = n;                                                    \
  napi_get_cb_info(env, info, &argc, args, NULL, NULL);

static void say(const char* what, const char* label) {
  printf("%s %s\n", what, label);
  fflush(stdout);
}

typedef struct {
  char label[32];
  napi_ref callback;
} Data;

static Data* data_of(napi_env env, napi_value label) {
  Data* data = calloc(1, sizeof *data);
  size_t length;
  napi_get_value_string_utf8(env, label, data->label, sizeof data->label, &length);
  return data;
}

static void finalize(napi_env env, void* raw, void* hint) {
  Data* data = raw;
  say(hint ? hint : "finalize", data->label);
  if (data->callback) {
    napi_value callback, receiver, label;
    napi_get_reference_value(env, data->callback, &callback);
    napi_get_undefined(env, &receiver);
    napi_create_string_utf8(env, data->label, NAPI_AUTO_LENGTH, &label);
    napi_status status = napi_call_function(env, receiver, callback, 1, &label, NULL);
    if (status != napi_ok && status != napi_pending_exception) printf("call status %d\n", status);
    napi_delete_reference(env, data->callback);
  }
  free(data);
}

static napi_value number(napi_env env, int32_t n) {
  napi_value result;
  napi_create_int32(env, n, &result);
  return result;
}

static napi_ref ref_of(napi_env env, napi_value value) {
  int64_t raw = 0;
  napi_get_value_int64(env, value, &raw);
  return (napi_ref)(intptr_t)raw;
}

static napi_value from_ref(napi_env env, napi_ref ref) {
  napi_value result;
  napi_create_int64(env, (int64_t)(intptr_t)ref, &result);
  return result;
}

// reference(value, count): the reference, or minus the status.
static napi_value Reference(napi_env env, napi_callback_info info) {
  ARGS(2);
  uint32_t count = 0;
  napi_get_value_uint32(env, args[1], &count);
  napi_ref ref;
  napi_status status = napi_create_reference(env, args[0], count, &ref);
  return status == napi_ok ? from_ref(env, ref) : number(env, -(int32_t)status);
}

static napi_value Ref(napi_env env, napi_callback_info info) {
  ARGS(1);
  uint32_t count = 99;
  napi_status status = napi_reference_ref(env, ref_of(env, args[0]), &count);
  return number(env, status == napi_ok ? (int32_t)count : -(int32_t)status);
}

static napi_value Unref(napi_env env, napi_callback_info info) {
  ARGS(1);
  uint32_t count = 99;
  napi_status status = napi_reference_unref(env, ref_of(env, args[0]), &count);
  return number(env, status == napi_ok ? (int32_t)count : -(int32_t)status);
}

// get(ref): its value, or the string "gone".
static napi_value Get(napi_env env, napi_callback_info info) {
  ARGS(1);
  napi_value result = NULL;
  napi_get_reference_value(env, ref_of(env, args[0]), &result);
  if (result == NULL) napi_create_string_utf8(env, "gone", NAPI_AUTO_LENGTH, &result);
  return result;
}

static napi_value Delete(napi_env env, napi_callback_info info) {
  ARGS(1);
  return number(env, -(int32_t)napi_delete_reference(env, ref_of(env, args[0])));
}

static napi_value kept_ref(napi_env env, napi_status status, bool wanted, napi_ref ref) {
  if (status != napi_ok) return number(env, -(int32_t)status);
  return wanted ? from_ref(env, ref) : number(env, 0);
}

// wrap(object, label, wantsReference, callback)
static napi_value Wrap(napi_env env, napi_callback_info info) {
  ARGS(4);
  Data* data = data_of(env, args[1]);
  bool wanted = false;
  napi_get_value_bool(env, args[2], &wanted);
  if (argc > 3) napi_create_reference(env, args[3], 1, &data->callback);
  napi_ref ref = NULL;
  napi_status status = napi_wrap(env, args[0], data, finalize, "unwrapped by GC:", wanted ? &ref : NULL);
  return kept_ref(env, status, wanted, ref);
}

static napi_value RemoveWrap(napi_env env, napi_callback_info info) {
  ARGS(1);
  Data* data = NULL;
  napi_status status = napi_remove_wrap(env, args[0], (void**)&data);
  if (status != napi_ok) return number(env, -(int32_t)status);
  napi_value result;
  napi_create_string_utf8(env, data->label, NAPI_AUTO_LENGTH, &result);
  free(data);
  return result;
}

// addFinalizer(object, label, wantsReference, callback)
static napi_value AddFinalizer(napi_env env, napi_callback_info info) {
  ARGS(4);
  Data* data = data_of(env, args[1]);
  bool wanted = false;
  napi_get_value_bool(env, args[2], &wanted);
  if (argc > 3) napi_create_reference(env, args[3], 1, &data->callback);
  napi_ref ref = NULL;
  napi_status status = napi_add_finalizer(env, args[0], data, finalize, NULL, wanted ? &ref : NULL);
  return kept_ref(env, status, wanted, ref);
}

static napi_value External(napi_env env, napi_callback_info info) {
  ARGS(1);
  napi_value result;
  napi_create_external(env, data_of(env, args[0]), finalize, "external:", &result);
  return result;
}

static void hook(void* label) { say("cleanup hook", label); }

static napi_value Hook(napi_env env, napi_callback_info info) {
  ARGS(1);
  Data* data = data_of(env, args[0]);
  napi_add_env_cleanup_hook(env, hook, data->label);
  return NULL;
}

static napi_value Instance(napi_env env, napi_callback_info info) {
  ARGS(1);
  napi_set_instance_data(env, data_of(env, args[0]), finalize, "instance data:");
  return NULL;
}

NAPI_MODULE_INIT() {
  napi_property_descriptor all[] = {
#define F(name, fn) {name, NULL, fn, NULL, NULL, NULL, napi_enumerable, NULL}
      F("reference", Reference), F("ref", Ref), F("unref", Unref), F("get", Get), F("del", Delete),
      F("wrap", Wrap), F("removeWrap", RemoveWrap), F("addFinalizer", AddFinalizer),
      F("external", External), F("hook", Hook), F("instance", Instance),
  };
  napi_define_properties(env, exports, COUNT(all), all);
  return exports;
}
