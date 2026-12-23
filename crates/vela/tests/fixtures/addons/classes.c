// What the members of a class made by napi_define_class look like: see classes.cjs.
#include <node_api.h>

static napi_value make(napi_env env, napi_callback_info info) {
  napi_value self;
  napi_get_cb_info(env, info, NULL, NULL, &self, NULL);
  return self;
}

static napi_value seven(napi_env env, napi_callback_info info) {
  napi_value out;
  napi_create_int32(env, 7, &out);
  return out;
}

static napi_value fail(napi_env env, napi_callback_info info) {
  napi_throw_error(env, NULL, "from C");
  return NULL;
}

// Values made in a scope that is closed when they are returned, as a C++ HandleScope beside
// `return` leaves them.
static napi_value closed(napi_env env, napi_callback_info info) {
  napi_handle_scope scope;
  napi_value object, text;
  napi_open_handle_scope(env, &scope);
  napi_create_object(env, &object);
  napi_create_string_utf8(env, "still there", NAPI_AUTO_LENGTH, &text);
  napi_set_named_property(env, object, "text", text);
  napi_close_handle_scope(env, scope);
  return object;
}

static napi_value closed_twice(napi_env env, napi_callback_info info) {
  napi_escapable_handle_scope outer;
  napi_handle_scope inner;
  napi_value out, unused;
  napi_open_escapable_handle_scope(env, &outer);
  napi_open_handle_scope(env, &inner);
  napi_create_object(env, &unused);
  napi_close_handle_scope(env, inner);
  napi_create_string_utf8(env, "from the outer", NAPI_AUTO_LENGTH, &out);
  napi_close_escapable_handle_scope(env, outer);
  return out;
}

NAPI_MODULE_INIT() {
  napi_value symbol, bare, name, eight, class;
  napi_create_string_utf8(env, "a description", NAPI_AUTO_LENGTH, &name);
  napi_create_symbol(env, name, &symbol);
  napi_create_symbol(env, NULL, &bare);
  napi_create_int32(env, 8, &eight);
  napi_property_descriptor members[] = {
    {"first", NULL, seven, NULL, NULL, NULL, napi_default_method, NULL},
    {"fail", NULL, fail, NULL, NULL, NULL, napi_enumerable, NULL},
    {"both", NULL, NULL, seven, seven, NULL, napi_configurable, NULL},
    {"read", NULL, NULL, seven, NULL, NULL, napi_enumerable, NULL},
    {NULL, symbol, seven, NULL, NULL, NULL, napi_default, NULL},
    {NULL, bare, seven, NULL, NULL, NULL, napi_default, NULL},
    {"5", NULL, seven, NULL, NULL, NULL, napi_default, NULL},
    {"value", NULL, NULL, NULL, NULL, eight, napi_writable, NULL},
    {"make", NULL, seven, NULL, NULL, NULL, napi_static, NULL},
    {"count", NULL, NULL, seven, NULL, NULL, napi_static, NULL},
    {NULL, symbol, seven, NULL, NULL, NULL, napi_static, NULL},
    {"last", NULL, seven, NULL, NULL, NULL, napi_default, NULL},
  };
  napi_define_class(env, "Thing", NAPI_AUTO_LENGTH, make, NULL, sizeof members / sizeof *members, members, &class);
  napi_set_named_property(env, exports, "Thing", class);
  napi_property_descriptor own[] = {
    {"plain", NULL, seven, NULL, NULL, NULL, napi_enumerable, NULL},
    {"seen", NULL, NULL, seven, seven, NULL, napi_enumerable, NULL},
  };
  napi_define_properties(env, exports, 2, own);
  napi_property_descriptor scopes[] = {
    {"closed", NULL, closed, NULL, NULL, NULL, napi_default, NULL},
    {"closedTwice", NULL, closed_twice, NULL, NULL, NULL, napi_default, NULL},
  };
  napi_define_properties(env, exports, 2, scopes);
  napi_define_class(env, "", 0, make, NULL, 0, NULL, &class);
  napi_set_named_property(env, exports, "Nameless", class);
  napi_define_class(env, "Own", NAPI_AUTO_LENGTH, make, NULL, 1, (napi_property_descriptor[]){{"constructor", NULL, seven, NULL, NULL, NULL, napi_enumerable, NULL}}, &class);
  napi_set_named_property(env, exports, "Own", class);
  return exports;
}
