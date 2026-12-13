// A native addon written against Node-API in plain C, to check Vela runs it as Node does.
#include <node_api.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define CHECK(call)                                                   \
  do {                                                                \
    napi_status status_ = (call);                                     \
    if (status_ != napi_ok) {                                         \
      const napi_extended_error_info* info_;                          \
      napi_get_last_error_info(env, &info_);                          \
      const char* message_ = info_->error_message;                    \
      bool pending_;                                                  \
      napi_is_exception_pending(env, &pending_);                      \
      if (!pending_) napi_throw_error(env, "CHECK", message_);        \
      return NULL;                                                    \
    }                                                                 \
  } while (0)

static napi_value add(napi_env env, napi_callback_info info) {
  size_t argc = 2;
  napi_value argv[2];
  CHECK(napi_get_cb_info(env, info, &argc, argv, NULL, NULL));
  double a, b;
  if (napi_get_value_double(env, argv[0], &a) != napi_ok ||
      napi_get_value_double(env, argv[1], &b) != napi_ok) {
    napi_throw_type_error(env, "EINVAL", "add wants two numbers");
    return NULL;
  }
  napi_value result;
  CHECK(napi_create_double(env, a + b, &result));
  return result;
}

static napi_value greet(napi_env env, napi_callback_info info) {
  size_t argc = 1;
  napi_value argv[1];
  CHECK(napi_get_cb_info(env, info, &argc, argv, NULL, NULL));
  char name[64];
  size_t len;
  CHECK(napi_get_value_string_utf8(env, argv[0], name, sizeof name, &len));
  char out[128];
  snprintf(out, sizeof out, "hello, %s (%zu bytes)", name, len);
  napi_value result;
  CHECK(napi_create_string_utf8(env, out, NAPI_AUTO_LENGTH, &result));
  return result;
}

static napi_value kinds(napi_env env, napi_callback_info info) {
  size_t argc = 16;
  napi_value argv[16];
  CHECK(napi_get_cb_info(env, info, &argc, argv, NULL, NULL));
  static const char* names[] = {"undefined", "null", "boolean", "number", "string",
                                "symbol", "object", "function", "external", "bigint"};
  napi_value array;
  CHECK(napi_create_array(env, &array));
  for (size_t i = 0; i < argc; i++) {
    napi_valuetype type;
    CHECK(napi_typeof(env, argv[i], &type));
    napi_value name;
    CHECK(napi_create_string_utf8(env, names[type], NAPI_AUTO_LENGTH, &name));
    CHECK(napi_set_element(env, array, (uint32_t)i, name));
  }
  return array;
}

// map(array, f): a new array of f(item, index).
static napi_value map(napi_env env, napi_callback_info info) {
  size_t argc = 2;
  napi_value argv[2];
  CHECK(napi_get_cb_info(env, info, &argc, argv, NULL, NULL));
  bool is_array;
  CHECK(napi_is_array(env, argv[0], &is_array));
  if (!is_array) {
    napi_throw_type_error(env, NULL, "map wants an array");
    return NULL;
  }
  uint32_t length;
  CHECK(napi_get_array_length(env, argv[0], &length));
  napi_value out, global;
  CHECK(napi_create_array_with_length(env, length, &out));
  CHECK(napi_get_global(env, &global));
  for (uint32_t i = 0; i < length; i++) {
    napi_handle_scope scope;
    CHECK(napi_open_handle_scope(env, &scope));
    napi_value args[2], result;
    CHECK(napi_get_element(env, argv[0], i, &args[0]));
    CHECK(napi_create_uint32(env, i, &args[1]));
    napi_status status = napi_call_function(env, global, argv[1], 2, args, &result);
    if (status == napi_ok) status = napi_set_element(env, out, i, result);
    CHECK(napi_close_handle_scope(env, scope));
    if (status != napi_ok) return NULL;
  }
  return out;
}

