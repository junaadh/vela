//! Host functions behind `process.on('SIGINT', ...)` (`vela:node/signal`), where Node has
//! its `signal_wrap` binding.

use std::cell::RefCell;

use vela_host::{DetachedResolver, Registry, Resolver};
use vela_sys::reactor::{self, Interest};
use vela_sys::signal::Listener;
use vela_vm::Cx;

use crate::handles::Handles;
use crate::{EINVAL, uv_error};

thread_local! {
    static SIGNALS: RefCell<Handles<Listener>> = const { RefCell::new(Handles::new()) };
}

fn drive_next(id: u32, resolver: DetachedResolver<f64>) {
    SIGNALS.with_borrow_mut(|signals| {
        let Some(listener) = signals.get(id) else {
            resolver.resolve(0.0);
            return;
        };
        match listener.take() {
            0 => {
                let resume = resolver.on_ready(move |resolver| drive_next(id, resolver));
                let _ = reactor::wait(listener.fd(), Interest::Read, resume);
            }
            count => resolver.resolve(count as f64),
        }
    });
}

pub(crate) fn install(registry: &mut Registry) {
    registry
        .module("vela:node/signal")
        .function("start", |_: &mut Cx, signal: f64| -> (f64, f64) {
            match Listener::start(signal as i32) {
                Ok(listener) => (0.0, f64::from(SIGNALS.with_borrow_mut(|signals| signals.insert(listener)))),
                Err(error) => (f64::from(uv_error(error.raw_os_error().unwrap_or(EINVAL)).0), 0.0),
            }
        })
        .and_then(|module| {
            // How often the signal came since the last call, once it has; 0 once stopped.
            module.async_function("next", |id: f64, resolver: Resolver<f64>| {
                drive_next(id as u32, resolver.detached());
            })
        })
        .and_then(|module| {
            module.function("stop", |_: &mut Cx, id: f64| {
                if let Some(listener) = SIGNALS.with_borrow_mut(|signals| signals.remove(id as u32)) {
                    reactor::cancel(listener.fd());
                }
            })
        })
        .expect("vela:node/signal installs");
}
