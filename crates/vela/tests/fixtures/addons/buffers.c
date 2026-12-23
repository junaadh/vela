// Memory an addon owns under array buffers, detaching, shared array buffers and views.
#define NAPI_VERSION 10
#include <node_api.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

// Newer than the headers this may be built with.
extern napi_status node_api_is_sharedarraybuffer(napi_env env, napi_value value, bool* result);
extern napi_status node_api_create_sharedarraybuffer(napi_env env, size_t length, void** data, napi_value* result);
extern napi_status node_api_create_external_sharedarraybuffer(
    napi_env env, void* data, size_t length, void (*finalize)(void* data, void* hint), void* hint, napi_value* result);

#define ARGS(n)                                              \
  size_t argc = n;                                           \
  napi_value argv[n];                                        \
  napi_get_cb_info(env, info, &argc, argv, NULL, NULL)

// The memory made last, which stays readable: it is freed by its finalizer alone.
static unsigned char* last;

typedef struct {
  char* label;
  void* start;
} Memory;

static void say(const char* what, const char* label) {
  char line[200];
  int n = snprintf(line, sizeof line, "%s %s\n", what, label);
  if (write(1, line, (size_t)n) < 0) abort();
}

static void let_go(void* data, void* hint) {
  Memory* memory = hint;
  say(data == NULL ? "freed nothing:" : "freed", memory->label);
  free(memory->start);
  free(memory->label);
  free(memory);
}

static void finalize(napi_env env, void* data, void* hint) {
  napi_value global;
  if (napi_get_global(env, &global) != napi_ok) say("no JavaScript for", ((Memory*)hint)->label);
  let_go(data, hint);
}

static uint32_t number(napi_env env, napi_value value) {
  uint32_t n = 0;
  napi_get_value_uint32(env, value, &n);
  return n;
}

static Memory* memory(napi_env env, size_t length, napi_value label, uint32_t off) {
  Memory* made = malloc(sizeof *made);
  size_t size;
  napi_get_value_string_utf8(env, label, NULL, 0, &size);
  made->label = malloc(size + 1);
  napi_get_value_string_utf8(env, label, made->label, size + 1, &size);
  made->start = malloc(length + 16);
  last = (unsigned char*)made->start + off;
  for (size_t i = 0; i < length; i++) last[i] = (unsigned char)(i + 1);
  return made;
}

static napi_value result(napi_env env, napi_status status, napi_value value) {
  bool pending = false;
  napi_is_exception_pending(env, &pending);
  if (pending) return NULL;
  if (status != napi_ok) napi_create_int32(env, status, &value);
  return value;
}

// (length, label, off): an external Buffer.
static napi_value external_buffer(napi_env env, napi_callback_info info) {
  ARGS(3);
  size_t length = number(env, argv[0]);
  Memory* made = memory(env, length, argv[1], number(env, argv[2]));
  napi_value value = NULL;
  return result(env, napi_create_external_buffer(env, length, last, finalize, made, &value), value);
}

static napi_value external_arraybuffer(napi_env env, napi_callback_info info) {
  ARGS(3);
  size_t length = number(env, argv[0]);
  Memory* made = memory(env, length, argv[1], number(env, argv[2]));
  napi_value value = NULL;
  return result(env, napi_create_external_arraybuffer(env, last, length, finalize, made, &value), value);
}

static napi_value external_nothing(napi_env env, napi_callback_info info) {
  ARGS(1);
  Memory* made = memory(env, 0, argv[0], 0);
  napi_value value = NULL;
  return result(env, napi_create_external_buffer(env, 0, NULL, finalize, made, &value), value);
}

static unsigned char forever[8] = {9, 8, 7, 6, 5, 4, 3, 2};
static napi_value external_static(napi_env env, napi_callback_info info) {
  napi_value value = NULL;
  return result(env, napi_create_external_buffer(env, sizeof forever, forever, NULL, NULL, &value), value);
}

static napi_value external_shared(napi_env env, napi_callback_info info) {
  ARGS(2);
  size_t length = number(env, argv[0]);
  Memory* made = memory(env, length, argv[1], 0);
  napi_value value = NULL;
  return result(env, node_api_create_external_sharedarraybuffer(env, last, length, let_go, made, &value), value);
}

static napi_value shared(napi_env env, napi_callback_info info) {
  ARGS(1);
  napi_value value = NULL;
  void* data = NULL;
  napi_status status = node_api_create_sharedarraybuffer(env, number(env, argv[0]), &data, &value);
  last = data;
  return result(env, status, value);
}

static napi_value plain(napi_env env, napi_callback_info info) {
  ARGS(1);
  napi_value value = NULL;
  void* data = NULL;
  napi_status status = napi_create_arraybuffer(env, number(env, argv[0]), &data, &value);
  last = data;
  return result(env, status, value);
}

// (at, value): writes the memory made last, as the addon.
static napi_value poke(napi_env env, napi_callback_info info) {
  ARGS(2);
  last[number(env, argv[0])] = (unsigned char)number(env, argv[1]);
  return NULL;
}

static napi_value peek(napi_env env, napi_callback_info info) {
  ARGS(1);
  napi_value value;
  napi_create_uint32(env, last[number(env, argv[0])], &value);
  return value;
}

static napi_value detach(napi_env env, napi_callback_info info) {
  ARGS(1);
  napi_value value;
  napi_create_int32(env, napi_detach_arraybuffer(env, argv[0]), &value);
  return value;
}