// attempt(f): calls f; what it threw, caught, as {caught: error}, else {value}.
static napi_value attempt(napi_env env, napi_callback_info info) {
  size_t argc = 1;
  napi_value argv[1], undefined, result, out;
  CHECK(napi_get_cb_info(env, info, &argc, argv, NULL, NULL));
  CHECK(napi_get_undefined(env, &undefined));
  CHECK(napi_create_object(env, &out));
  napi_status status = napi_call_function(env, undefined, argv[0], 0, NULL, &result);
  if (status == napi_pending_exception) {
    napi_value error;
    CHECK(napi_get_and_clear_last_exception(env, &error));
    CHECK(napi_set_named_property(env, out, "caught", error));
  } else {
    CHECK(status);
    CHECK(napi_set_named_property(env, out, "value", result));
  }
  return out;
}

// make(): an object made with an escapable scope, keys from strings of each kind.
static napi_value inner(napi_env env) {
  napi_escapable_handle_scope scope;
  napi_value object, value, escaped;
  if (napi_open_escapable_handle_scope(env, &scope) != napi_ok) return NULL;
  napi_create_object(env, &object);
  napi_create_int32(env, -7, &value);
  napi_set_named_property(env, object, "int", value);
  napi_create_string_latin1(env, "caf\xe9", NAPI_AUTO_LENGTH, &value);
  napi_set_named_property(env, object, "latin1", value);
  static const char16_t units[] = {0x3c0, 0x2248, 0x33, 0};
  napi_create_string_utf16(env, units, NAPI_AUTO_LENGTH, &value);
  napi_set_named_property(env, object, "utf16", value);
  napi_get_boolean(env, true, &value);
  napi_set_named_property(env, object, "yes", value);
  napi_get_null(env, &value);
  napi_set_named_property(env, object, "none", value);
  napi_create_bigint_int64(env, -9007199254740993LL, &value);
  napi_set_named_property(env, object, "big", value);
  uint64_t words[] = {0, 1};
  napi_create_bigint_words(env, 1, 2, words, &value);
  napi_set_named_property(env, object, "huge", value);
  napi_escape_handle(env, scope, object, &escaped);
  napi_status again = napi_escape_handle(env, scope, object, &value);
  napi_close_escapable_handle_scope(env, scope);
  napi_value twice;
  napi_get_boolean(env, again == napi_escape_called_twice, &twice);
  napi_set_named_property(env, escaped, "escapeTwice", twice);
  return escaped;
}

static napi_value make(napi_env env, napi_callback_info info) {
  return inner(env);
}

// numbers(x): what each getter makes of x.
static napi_value numbers(napi_env env, napi_callback_info info) {
  size_t argc = 1;
  napi_value argv[1], out, value;
  CHECK(napi_get_cb_info(env, info, &argc, argv, NULL, NULL));
  CHECK(napi_create_array(env, &out));
  int32_t i32;
  uint32_t u32;
  int64_t i64;
  CHECK(napi_get_value_int32(env, argv[0], &i32));
  CHECK(napi_get_value_uint32(env, argv[0], &u32));
  CHECK(napi_get_value_int64(env, argv[0], &i64));
  CHECK(napi_create_int32(env, i32, &value));
  CHECK(napi_set_element(env, out, 0, value));
  CHECK(napi_create_uint32(env, u32, &value));
  CHECK(napi_set_element(env, out, 1, value));
  CHECK(napi_create_int64(env, i64, &value));
  CHECK(napi_set_element(env, out, 2, value));
  return out;
}

