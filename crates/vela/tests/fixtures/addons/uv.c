// libuv's functions on the loop of the program: uv.cjs calls these. Built against the real uv.h,
// so the sizes and public fields are its own.
#include <node_api.h>
#include <uv.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

static napi_env the_env;
static napi_ref the_log;
static uv_loop_t* loop;

// Calls the program's `log` from a callback of the loop.
static void say(const char* text) {
  napi_handle_scope scope;
  napi_value log, global, argument;
  napi_open_handle_scope(the_env, &scope);
  napi_get_reference_value(the_env, the_log, &log);
  napi_get_global(the_env, &global);
  napi_create_string_utf8(the_env, text, NAPI_AUTO_LENGTH, &argument);
  napi_make_callback(the_env, NULL, global, log, 1, &argument, NULL);
  napi_close_handle_scope(the_env, scope);
}

static void sayf(const char* format, long a, long b) {
  char text[200];
  snprintf(text, sizeof text, format, a, b);
  say(text);
}

static void on_close(uv_handle_t* handle) {
  char text[100];
  snprintf(text, sizeof text, "closed %s %s", uv_handle_type_name(handle->type), (char*)handle->data);
  say(text);
}

#define MAKE(type, name, title)            \
  uv_##type##_t* name = calloc(1, sizeof *name); \
  uv_##type##_init(loop, name);            \
  name->data = title

static napi_value setup(napi_env env, napi_callback_info info) {
  size_t count = 1;
  napi_value log;
  the_env = env;
  napi_get_cb_info(env, info, &count, &log, NULL, NULL);
  napi_create_reference(env, log, 1, &the_log);
  sayf("loop %ld, the default %ld", napi_get_uv_event_loop(env, &loop), loop == uv_default_loop());
  return NULL;
}

// Sizes, names, errors and what a handle says of itself.
static napi_value facts(napi_env env, napi_callback_info info) {
  sayf("sizes: loop %ld, work %ld", uv_loop_size() == sizeof(uv_loop_t), uv_req_size(UV_WORK) == sizeof(uv_work_t));
  int right = 0;
#define XX(upper, lower) right += uv_handle_size(UV_##upper) == sizeof(uv_##lower##_t);
  UV_HANDLE_TYPE_MAP(XX)
#undef XX
  sayf("handle sizes right %ld, unknown %ld", right, (long)uv_handle_size(UV_UNKNOWN_HANDLE));
  right = 0;
#define XX(upper, lower) right += uv_req_size(UV_##upper) == sizeof(uv_##lower##_t);
  UV_REQ_TYPE_MAP(XX)
#undef XX
  sayf("request sizes right %ld, unknown %ld", right, (long)uv_req_size(UV_UNKNOWN_REQ));
  char text[200], first[40], second[80];
#define XX(name, _) snprintf(text, sizeof text, "%s %s", uv_err_name(UV_##name), uv_strerror(UV_##name)); say(text);
  UV_ERRNO_MAP(XX)
#undef XX
  uv_err_name_r(-12345, first, sizeof first);
  uv_strerror_r(-12345, second, sizeof second);
  snprintf(text, sizeof text, "%s; %s; %d", first, second, uv_translate_sys_error(2));
  say(text);
  snprintf(text, sizeof text, "%s %d", uv_version_string(), uv_version() == UV_VERSION_HEX);
  say(text);
  uv_buf_t buffer = uv_buf_init(text, 7);
  sayf("buffer %ld %ld", buffer.base == text, (long)buffer.len);

  // A handle is used until it has closed, so not one of this function's own.
  static uv_timer_t timer;
  uv_timer_init(loop, &timer);
  sayf("made: active %ld, referenced %ld", uv_is_active((uv_handle_t*)&timer), uv_has_ref((uv_handle_t*)&timer));
  sayf("again %ld, no callback %ld", uv_timer_again(&timer), uv_timer_start(&timer, NULL, 0, 0));
  uv_unref((uv_handle_t*)&timer);
  sayf("closing %ld, referenced %ld", uv_is_closing((uv_handle_t*)&timer), uv_has_ref((uv_handle_t*)&timer));
  sayf("type %ld, loop %ld", uv_handle_get_type((uv_handle_t*)&timer) == UV_TIMER, uv_handle_get_loop((uv_handle_t*)&timer) == loop);
  uv_handle_t* kept = malloc(sizeof timer);
  uv_timer_init(loop, (uv_timer_t*)kept);
  kept->data = "never started";
  uv_close(kept, on_close);
  sayf("closing %ld, active %ld", uv_is_closing(kept), uv_is_active(kept));
  uv_close((uv_handle_t*)&timer, NULL);
  uv_timer_t* freed = malloc(sizeof timer);
  uv_timer_init(loop, freed);
  uv_close((uv_handle_t*)freed, (uv_close_cb)free);
  return NULL;
}

