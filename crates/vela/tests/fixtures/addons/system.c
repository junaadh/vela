// Uses what Node is linked with on macOS, and does not say so: see system.cjs.
#include <node_api.h>

extern const void* const kCFBooleanTrue;
extern const void* const kSecClass;
extern const void* const NSDefaultRunLoopMode;

NAPI_MODULE_INIT() {
  napi_value found;
  napi_get_boolean(env, kCFBooleanTrue && kSecClass && NSDefaultRunLoopMode, &found);
  return found;
}
