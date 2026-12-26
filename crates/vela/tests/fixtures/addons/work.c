// napi_async_work: execute on a pool thread, complete on the loop.
#include <node_api.h>
#include <assert.h>
#include <pthread.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#include <stdatomic.h>
#define OK(call) assert((call) == napi_ok)

typedef struct {
    napi_async_work work;
    napi_ref callback;
    int input, result, delay_ms, throws, again, deep;
    pthread_t thread;
} Job;

static pthread_t main_thread;
static atomic_int running, most, gate;

// A kilobyte of stack at each of `n` calls: libuv's threads have eight megabytes.
static int recurse(int n) {
    volatile char used[1024];
    used[0] = 1;
    return n == 0 ? 0 : recurse(n - 1) + used[0];
}

static void execute(napi_env env, void *data) {
    Job *job = data;
    int now = atomic_fetch_add(&running, 1) + 1, seen = atomic_load(&most);
    while (now > seen && !atomic_compare_exchange_weak(&most, &seen, now)) {}
    if (job->delay_ms < 0) while (!atomic_load(&gate)) usleep(200);
    else if (job->delay_ms) usleep(job->delay_ms * 1000);
    job->result = job->input * 2 + recurse(job->deep);
    job->thread = pthread_self();
    atomic_fetch_sub(&running, 1);
}

static void complete(napi_env env, napi_status status, void *data) {
    Job *job = data;
    napi_value callback, receiver, argv[3];
    napi_handle_scope scope;
    OK(napi_open_handle_scope(env, &scope));
    OK(napi_get_reference_value(env, job->callback, &callback));
    OK(napi_get_undefined(env, &receiver));
    OK(napi_create_int32(env, status, &argv[0]));
    OK(napi_create_int32(env, job->result, &argv[1]));
    OK(napi_get_boolean(env, status == napi_ok && !pthread_equal(job->thread, main_thread), &argv[2]));
    if (job->again) {
        job->again = 0;
        job->input = job->result;
        OK(napi_queue_async_work(env, job->work));
        OK(napi_close_handle_scope(env, scope));
        return;
    }
    int throws = job->throws;
    OK(napi_delete_async_work(env, job->work));
    OK(napi_delete_reference(env, job->callback));
    free(job);
    if (throws) OK(napi_throw_error(env, "E_DONE", "thrown by complete"));
    else napi_call_function(env, receiver, callback, 3, argv, NULL);
    OK(napi_close_handle_scope(env, scope));
}

static int number(napi_env env, napi_value object, const char *name) {
    napi_value value;
    int32_t out = 0;
    OK(napi_get_named_property(env, object, name, &value));
    napi_get_value_int32(env, value, &out);
    return out;
}

// queue({input, delay, throws, again}, callback): the job's address, for cancel.
static napi_value queue(napi_env env, napi_callback_info info) {
    size_t argc = 2;
    napi_value argv[2], name, result;
    OK(napi_get_cb_info(env, info, &argc, argv, NULL, NULL));
    Job *job = calloc(1, sizeof(Job));
    job->input = number(env, argv[0], "input");
    job->delay_ms = number(env, argv[0], "delay");
    job->throws = number(env, argv[0], "throws");
    job->again = number(env, argv[0], "again");
    job->deep = number(env, argv[0], "deep");
    OK(napi_create_reference(env, argv[1], 1, &job->callback));
    OK(napi_create_string_utf8(env, "work", NAPI_AUTO_LENGTH, &name));
    OK(napi_create_async_work(env, NULL, name, execute, complete, job, &job->work));
    OK(napi_queue_async_work(env, job->work));
    OK(napi_create_int64(env, (int64_t)(intptr_t)job, &result));
    return result;
}

static napi_value cancel(napi_env env, napi_callback_info info) {
    size_t argc = 1;
    napi_value argv[1], result;
    int64_t job;
    OK(napi_get_cb_info(env, info, &argc, argv, NULL, NULL));
    OK(napi_get_value_int64(env, argv[0], &job));
    OK(napi_create_int32(env, napi_cancel_async_work(env, ((Job *)(intptr_t)job)->work), &result));
    return result;
}

static napi_value open_gate(napi_env env, napi_callback_info info) {
    atomic_store(&gate, 1);
    return NULL;
}

static napi_value stats(napi_env env, napi_callback_info info) {
    napi_value result;
    OK(napi_create_int32(env, atomic_exchange(&most, 0), &result));
    return result;
}

// Work without a complete, never told of, holds the loop until it ends.
static void quiet(napi_env env, void *data) { usleep(30000); atomic_store(&gate, 7); }
static napi_value silent(napi_env env, napi_callback_info info) {
    napi_value name;
    napi_async_work work;
    OK(napi_create_string_utf8(env, "silent", NAPI_AUTO_LENGTH, &name));
    OK(napi_create_async_work(env, NULL, name, quiet, NULL, NULL, &work));
    OK(napi_queue_async_work(env, work));
    return NULL;
}
static napi_value gate_value(napi_env env, napi_callback_info info) {
    napi_value result;
    OK(napi_create_int32(env, atomic_load(&gate), &result));
    return result;
}

// The variable of the process's environment, as a library the addon loads reads it.
static napi_value variable(napi_env env, napi_callback_info info) {
    size_t argc = 1;
    napi_value argv[1], result;
    char name[64];
    OK(napi_get_cb_info(env, info, &argc, argv, NULL, NULL));
    OK(napi_get_value_string_utf8(env, argv[0], name, sizeof name, NULL));
    const char *value = getenv(name);
    if (!value) return NULL;
    OK(napi_create_string_utf8(env, value, NAPI_AUTO_LENGTH, &result));
    return result;
}

// What bad arguments give.
static napi_value statuses(napi_env env, napi_callback_info info) {
    napi_value result, name, value;
    napi_async_work work;
    int at = 0;
    OK(napi_create_array(env, &result));
    OK(napi_create_string_utf8(env, "x", NAPI_AUTO_LENGTH, &name));
#define PUT(call) OK(napi_create_int32(env, call, &value)); OK(napi_set_element(env, result, at++, value))
    PUT(napi_create_async_work(env, NULL, NULL, quiet, NULL, NULL, &work));
    PUT(napi_create_async_work(env, NULL, name, NULL, NULL, NULL, &work));
    PUT(napi_create_async_work(env, NULL, name, quiet, NULL, NULL, NULL));
    PUT(napi_create_async_work(NULL, NULL, name, quiet, NULL, NULL, &work));
    PUT(napi_queue_async_work(env, NULL));
    PUT(napi_queue_async_work(NULL, NULL));
    PUT(napi_cancel_async_work(env, NULL));
    PUT(napi_delete_async_work(env, NULL));
    PUT(napi_create_async_work(env, name, name, quiet, NULL, NULL, &work));
    PUT(napi_delete_async_work(env, work));
    return result;
}

NAPI_MODULE_INIT() {
    main_thread = pthread_self();
    napi_property_descriptor all[] = {
#define F(name) {#name, NULL, name, NULL, NULL, NULL, napi_default, NULL}
        F(queue), F(cancel), F(open_gate), F(stats), F(variable), F(silent), F(gate_value), F(statuses)};
    OK(napi_define_properties(env, exports, sizeof all / sizeof *all, all));
    return exports;
}
