// Calls between JavaScript and an addon, by every road the VM takes: see calls.cjs.
#include <node_api.h>
#include <stdbool.h>
#include <string.h>

#define ROOM 8

// A failed call that left no exception: its status, negated.
static napi_value failed(napi_env env, napi_status status) {
  bool pending = false;
  napi_is_exception_pending(env, &pending);
  if (pending) return NULL;
  napi_value out;
  napi_create_int32(env, -(int)status, &out);
  return out;
}

// call(function, receiver, ...args)
static napi_value call(napi_env env, napi_callback_info info) {
  size_t argc = ROOM;
  napi_value args[ROOM], out = NULL;
  napi_get_cb_info(env, info, &argc, args, NULL, NULL);
  napi_status status = napi_call_function(env, args[1], args[0], argc - 2, args + 2, &out);
  return status == napi_ok ? out : failed(env, status);
}

// construct(constructor, ...args)
static napi_value construct(napi_env env, napi_callback_info info) {
  size_t argc = ROOM;
  napi_value args[ROOM], out = NULL;
  napi_get_cb_info(env, info, &argc, args, NULL, NULL);
  napi_status status = napi_new_instance(env, args[0], argc - 1, args + 1, &out);
  return status == napi_ok ? out : failed(env, status);
}

// attempt(function): whether it threw, and what, cleared here.
static napi_value attempt(napi_env env, napi_callback_info info) {
  size_t argc = 1;
  napi_value function, receiver, out, pair, flag;
  bool threw = false;
  napi_get_cb_info(env, info, &argc, &function, NULL, NULL);
  napi_get_undefined(env, &receiver);
  napi_get_undefined(env, &out);
  napi_call_function(env, receiver, function, 0, NULL, &out);
  napi_is_exception_pending(env, &threw);
  if (threw) napi_get_and_clear_last_exception(env, &out);
  napi_create_array(env, &pair);
  napi_get_boolean(env, threw, &flag);
  napi_set_element(env, pair, 0, flag);
  napi_set_element(env, pair, 1, out);
  return pair;
}

// sum(function, n): the sum of function(i) for i below n, each called in a scope of its own.
static napi_value sum(napi_env env, napi_callback_info info) {
  size_t argc = 2;
  napi_value args[2], receiver, out;
  double total = 0;
  uint32_t n = 0;
  napi_get_cb_info(env, info, &argc, args, &receiver, NULL);
  napi_get_value_uint32(env, args[1], &n);
  for (uint32_t i = 0; i < n; i++) {
    napi_handle_scope scope;
    napi_value arg, value;
    double number = 0;
    napi_open_handle_scope(env, &scope);
    napi_create_uint32(env, i, &arg);
    if (napi_call_function(env, receiver, args[0], 1, &arg, &value) != napi_ok) {
      napi_close_handle_scope(env, scope);
      return NULL;
    }
    napi_get_value_double(env, value, &number);
    napi_close_handle_scope(env, scope);
    total += number;
  }
  napi_create_double(env, total, &out);
  return out;
}

// given(...): how many arguments it got, the first three of them, and its receiver.
static napi_value given(napi_env env, napi_callback_info info) {
  size_t argc = 3;
  napi_value args[3], receiver, out, count;
  napi_get_cb_info(env, info, &argc, args, &receiver, NULL);
  napi_create_array(env, &out);
  napi_create_uint32(env, (uint32_t)argc, &count);
  napi_set_element(env, out, 0, count);
  for (uint32_t i = 0; i < 3; i++) napi_set_element(env, out, i + 1, args[i]);
  napi_set_element(env, out, 4, receiver);
  return out;
}

// has(object, key)
static napi_value has(napi_env env, napi_callback_info info) {
  size_t argc = 2;
  napi_value args[2], out;
  bool yes = false;
  napi_get_cb_info(env, info, &argc, args, NULL, NULL);
  napi_status status = napi_has_property(env, args[0], args[1], &yes);
  if (status != napi_ok) return failed(env, status);
  napi_get_boolean(env, yes, &out);
  return out;
}