// bigints(x): int64 and uint64 views of a bigint, and whether each was lossless.
static napi_value bigints(napi_env env, napi_callback_info info) {
  size_t argc = 1;
  napi_value argv[1], out, value;
  CHECK(napi_get_cb_info(env, info, &argc, argv, NULL, NULL));
  int64_t i;
  uint64_t u;
  bool li, lu;
  CHECK(napi_get_value_bigint_int64(env, argv[0], &i, &li));
  CHECK(napi_get_value_bigint_uint64(env, argv[0], &u, &lu));
  char text[128];
  snprintf(text, sizeof text, "%lld %d %llu %d", (long long)i, li, (unsigned long long)u, lu);
  CHECK(napi_create_string_utf8(env, text, NAPI_AUTO_LENGTH, &out));
  return out;
}

// Counter: a class whose instances wrap a native count.
typedef struct {
  double count;
} Counter;

static void counter_free(napi_env env, void* data, void* hint) { free(data); }

static napi_value counter_new(napi_env env, napi_callback_info info) {
  size_t argc = 1;
  napi_value argv[1], this_arg, target;
  CHECK(napi_get_cb_info(env, info, &argc, argv, &this_arg, NULL));
  CHECK(napi_get_new_target(env, info, &target));
  if (target == NULL) {
    napi_throw_type_error(env, NULL, "Counter needs new");
    return NULL;
  }
  Counter* counter = malloc(sizeof *counter);
  counter->count = 0;
  if (argc > 0) {
    napi_valuetype type;
    CHECK(napi_typeof(env, argv[0], &type));
    if (type == napi_number) CHECK(napi_get_value_double(env, argv[0], &counter->count));
  }
  CHECK(napi_wrap(env, this_arg, counter, counter_free, NULL, NULL));
  return this_arg;
}

static Counter* unwrap(napi_env env, napi_callback_info info) {
  napi_value this_arg;
  if (napi_get_cb_info(env, info, NULL, NULL, &this_arg, NULL) != napi_ok) return NULL;
  Counter* counter;
  if (napi_unwrap(env, this_arg, (void**)&counter) != napi_ok) {
    napi_throw_type_error(env, NULL, "not a Counter");
    return NULL;
  }
  return counter;
}

static napi_value counter_increment(napi_env env, napi_callback_info info) {
  Counter* counter = unwrap(env, info);
  if (!counter) return NULL;
  counter->count += 1;
  napi_value result;
  CHECK(napi_create_double(env, counter->count, &result));
  return result;
}

static napi_value counter_get(napi_env env, napi_callback_info info) {
  Counter* counter = unwrap(env, info);
  if (!counter) return NULL;
  napi_value result;
  CHECK(napi_create_double(env, counter->count, &result));
  return result;
}

static napi_value counter_set(napi_env env, napi_callback_info info) {
  size_t argc = 1;
  napi_value argv[1];
  CHECK(napi_get_cb_info(env, info, &argc, argv, NULL, NULL));
  Counter* counter = unwrap(env, info);
  if (!counter) return NULL;
  CHECK(napi_get_value_double(env, argv[0], &counter->count));
  return NULL;
}

static napi_value counter_kind(napi_env env, napi_callback_info info) {
  napi_value result;
  CHECK(napi_create_string_utf8(env, "counter", NAPI_AUTO_LENGTH, &result));
  return result;
}

