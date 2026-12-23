//! libuv's threads and locks, which are the system's: `uv_mutex_t` is a `pthread_mutex_t` and so
//! on, in the addon's memory. As in libuv, what can only fail by misuse ends the process.

use crate::uv::UV_EINVAL;
#[cfg(not(target_os = "macos"))]
use crate::uv::uv_hrtime;
use crate::*;
use std::sync::{Condvar, Mutex};
use std::time::Duration;

type Entry = unsafe extern "C" fn(*mut c_void);

#[repr(C)]
pub struct uv_thread_options_t {
    flags: u32,
    stack_size: usize,
}

const UV_THREAD_HAS_STACK_SIZE: u32 = 1;

/// The result of a function that may fail.
fn told(error: c_int) -> c_int {
    -error
}

/// That of one that may not.
fn must(error: c_int) {
    if error != 0 {
        std::process::abort();
    }
}

/// That of a `try`.
fn tried(error: c_int) -> c_int {
    match error {
        0 => 0,
        libc::EBUSY | libc::EAGAIN => -libc::EBUSY,
        _ => std::process::abort(),
    }
}

// SAFETY, for all of them: libuv's contract. A lock is live memory of its type, initialized but for
// the `init` functions, and what `pthread.h` asks of its use is asked of the addon.

macro_rules! locks {
    ($($name:ident($($argument:ident: $kind:ty),*) $(-> $result:ty)? = $check:ident($call:ident);)*) => {$(
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $name($($argument: $kind),*) $(-> $result)? {
            $check(unsafe { libc::$call($($argument),*) })
        }
    )*};
}