// hasKey(object): whether it has "key"
static napi_value has_key(napi_env env, napi_callback_info info) {
  size_t argc = 1;
  napi_value object, out;
  bool yes = false;
  napi_get_cb_info(env, info, &argc, &object, NULL, NULL);
  napi_status status = napi_has_named_property(env, object, "key", &yes);
  if (status != napi_ok) return failed(env, status);
  napi_get_boolean(env, yes, &out);
  return out;
}

// text(string, size): its length in UTF-8, how much of it fits size bytes, and those bytes
// with the two after them.
static napi_value text(napi_env env, napi_callback_info info) {
  size_t argc = 2, length = 0, copied = 0;
  napi_value args[2], out, value;
  uint32_t size = 0;
  unsigned char bytes[64];
  memset(bytes, 0xee, sizeof bytes);
  napi_get_cb_info(env, info, &argc, args, NULL, NULL);
  napi_get_value_uint32(env, args[1], &size);
  napi_status status = napi_get_value_string_utf8(env, args[0], NULL, 0, &length);
  if (status != napi_ok) return failed(env, status);
  napi_get_value_string_utf8(env, args[0], (char*)bytes, size, &copied);
  napi_create_array(env, &out);
  napi_create_uint32(env, (uint32_t)length, &value);
  napi_set_element(env, out, 0, value);
  napi_create_uint32(env, (uint32_t)copied, &value);
  napi_set_element(env, out, 1, value);
  for (uint32_t i = 0; i < copied + 2; i++) {
    napi_create_uint32(env, bytes[i], &value);
    napi_set_element(env, out, i + 2, value);
  }
  return out;
}

// edit(object, key, value): sets, reads, asks for and deletes the property.
static napi_value edit(napi_env env, napi_callback_info info) {
  size_t argc = 3;
  napi_value args[3], out, value;
  bool own = false, deleted = false;
  napi_get_cb_info(env, info, &argc, args, NULL, NULL);
  napi_create_array(env, &out);
  napi_set_property(env, args[0], args[1], args[2]);
  napi_get_property(env, args[0], args[1], &value);
  napi_set_element(env, out, 0, value);
  napi_has_own_property(env, args[0], args[1], &own);
  napi_get_boolean(env, own, &value);
  napi_set_element(env, out, 1, value);
  napi_delete_property(env, args[0], args[1], &deleted);
  napi_get_boolean(env, deleted, &value);
  napi_set_element(env, out, 2, value);
  napi_get_all_property_names(env, args[0], napi_key_own_only, napi_key_all_properties, napi_key_numbers_to_strings, &value);
  napi_set_element(env, out, 3, value);
  return out;
}

// instance(value, class): the status, the answer, and the code of the exception it left.
static napi_value instance(napi_env env, napi_callback_info info) {
  size_t argc = 2;
  napi_value args[2], out, value, error;
  bool yes = false, pending = false;
  napi_get_cb_info(env, info, &argc, args, NULL, NULL);
  napi_status status = napi_instanceof(env, args[0], args[1], &yes);
  napi_is_exception_pending(env, &pending);
  if (pending) napi_get_and_clear_last_exception(env, &error);
  napi_create_array(env, &out);
  napi_create_uint32(env, status, &value);
  napi_set_element(env, out, 0, value);
  napi_get_boolean(env, yes, &value);
  napi_set_element(env, out, 1, value);
  if (pending) {
    napi_get_named_property(env, error, "code", &value);
    napi_set_element(env, out, 2, value);
  }
  return out;
}

// The new.target of a call.
static napi_value target(napi_env env, napi_callback_info info) {
  napi_value out = NULL;
  napi_get_new_target(env, info, &out);
  if (out == NULL) napi_get_null(env, &out);
  return out;
}

static napi_value nothing(napi_env env, napi_callback_info info) { return NULL; }

NAPI_MODULE_INIT() {
#define EXPORT(NAME, FUNCTION) { napi_value f; \
    napi_create_function(env, NAME, NAPI_AUTO_LENGTH, FUNCTION, NULL, &f); napi_set_named_property(env, exports, NAME, f); }
  EXPORT("call", call) EXPORT("construct", construct) EXPORT("attempt", attempt) EXPORT("sum", sum)
  EXPORT("given", given) EXPORT("has", has) EXPORT("hasKey", has_key) EXPORT("text", text)
  EXPORT("edit", edit) EXPORT("instance", instance) EXPORT("target", target) EXPORT("nothing", nothing)
  return exports;
}