// bytes(buffer): the sum of a Uint8Array's (or Buffer's) bytes, and a new buffer reversed.
static napi_value bytes(napi_env env, napi_callback_info info) {
  size_t argc = 1;
  napi_value argv[1], out, sum, copy;
  CHECK(napi_get_cb_info(env, info, &argc, argv, NULL, NULL));
  napi_typedarray_type type;
  size_t length, offset;
  void* data;
  napi_value buffer;
  CHECK(napi_get_typedarray_info(env, argv[0], &type, &length, &data, &buffer, &offset));
  unsigned total = 0;
  unsigned char reversed[256];
  for (size_t i = 0; i < length && i < 256; i++) {
    total += ((unsigned char*)data)[i];
    reversed[length - 1 - i] = ((unsigned char*)data)[i];
  }
  ((unsigned char*)data)[0] = 99;
  CHECK(napi_create_object(env, &out));
  CHECK(napi_create_uint32(env, total, &sum));
  CHECK(napi_set_named_property(env, out, "sum", sum));
  CHECK(napi_create_uint32(env, type, &sum));
  CHECK(napi_set_named_property(env, out, "type", sum));
  CHECK(napi_create_uint32(env, (uint32_t)offset, &sum));
  CHECK(napi_set_named_property(env, out, "offset", sum));
  CHECK(napi_create_buffer_copy(env, length, reversed, NULL, &copy));
  CHECK(napi_set_named_property(env, out, "reversed", copy));
  void* fresh;
  napi_value ab, view;
  CHECK(napi_create_arraybuffer(env, 4, &fresh, &ab));
  memcpy(fresh, "\x01\x02\x03\x04", 4);
  CHECK(napi_create_typedarray(env, napi_uint16_array, 2, ab, 0, &view));
  CHECK(napi_set_named_property(env, out, "u16", view));
  return out;
}

// keys(object): its own enumerable string keys, and with the prototypes'.
static napi_value keys(napi_env env, napi_callback_info info) {
  size_t argc = 1;
  napi_value argv[1], out, value;
  CHECK(napi_get_cb_info(env, info, &argc, argv, NULL, NULL));
  CHECK(napi_create_object(env, &out));
  CHECK(napi_get_property_names(env, argv[0], &value));
  CHECK(napi_set_named_property(env, out, "forIn", value));
  CHECK(napi_get_all_property_names(env, argv[0], napi_key_own_only,
                                    napi_key_skip_symbols, napi_key_numbers_to_strings, &value));
  CHECK(napi_set_named_property(env, out, "own", value));
  CHECK(napi_get_all_property_names(env, argv[0], napi_key_own_only,
                                    napi_key_all_properties, napi_key_keep_numbers, &value));
  CHECK(napi_set_named_property(env, out, "all", value));
  return out;
}

// promise(ok, value): a promise settled now.
static napi_value promise(napi_env env, napi_callback_info info) {
  size_t argc = 2;
  napi_value argv[2], made;
  napi_deferred deferred;
  CHECK(napi_get_cb_info(env, info, &argc, argv, NULL, NULL));
  CHECK(napi_create_promise(env, &deferred, &made));
  bool ok;
  CHECK(napi_get_value_bool(env, argv[0], &ok));
  if (ok) {
    CHECK(napi_resolve_deferred(env, deferred, argv[1]));
  } else {
    CHECK(napi_reject_deferred(env, deferred, argv[1]));
  }
  return made;
}

// props(object, key): get/has/delete through napi_value keys, and strict equality.
static napi_value props(napi_env env, napi_callback_info info) {
  size_t argc = 2;
  napi_value argv[2], out, value;
  CHECK(napi_get_cb_info(env, info, &argc, argv, NULL, NULL));
  CHECK(napi_create_object(env, &out));
  CHECK(napi_get_property(env, argv[0], argv[1], &value));
  CHECK(napi_set_named_property(env, out, "got", value));
  bool has, own, deleted, same;
  CHECK(napi_has_property(env, argv[0], argv[1], &has));
  CHECK(napi_has_own_property(env, argv[0], argv[1], &own));
  CHECK(napi_strict_equals(env, argv[0], argv[0], &same));
  CHECK(napi_delete_property(env, argv[0], argv[1], &deleted));
  char text[64];
  snprintf(text, sizeof text, "has=%d own=%d deleted=%d same=%d", has, own, deleted, same);
  CHECK(napi_create_string_utf8(env, text, NAPI_AUTO_LENGTH, &value));
  CHECK(napi_set_named_property(env, out, "flags", value));
  return out;
}

