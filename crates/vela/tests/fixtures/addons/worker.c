#include <string.h>
#include <node_api.h>
#include <pthread.h>
#include <assert.h>

static void *worker(void *arg) {
    napi_threadsafe_function fn = arg;
    assert(napi_call_threadsafe_function(fn, "first", napi_tsfn_blocking) == napi_ok);
    assert(napi_call_threadsafe_function(fn, "second", napi_tsfn_blocking) == napi_ok);
    assert(napi_release_threadsafe_function(fn, napi_tsfn_release) == napi_ok);
    return NULL;
}

static void deliver(napi_env env, napi_value callback, void *context, void *data) {
    if (!env) return;
    napi_value value, receiver;
    assert(napi_get_undefined(env, &receiver) == napi_ok);
    assert(napi_create_buffer_copy(env, strlen(data), data, NULL, &value) == napi_ok);
    assert(napi_call_function(env, receiver, callback, 1, &value, NULL) == napi_ok);
}

static napi_value start(napi_env env, napi_callback_info info) {
    size_t argc = 1;
    napi_value callback, name;
    napi_threadsafe_function fn;
    assert(napi_get_cb_info(env, info, &argc, &callback, NULL, NULL) == napi_ok);
    assert(napi_create_string_utf8(env, "worker", NAPI_AUTO_LENGTH, &name) == napi_ok);
    assert(napi_create_threadsafe_function(env, callback, NULL, name, 1, 1,
        NULL, NULL, NULL, deliver, &fn) == napi_ok);
    pthread_t thread;
    assert(pthread_create(&thread, NULL, worker, fn) == 0);
    pthread_detach(thread);
    return NULL;
}

NAPI_MODULE_INIT() {
    napi_value fn;
    assert(napi_create_function(env, "start", NAPI_AUTO_LENGTH, start, NULL, &fn) == napi_ok);
    return fn;
}
