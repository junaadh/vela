//! Host functions behind `process.on('SIGINT', ...)` (`vela:node/signal`), where Node has
//! its `signal_wrap` binding.

use std::cell::{Cell, RefCell};

use vela_host::{DetachedResolver, Registry, Resolver};
use vela_sys::poller::Waker;
use vela_sys::reactor::{self, Interest};
use vela_sys::signal::Listener;
use vela_vm::Cx;

use crate::handles::Handles;
use crate::report::Walk;
use crate::{EINVAL, uv_error};

/// A listener, and the `next` waiting for its signal.
struct Watched {
    signal: i32,
    /// The loop waits for it (`ref()`).
    refed: bool,
    listener: Listener,
    pending: Option<DetachedResolver<f64>>,
}

thread_local! {
    static SIGNALS: RefCell<Handles<Watched>> = const { RefCell::new(Handles::new()) };
    /// How many listeners this thread holds: the loop's check when there are none.
    static COUNT: Cell<usize> = const { Cell::new(0) };
    /// The handler count last taken.
    static SEEN: Cell<u32> = const { Cell::new(0) };
}

/// Whether this thread listens for a signal.
pub fn has_listeners() -> bool {
    COUNT.with(Cell::get) != 0
}

/// Tells a report of each listener.
pub(crate) fn walk(walk: &mut Walk) {
    SIGNALS.with_borrow_mut(|signals| {
        signals.for_each_mut(|watched| {
            walk.handle("signal", true, watched.refed, std::ptr::from_ref(watched).addr(), |walk| {
                walk.number("signum", watched.signal);
                let name = crate::signals().iter().find(|(_, number)| i32::from(*number) == watched.signal);
                walk.text("signal", name.map_or("", |(name, _)| name));
            });
        });
    });
}

/// Reads every waiting listener's pipe, when a handler wrote since the last call, and
/// resolves its `next`, in the order the signals came. The loop calls this in the poll
/// phase; the reactor only has to wake the loop.
pub fn take_ready() {
    if !has_listeners() {
        return;
    }
    let now = vela_sys::signal::came();
    if SEEN.with(Cell::get) == now {
        return;
    }
    SEEN.with(|seen| seen.set(now));
    let mut ready = Vec::new();
    SIGNALS.with_borrow_mut(|signals| {
        signals.for_each_mut(|watched| {
            let Some(pending) = watched.pending.take() else {
                return;
            };
            match watched.listener.take() {
                (0, _) => watched.pending = Some(pending),
                (count, order) => ready.push((order, count, pending)),
            }
        });
    });
    ready.sort_by_key(|&(order, ..)| order);
    for (_, count, pending) in ready {
        pending.resolve(count as f64);
    }
}

fn wait_for(id: u32, resolver: DetachedResolver<f64>) {
    SIGNALS.with_borrow_mut(|signals| {
        let Some(watched) = signals.get(id) else {
            resolver.resolve(0.0);
            return;
        };
        match watched.listener.take() {
            (0, _) => {
                let fd = watched.listener.fd();
                watched.pending = Some(resolver);
                let waker = Waker::current();
                let _ = reactor::wait(
                    fd,
                    Interest::Read,
                    Box::new(move || {
                        // The byte is readable now; the handler may not have counted it.
                        vela_sys::signal::note();
                        waker.wake();
                    }),
                );
            }
            (count, _) => resolver.resolve(count as f64),
        }
    });
}

pub(crate) fn install(registry: &mut Registry) {
    registry
        .module("vela:node/signal")
        .function("start", |_: &mut Cx, signal: f64| -> (f64, f64) {
            match Listener::start(signal as i32) {
                Ok(listener) => {
                    let id = SIGNALS.with_borrow_mut(|signals| signals.insert(Watched { signal: signal as i32, refed: true, listener, pending: None }));
                    COUNT.with(|count| count.set(count.get() + 1));
                    (0.0, f64::from(id))
                }
                Err(error) => (f64::from(uv_error(error.raw_os_error().unwrap_or(EINVAL)).0), 0.0),
            }
        })
        .and_then(|module| {
            // How often the signal came since the last call, once it has; 0 once stopped.
            module.async_function("next", |id: f64, resolver: Resolver<f64>| {
                wait_for(id as u32, resolver.detached());
            })
        })
        .and_then(|module| {
            module.function("setRefed", |_: &mut Cx, id: f64, refed: bool| {
                SIGNALS.with_borrow_mut(|signals| {
                    if let Some(watched) = signals.get(id as u32) {
                        watched.refed = refed;
                    }
                });
            })
        })
        .and_then(|module| {
            module.function("stop", |_: &mut Cx, id: f64| {
                if let Some(mut watched) = SIGNALS.with_borrow_mut(|signals| signals.remove(id as u32)) {
                    COUNT.with(|count| count.set(count.get().saturating_sub(1)));
                    reactor::cancel(watched.listener.fd());
                    if let Some(pending) = watched.pending.take() {
                        pending.resolve(0.0);
                    }
                }
            })
        })
        .expect("vela:node/signal installs");
}