// errors(): errors made in each way, with codes.
static napi_value errors(napi_env env, napi_callback_info info) {
  napi_value out, code, message, error;
  CHECK(napi_create_array(env, &out));
  CHECK(napi_create_string_utf8(env, "E_CODE", NAPI_AUTO_LENGTH, &code));
  CHECK(napi_create_string_utf8(env, "made", NAPI_AUTO_LENGTH, &message));
  CHECK(napi_create_error(env, code, message, &error));
  CHECK(napi_set_element(env, out, 0, error));
  CHECK(napi_create_type_error(env, NULL, message, &error));
  CHECK(napi_set_element(env, out, 1, error));
  CHECK(napi_create_range_error(env, code, message, &error));
  CHECK(napi_set_element(env, out, 2, error));
  bool is;
  CHECK(napi_is_error(env, error, &is));
  CHECK(napi_get_boolean(env, is, &error));
  CHECK(napi_set_element(env, out, 3, error));
  napi_status status = napi_create_error(env, NULL, code == NULL ? NULL : out, &error);
  CHECK(napi_create_uint32(env, status, &error));
  CHECK(napi_set_element(env, out, 4, error));
  return out;
}

// version(): Node-API's version, and whether the Node version is there.
static napi_value version(napi_env env, napi_callback_info info) {
  uint32_t napi;
  const napi_node_version* node;
  CHECK(napi_get_version(env, &napi));
  CHECK(napi_get_node_version(env, &node));
  napi_value result;
  CHECK(napi_create_uint32(env, napi >= 8 && node->major >= 18, &result));
  return result;
}

static napi_value Init(napi_env env, napi_value exports) {
  napi_property_descriptor counter_props[] = {
      {"increment", NULL, counter_increment, NULL, NULL, NULL, napi_default_method, NULL},
      {"count", NULL, NULL, counter_get, counter_set, NULL, napi_default_jsproperty, NULL},
      {"kind", NULL, counter_kind, NULL, NULL, NULL, napi_static, NULL},
  };
  napi_value counter;
  CHECK(napi_define_class(env, "Counter", NAPI_AUTO_LENGTH, counter_new, NULL, 3,
                          counter_props, &counter));
  napi_value answer;
  CHECK(napi_create_int32(env, 42, &answer));
  napi_property_descriptor props_list[] = {
      {"add", NULL, add, NULL, NULL, NULL, napi_enumerable, NULL},
      {"greet", NULL, greet, NULL, NULL, NULL, napi_enumerable, NULL},
      {"kinds", NULL, kinds, NULL, NULL, NULL, napi_enumerable, NULL},
      {"map", NULL, map, NULL, NULL, NULL, napi_enumerable, NULL},
      {"attempt", NULL, attempt, NULL, NULL, NULL, napi_enumerable, NULL},
      {"make", NULL, make, NULL, NULL, NULL, napi_enumerable, NULL},
      {"numbers", NULL, numbers, NULL, NULL, NULL, napi_enumerable, NULL},
      {"bigints", NULL, bigints, NULL, NULL, NULL, napi_enumerable, NULL},
      {"bytes", NULL, bytes, NULL, NULL, NULL, napi_enumerable, NULL},
      {"keys", NULL, keys, NULL, NULL, NULL, napi_enumerable, NULL},
      {"promise", NULL, promise, NULL, NULL, NULL, napi_enumerable, NULL},
      {"props", NULL, props, NULL, NULL, NULL, napi_enumerable, NULL},
      {"errors", NULL, errors, NULL, NULL, NULL, napi_enumerable, NULL},
      {"version", NULL, version, NULL, NULL, NULL, napi_enumerable, NULL},
      {"Counter", NULL, NULL, NULL, NULL, counter, napi_enumerable, NULL},
      {"answer", NULL, NULL, NULL, NULL, answer, napi_enumerable, NULL},
  };
  CHECK(napi_define_properties(env, exports, sizeof props_list / sizeof *props_list, props_list));
  return exports;
}

NAPI_MODULE(NODE_GYP_MODULE_NAME, Init)
