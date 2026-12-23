// A terminal for terminal.cjs, as node-pty makes one.
#include <node_api.h>
#include <fcntl.h>
#include <termios.h>
#include <unistd.h>
#ifdef __APPLE__
#include <util.h>
#else
#include <pty.h>
#endif

static napi_value number(napi_env env, int value) {
  napi_value out;
  napi_create_int32(env, value, &out);
  return out;
}

static int argument(napi_env env, napi_callback_info info) {
  size_t count = 1;
  napi_value value;
  int out = -1;
  napi_get_cb_info(env, info, &count, &value, NULL, NULL);
  napi_get_value_int32(env, value, &out);
  return out;
}

// [the controlling end, which does not block; the program's end; that once more, to look at it]
static napi_value open_terminal(napi_env env, napi_callback_info info) {
  int master, slave;
  napi_value out;
  if (openpty(&master, &slave, NULL, NULL, NULL) != 0) return NULL;
  fcntl(master, F_SETFL, fcntl(master, F_GETFL) | O_NONBLOCK);
  napi_create_array(env, &out);
  napi_set_element(env, out, 0, number(env, master));
  napi_set_element(env, out, 1, number(env, slave));
  napi_set_element(env, out, 2, number(env, dup(slave)));
  return out;
}

// Whether the terminal reads by lines and echoes: 0 when raw.
static napi_value cooked(napi_env env, napi_callback_info info) {
  struct termios settings;
  if (tcgetattr(argument(env, info), &settings) != 0) return number(env, -1);
  return number(env, (settings.c_lflag & (ICANON | ECHO)) != 0);
}

NAPI_MODULE_INIT() {
  napi_value function;
  napi_create_function(env, "open", NAPI_AUTO_LENGTH, open_terminal, NULL, &function);
  napi_set_named_property(env, exports, "open", function);
  napi_create_function(env, "cooked", NAPI_AUTO_LENGTH, cooked, NULL, &function);
  napi_set_named_property(env, exports, "cooked", function);
  return exports;
}