static int turns;
static uv_idle_t* idle;
static uv_prepare_t* prepare;
static uv_check_t* check;
static void on_idle(uv_idle_t* handle) { sayf("idle %ld", turns, 0); }
static void on_prepare(uv_prepare_t* handle) { sayf("prepare %ld", turns, 0); }
static void on_check(uv_check_t* handle) {
  sayf("check %ld", turns, 0);
  if (++turns == 3) {
    uv_close((uv_handle_t*)idle, on_close);
    uv_close((uv_handle_t*)check, on_close);
    uv_close((uv_handle_t*)prepare, on_close);
  }
}

// Three turns of the loop: which phase comes when.
static napi_value phases(napi_env env, napi_callback_info info) {
  MAKE(idle, i, "i");
  MAKE(prepare, p, "p");
  MAKE(check, c, "c");
  idle = i;
  prepare = p;
  check = c;
  uv_check_start(c, on_check);
  uv_prepare_start(p, on_prepare);
  uv_idle_start(i, on_idle);
  return NULL;
}

static int ticks;
static void on_tick(uv_timer_t* handle) {
  sayf("%ld tick, due in %ld", (long)handle->data, uv_timer_get_due_in(handle) > 0);
  if (++ticks == 3) uv_timer_stop(handle), uv_close((uv_handle_t*)handle, (uv_close_cb)free);
}
static void on_timer(uv_timer_t* handle) {
  sayf("timer %ld, active %ld", (long)handle->data, uv_is_active((uv_handle_t*)handle));
  uv_close((uv_handle_t*)handle, (uv_close_cb)free);
}

// Timers: by time, then in the order they were started, and one that repeats.
static napi_value timers(napi_env env, napi_callback_info info) {
  long times[] = {20, 5, 5, 0};
  for (long i = 0; i < 4; i++) {
    MAKE(timer, timer, (void*)i);
    uv_timer_start(timer, on_timer, times[i], 0);
  }
  MAKE(timer, repeats, (void*)9);
  uv_timer_start(repeats, on_tick, 30, 5);
  sayf("repeat %ld", (long)uv_timer_get_repeat(repeats), 0);
  MAKE(timer, never, (void*)10);
  uv_timer_start(never, on_timer, 100000, 0);
  uv_unref((uv_handle_t*)never);
  uint64_t now = uv_now(loop), high = uv_hrtime();
  uv_sleep(2);
  sayf("now stays %ld, high moves %ld", now == uv_now(loop), uv_hrtime() - high >= 2000000);
  uv_update_time(loop);
  sayf("now moves %ld, alive %ld", uv_now(loop) >= now + 2, uv_loop_alive(loop));
  return NULL;
}

static uv_mutex_t mutex;
static uv_cond_t condition;
static uv_sem_t semaphore;
static uv_rwlock_t both;
static uv_key_t key;
static uv_barrier_t barrier;
static uv_once_t once = UV_ONCE_INIT;
static int counted, was_once;
static void do_once(void) { was_once++; }
static void count(void* argument) {
  uv_once(&once, do_once);
  uv_key_set(&key, argument);
  uv_barrier_wait(&barrier);
  for (int i = 0; i < 1000; i++) {
    uv_mutex_lock(&mutex);
    counted++;
    uv_mutex_unlock(&mutex);
  }
  uv_rwlock_rdlock(&both);
  int kept = uv_key_get(&key) == argument;
  uv_rwlock_rdunlock(&both);
  uv_mutex_lock(&mutex);
  counted += kept;
  uv_cond_signal(&condition);
  uv_mutex_unlock(&mutex);
  uv_sem_post(&semaphore);
}

// Threads and locks.
static napi_value threads(napi_env env, napi_callback_info info) {
  uv_thread_t made[4], self = uv_thread_self();
  uv_mutex_init(&mutex), uv_cond_init(&condition), uv_sem_init(&semaphore, 0), uv_rwlock_init(&both);
  uv_key_create(&key), uv_barrier_init(&barrier, 4);
  for (long i = 0; i < 4; i++) uv_thread_create(&made[i], count, (void*)(i + 1));
  uv_mutex_lock(&mutex);
  while (counted < 4004) uv_cond_wait(&condition, &mutex);
  sayf("timed out %ld", uv_cond_timedwait(&condition, &mutex, 1000000) == UV_ETIMEDOUT, 0);
  uv_mutex_unlock(&mutex);
  for (int i = 0; i < 4; i++) uv_sem_wait(&semaphore), uv_thread_join(&made[i]);
  sayf("counted %ld, once %ld", counted, was_once);
  sayf("semaphore empty %ld, same thread %ld", uv_sem_trywait(&semaphore) == UV_EAGAIN, uv_thread_equal(&self, &self));
  uv_mutex_lock(&mutex);
  sayf("held %ld", uv_mutex_trylock(&mutex) == UV_EBUSY, 0);
  uv_mutex_unlock(&mutex);
  uv_rwlock_wrlock(&both);
  uv_rwlock_wrunlock(&both);
  uv_rwlock_rdlock(&both);
  sayf("held %ld", uv_rwlock_trywrlock(&both) == UV_EBUSY, 0);
  uv_rwlock_rdunlock(&both);
  uv_mutex_destroy(&mutex), uv_cond_destroy(&condition), uv_sem_destroy(&semaphore), uv_rwlock_destroy(&both);
  uv_key_delete(&key), uv_barrier_destroy(&barrier);
  return NULL;
}