// What each question about a value answers: its status, or yes or no.
static napi_value kinds(napi_env env, napi_callback_info info) {
  ARGS(1);
  napi_status (*const ask[])(napi_env, napi_value, bool*) = {
      napi_is_arraybuffer, node_api_is_sharedarraybuffer, napi_is_detached_arraybuffer,
      napi_is_typedarray, napi_is_dataview, napi_is_buffer};
  const char* const names[] = {"arraybuffer", "shared", "detached", "typedarray", "dataview", "buffer"};
  char text[200] = "";
  for (int i = 0; i < 6; i++) {
    bool yes = false;
    napi_status status = ask[i](env, argv[0], &yes);
    if (status != napi_ok) snprintf(text + strlen(text), sizeof text - strlen(text), "%s:%d ", names[i], status);
    else if (yes) snprintf(text + strlen(text), sizeof text - strlen(text), "%s ", names[i]);
  }
  napi_value value;
  napi_create_string_utf8(env, text, NAPI_AUTO_LENGTH, &value);
  return value;
}

// What the four functions that describe a value say of it.
static napi_value describe(napi_env env, napi_callback_info info) {
  ARGS(1);
  char text[400] = "";
  size_t length = 0, offset = 0;
  unsigned char* data = NULL;
  napi_typedarray_type type = 0;
  napi_value buffer = NULL;
  napi_status status = napi_get_arraybuffer_info(env, argv[0], (void**)&data, &length);
  int n = snprintf(text, sizeof text, "arraybuffer %d %zu %d", status, length, length > 0 ? data[0] : -1);
  length = 0;
  status = napi_get_typedarray_info(env, argv[0], &type, &length, (void**)&data, &buffer, &offset);
  n += snprintf(text + n, sizeof text - n, ", typedarray %d %d %zu %zu %d %d", status, type, length, offset,
                length > 0 ? data[0] : -1, buffer != NULL);
  length = offset = 0;
  buffer = NULL;
  status = napi_get_dataview_info(env, argv[0], &length, (void**)&data, &buffer, &offset);
  n += snprintf(text + n, sizeof text - n, ", dataview %d %zu %zu %d %d", status, length, offset,
                length > 0 ? data[0] : -1, buffer != NULL);
  length = 0;
  status = napi_get_buffer_info(env, argv[0], (void**)&data, &length);
  snprintf(text + n, sizeof text - n, ", buffer %d %zu %d", status, length, length > 0 ? data[0] : -1);
  napi_value value;
  napi_create_string_utf8(env, text, NAPI_AUTO_LENGTH, &value);
  return value;
}

// (type, length, buffer, offset)
static napi_value typed(napi_env env, napi_callback_info info) {
  ARGS(4);
  napi_value value = NULL;
  napi_status status = napi_create_typedarray(
      env, (napi_typedarray_type)number(env, argv[0]), number(env, argv[1]), argv[2], number(env, argv[3]), &value);
  return result(env, status, value);
}

static napi_value view(napi_env env, napi_callback_info info) {
  ARGS(3);
  napi_value value = NULL;
  return result(env, napi_create_dataview(env, number(env, argv[0]), argv[1], number(env, argv[2]), &value), value);
}

static napi_value buffer_on(napi_env env, napi_callback_info info) {
  ARGS(3);
  napi_value value = NULL;
  napi_status status =
      node_api_create_buffer_from_arraybuffer(env, argv[0], number(env, argv[1]), number(env, argv[2]), &value);
  return result(env, status, value);
}

static void hook(void* arg) { say("hook", arg); }

static napi_value add_hook(napi_env env, napi_callback_info info) {
  napi_add_env_cleanup_hook(env, hook, "of the environment");
  return NULL;
}

static napi_value nothing(napi_env env, napi_callback_info info) { return NULL; }

// (count): makes functions, and drops them.
static napi_value functions(napi_env env, napi_callback_info info) {
  ARGS(1);
  napi_value function = NULL;
  for (uint32_t i = 0, count = number(env, argv[0]); i < count; i++) {
    napi_handle_scope scope;
    napi_open_handle_scope(env, &scope);
    napi_create_function(env, "f", 1, nothing, NULL, &function);
    napi_close_handle_scope(env, scope);
  }
  return NULL;
}

// (count, length): makes external buffers without finalizers, and drops them.
static napi_value buffers(napi_env env, napi_callback_info info) {
  ARGS(2);
  napi_value value = NULL;
  size_t length = number(env, argv[1]);
  if (length > sizeof forever) length = sizeof forever;
  for (uint32_t i = 0, count = number(env, argv[0]); i < count; i++) {
    napi_handle_scope scope;
    napi_open_handle_scope(env, &scope);
    napi_create_external_buffer(env, length, forever, NULL, NULL, &value);
    napi_close_handle_scope(env, scope);
  }
  return NULL;
}

NAPI_MODULE_INIT() {
  napi_property_descriptor all[] = {
#define F(name, function) {name, NULL, function, NULL, NULL, NULL, napi_default, NULL}
      F("externalBuffer", external_buffer), F("externalArrayBuffer", external_arraybuffer),
      F("externalNothing", external_nothing), F("externalStatic", external_static),
      F("externalShared", external_shared), F("shared", shared), F("plain", plain), F("poke", poke),
      F("peek", peek), F("detach", detach), F("kinds", kinds), F("describe", describe), F("typed", typed),
      F("view", view), F("bufferOn", buffer_on), F("addHook", add_hook), F("functions", functions),
      F("buffers", buffers)};
  napi_define_properties(env, exports, sizeof all / sizeof *all, all);
  return exports;
}