locks! {
    uv_mutex_destroy(mutex: *mut libc::pthread_mutex_t) = must(pthread_mutex_destroy);
    uv_mutex_lock(mutex: *mut libc::pthread_mutex_t) = must(pthread_mutex_lock);
    uv_mutex_trylock(mutex: *mut libc::pthread_mutex_t) -> c_int = tried(pthread_mutex_trylock);
    uv_mutex_unlock(mutex: *mut libc::pthread_mutex_t) = must(pthread_mutex_unlock);
    uv_rwlock_destroy(lock: *mut libc::pthread_rwlock_t) = must(pthread_rwlock_destroy);
    uv_rwlock_rdlock(lock: *mut libc::pthread_rwlock_t) = must(pthread_rwlock_rdlock);
    uv_rwlock_tryrdlock(lock: *mut libc::pthread_rwlock_t) -> c_int = tried(pthread_rwlock_tryrdlock);
    uv_rwlock_rdunlock(lock: *mut libc::pthread_rwlock_t) = must(pthread_rwlock_unlock);
    uv_rwlock_wrlock(lock: *mut libc::pthread_rwlock_t) = must(pthread_rwlock_wrlock);
    uv_rwlock_trywrlock(lock: *mut libc::pthread_rwlock_t) -> c_int = tried(pthread_rwlock_trywrlock);
    uv_rwlock_wrunlock(lock: *mut libc::pthread_rwlock_t) = must(pthread_rwlock_unlock);
    uv_cond_destroy(condition: *mut libc::pthread_cond_t) = must(pthread_cond_destroy);
    uv_cond_signal(condition: *mut libc::pthread_cond_t) = must(pthread_cond_signal);
    uv_cond_broadcast(condition: *mut libc::pthread_cond_t) = must(pthread_cond_broadcast);
    uv_cond_wait(condition: *mut libc::pthread_cond_t, mutex: *mut libc::pthread_mutex_t) = must(pthread_cond_wait);
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn uv_mutex_init(mutex: *mut libc::pthread_mutex_t) -> c_int {
    told(unsafe { libc::pthread_mutex_init(mutex, std::ptr::null()) })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn uv_mutex_init_recursive(mutex: *mut libc::pthread_mutex_t) -> c_int {
    let mut kind = std::mem::MaybeUninit::uninit();
    unsafe {
        must(libc::pthread_mutexattr_init(kind.as_mut_ptr()));
        must(libc::pthread_mutexattr_settype(kind.as_mut_ptr(), libc::PTHREAD_MUTEX_RECURSIVE));
        let error = libc::pthread_mutex_init(mutex, kind.as_ptr());
        must(libc::pthread_mutexattr_destroy(kind.as_mut_ptr()));
        told(error)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn uv_rwlock_init(lock: *mut libc::pthread_rwlock_t) -> c_int {
    told(unsafe { libc::pthread_rwlock_init(lock, std::ptr::null()) })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn uv_cond_init(condition: *mut libc::pthread_cond_t) -> c_int {
    #[cfg(target_os = "macos")]
    return told(unsafe { libc::pthread_cond_init(condition, std::ptr::null()) });
    // Waits by the clock of `uv_hrtime`.
    #[cfg(not(target_os = "macos"))]
    unsafe {
        let mut kind = std::mem::MaybeUninit::uninit();
        must(libc::pthread_condattr_init(kind.as_mut_ptr()));
        must(libc::pthread_condattr_setclock(kind.as_mut_ptr(), libc::CLOCK_MONOTONIC));
        let error = libc::pthread_cond_init(condition, kind.as_ptr());
        must(libc::pthread_condattr_destroy(kind.as_mut_ptr()));
        told(error)
    }
}

#[cfg(target_os = "macos")]
unsafe extern "C" {
    fn pthread_cond_timedwait_relative_np(
        condition: *mut libc::pthread_cond_t,
        mutex: *mut libc::pthread_mutex_t,
        time: *const libc::timespec,
    ) -> c_int;
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn uv_cond_timedwait(condition: *mut libc::pthread_cond_t, mutex: *mut libc::pthread_mutex_t, nanoseconds: u64) -> c_int {
    let time = |nanoseconds: u64| libc::timespec {
        tv_sec: (nanoseconds / 1_000_000_000) as libc::time_t,
        tv_nsec: (nanoseconds % 1_000_000_000) as libc::c_long,
    };
    #[cfg(target_os = "macos")]
    let error = unsafe { pthread_cond_timedwait_relative_np(condition, mutex, &time(nanoseconds)) };
    #[cfg(not(target_os = "macos"))]
    let error = unsafe { libc::pthread_cond_timedwait(condition, mutex, &time(uv_hrtime().saturating_add(nanoseconds))) };
    match error {
        0 => 0,
        libc::ETIMEDOUT => -libc::ETIMEDOUT,
        _ => std::process::abort(),
    }
}

#[cfg(target_os = "macos")]
mod semaphore {
    use std::ffi::c_int;

    /// `semaphore_t`, a Mach port.
    pub type Semaphore = u32;

    #[repr(C)]
    struct Time {
        seconds: u32,
        nanoseconds: c_int,
    }

    const KERN_OPERATION_TIMED_OUT: c_int = 49;
    const KERN_ABORTED: c_int = 14;

    unsafe extern "C" {
        static mach_task_self_: u32;
        fn semaphore_create(task: u32, semaphore: *mut Semaphore, policy: c_int, value: c_int) -> c_int;
        fn semaphore_destroy(task: u32, semaphore: Semaphore) -> c_int;
        fn semaphore_signal(semaphore: Semaphore) -> c_int;
        fn semaphore_wait(semaphore: Semaphore) -> c_int;
        fn semaphore_timedwait(semaphore: Semaphore, time: Time) -> c_int;
    }

    pub unsafe fn init(semaphore: *mut Semaphore, value: u32) -> c_int {
        match unsafe { semaphore_create(mach_task_self_, semaphore, 0, value as c_int) } {
            0 => 0,
            // KERN_RESOURCE_SHORTAGE
            6 => -libc::ENOMEM,
            _ => -libc::EINVAL,
        }
    }

    pub unsafe fn destroy(semaphore: *mut Semaphore) {
        super::must(unsafe { semaphore_destroy(mach_task_self_, *semaphore) });
    }

    pub unsafe fn post(semaphore: *mut Semaphore) {
        super::must(unsafe { semaphore_signal(*semaphore) });
    }

    pub unsafe fn wait(semaphore: *mut Semaphore) {
        loop {
            match unsafe { semaphore_wait(*semaphore) } {
                KERN_ABORTED => {}
                error => return super::must(error),
            }
        }
    }

    pub unsafe fn try_wait(semaphore: *mut Semaphore) -> c_int {
        loop {
            match unsafe { semaphore_timedwait(*semaphore, Time { seconds: 0, nanoseconds: 0 }) } {
                0 => return 0,
                KERN_OPERATION_TIMED_OUT => return -libc::EAGAIN,
                KERN_ABORTED => {}
                _ => std::process::abort(),
            }
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod semaphore {
    use std::ffi::c_int;
    use std::io::Error;

    pub type Semaphore = libc::sem_t;

    pub unsafe fn init(semaphore: *mut Semaphore, value: u32) -> c_int {
        match unsafe { libc::sem_init(semaphore, 0, value) } {
            0 => 0,
            _ => -Error::last_os_error().raw_os_error().unwrap_or(libc::EINVAL),
        }
    }

    pub unsafe fn destroy(semaphore: *mut Semaphore) {
        super::must(unsafe { libc::sem_destroy(semaphore) });
    }

    pub unsafe fn post(semaphore: *mut Semaphore) {
        super::must(unsafe { libc::sem_post(semaphore) });
    }

    pub unsafe fn wait(semaphore: *mut Semaphore) {
        while unsafe { libc::sem_wait(semaphore) } != 0 {
            if Error::last_os_error().raw_os_error() != Some(libc::EINTR) {
                std::process::abort();
            }
        }
    }

    pub unsafe fn try_wait(semaphore: *mut Semaphore) -> c_int {
        while unsafe { libc::sem_trywait(semaphore) } != 0 {
            match Error::last_os_error().raw_os_error() {
                Some(libc::EAGAIN) => return -libc::EAGAIN,
                Some(libc::EINTR) => {}
                _ => std::process::abort(),
            }
        }
        0
    }
}

use semaphore::Semaphore;

#[unsafe(no_mangle)]
pub unsafe extern "C" fn uv_sem_init(semaphore: *mut Semaphore, value: u32) -> c_int {
    unsafe { semaphore::init(semaphore, value) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn uv_sem_destroy(semaphore: *mut Semaphore) {
    unsafe { semaphore::destroy(semaphore) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn uv_sem_post(semaphore: *mut Semaphore) {
    unsafe { semaphore::post(semaphore) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn uv_sem_wait(semaphore: *mut Semaphore) {
    unsafe { semaphore::wait(semaphore) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn uv_sem_trywait(semaphore: *mut Semaphore) -> c_int {
    unsafe { semaphore::try_wait(semaphore) }
}

/// What a `uv_barrier_t` points to: how many wait and how often all came.
pub struct Barrier {
    threshold: u32,
    state: Mutex<(u32, u32)>,
    all: Condvar,
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn uv_barrier_init(barrier: *mut *mut Barrier, count: u32) -> c_int {
    if barrier.is_null() || count == 0 {
        return UV_EINVAL;
    }
    let made = Barrier { threshold: count, state: Mutex::default(), all: Condvar::new() };
    unsafe { *barrier = Box::into_raw(Box::new(made)) };
    0
}

/// One of the threads, the last to come, is told 1.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn uv_barrier_wait(barrier: *mut *mut Barrier) -> c_int {
    let barrier = unsafe { &**barrier };
    let mut state = barrier.state.lock().unwrap();
    state.0 += 1;
    if state.0 == barrier.threshold {
        *state = (0, state.1.wrapping_add(1));
        barrier.all.notify_all();
        return 1;
    }
    let round = state.1;
    drop(barrier.all.wait_while(state, |state| state.1 == round));
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn uv_barrier_destroy(barrier: *mut *mut Barrier) {
    unsafe {
        // The threads it let go may still hold its lock.
        while (**barrier).state.try_lock().is_err() {
            std::thread::sleep(Duration::from_micros(10));
        }
        drop(Box::from_raw(*barrier));
        *barrier = std::ptr::null_mut();
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn uv_once(guard: *mut libc::pthread_once_t, run: extern "C" fn()) {
    unsafe extern "C" {
        fn pthread_once(guard: *mut libc::pthread_once_t, run: extern "C" fn()) -> c_int;
    }
    must(unsafe { pthread_once(guard, run) });
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn uv_key_create(key: *mut libc::pthread_key_t) -> c_int {
    told(unsafe { libc::pthread_key_create(key, None) })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn uv_key_delete(key: *mut libc::pthread_key_t) {
    must(unsafe { libc::pthread_key_delete(*key) });
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn uv_key_get(key: *mut libc::pthread_key_t) -> *mut c_void {
    unsafe { libc::pthread_getspecific(*key) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn uv_key_set(key: *mut libc::pthread_key_t, value: *mut c_void) {
    must(unsafe { libc::pthread_setspecific(*key, value) });
}

/// The stack of a new thread: as large as the main one's, as libuv has it.
fn stack_size(asked: usize) -> usize {
    let mut limit = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    // SAFETY: both only ask.
    let (known, page) = unsafe { (libc::getrlimit(libc::RLIMIT_STACK, &mut limit) == 0, libc::sysconf(libc::_SC_PAGESIZE) as usize) };
    let size = match asked {
        0 if known && limit.rlim_cur != libc::RLIM_INFINITY => limit.rlim_cur as usize / page * page,
        0 => 0,
        asked => asked.next_multiple_of(page),
    };
    // Where the limit says nothing, or too little: libuv's own.
    if asked == 0 && size < libc::PTHREAD_STACK_MIN { 2 << 20 } else { size.max(libc::PTHREAD_STACK_MIN) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn uv_thread_create(thread: *mut libc::pthread_t, entry: Entry, argument: *mut c_void) -> c_int {
    unsafe { uv_thread_create_ex(thread, &uv_thread_options_t { flags: 0, stack_size: 0 }, entry, argument) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn uv_thread_create_ex(
    thread: *mut libc::pthread_t,
    options: *const uv_thread_options_t,
    entry: Entry,
    argument: *mut c_void,
) -> c_int {
    extern "C" fn start(given: *mut c_void) -> *mut c_void {
        // SAFETY: made below, for this thread.
        let (entry, argument) = *unsafe { Box::from_raw(given.cast::<(Entry, *mut c_void)>()) };
        // SAFETY: the addon's function, with its argument.
        unsafe { entry(argument) };
        std::ptr::null_mut()
    }
    let mut attributes = std::mem::MaybeUninit::uninit();
    unsafe {
        let asked = if (*options).flags & UV_THREAD_HAS_STACK_SIZE != 0 { (*options).stack_size } else { 0 };
        must(libc::pthread_attr_init(attributes.as_mut_ptr()));
        must(libc::pthread_attr_setstacksize(attributes.as_mut_ptr(), stack_size(asked)));
        let given = Box::into_raw(Box::new((entry, argument)));
        let error = libc::pthread_create(thread, attributes.as_ptr(), start, given.cast());
        if error != 0 {
            drop(Box::from_raw(given));
        }
        libc::pthread_attr_destroy(attributes.as_mut_ptr());
        told(error)
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn uv_thread_self() -> libc::pthread_t {
    // SAFETY: only asks.
    unsafe { libc::pthread_self() }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn uv_thread_join(thread: *mut libc::pthread_t) -> c_int {
    told(unsafe { libc::pthread_join(*thread, std::ptr::null_mut()) })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn uv_thread_detach(thread: *mut libc::pthread_t) -> c_int {
    told(unsafe { libc::pthread_detach(*thread) })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn uv_thread_equal(one: *const libc::pthread_t, other: *const libc::pthread_t) -> c_int {
    unsafe extern "C" {
        fn pthread_equal(one: libc::pthread_t, other: libc::pthread_t) -> c_int;
    }
    unsafe { pthread_equal(*one, *other) }
}