static int sent;
static uv_thread_t sender;
static void send_all(void* argument) {
  uv_sleep(10);
  // Sent more than once before the loop looks: heard at least once.
  for (int i = 0; i < 100; i++) uv_async_send(argument);
}
static void on_async(uv_async_t* handle) {
  if (sent++) return;
  uv_thread_join(&sender);
  say("async heard");
  uv_close((uv_handle_t*)handle, on_close);
}

// A handle another thread wakes the loop with, which keeps the program alive.
static napi_value async(napi_env env, napi_callback_info info) {
  uv_async_t* handle = malloc(sizeof *handle);
  uv_async_init(loop, handle, on_async);
  handle->data = "async";
  sayf("async active %ld", uv_is_active((uv_handle_t*)handle), 0);
  uv_thread_create(&sender, send_all, handle);
  return NULL;
}

static void work(uv_work_t* request) { uv_sleep(40); request->data = (void*)((long)request->data * 2); }
static void after(uv_work_t* request, int status) {
  sayf("work %ld, status %ld", (long)request->data, status);
  free(request);
}
static void slow(uv_work_t* request) { uv_sleep(60); }

static napi_value queue(napi_env env, napi_callback_info info) {
  sayf("without work %ld", uv_queue_work(loop, malloc(sizeof(uv_work_t)), NULL, after), 0);
  // Fills the pool, so the last one waits and can be cancelled.
  for (long i = 0; i < 4; i++) {
    uv_work_t* request = malloc(sizeof *request);
    request->data = (void*)7;
    uv_queue_work(loop, request, slow, after);
  }
  uv_work_t* waits = malloc(sizeof *waits);
  waits->data = (void*)8;
  uv_queue_work(loop, waits, work, after);
  uv_sleep(20);
  sayf("cancel %ld", uv_cancel((uv_req_t*)waits), 0);
  uv_work_t* last = malloc(sizeof *last);
  last->data = (void*)21;
  uv_queue_work(loop, last, work, after);
  return NULL;
}

static int ends[2];
static void on_poll(uv_poll_t* handle, int status, int events) {
  char text[10] = {0};
  long got = read(ends[0], text, 9);
  sayf("poll status %ld, events %ld", status, events);
  sayf("read %ld", got, 0);
  if (got > 0) return;
  uv_poll_stop(handle);
  sayf("stopped: active %ld", uv_is_active((uv_handle_t*)handle), 0);
  uv_close((uv_handle_t*)handle, on_close);
}
static void on_write(uv_timer_t* handle) {
  if (write(ends[1], "hello", 5) != 5) say("no write");
  if (uv_timer_get_repeat(handle) == 0) return;
  close(ends[1]);
  uv_close((uv_handle_t*)handle, (uv_close_cb)free);
}

// A descriptor that becomes readable, twice, and then ends.
static napi_value polls(napi_env env, napi_callback_info info) {
  if (pipe(ends) != 0) return NULL;
  uv_poll_t* handle = malloc(sizeof *handle);
  sayf("poll init %ld, bad %ld", uv_poll_init(loop, handle, ends[0]), uv_poll_init(loop, malloc(sizeof *handle), 9999));
  handle->data = "poll";
  int fd = -1;
  uv_fileno((uv_handle_t*)handle, &fd);
  sayf("poll start %ld, descriptor %ld", uv_poll_start(handle, UV_READABLE, on_poll), fd == ends[0]);
  MAKE(timer, timer, "timer");
  uv_timer_start(timer, on_write, 5, 5);
  return NULL;
}

NAPI_MODULE_INIT() {
  struct { const char* name; napi_callback function; } all[] = {
    {"setup", setup}, {"facts", facts}, {"phases", phases}, {"timers", timers},
    {"threads", threads}, {"async", async}, {"queue", queue}, {"polls", polls},
  };
  for (size_t i = 0; i < sizeof all / sizeof *all; i++) {
    napi_value function;
    napi_create_function(env, all[i].name, NAPI_AUTO_LENGTH, all[i].function, NULL, &function);
    napi_set_named_property(env, exports, all[i].name, function);
  }
  return exports;
}
