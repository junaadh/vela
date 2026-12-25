//! What `monitorEventLoopDelay` watches: the event loop calls [timers], [prepare] and [check]
//! where libuv calls a timer's, a prepare handle's and a check handle's callback.

use crate::handles::Handles;
use crate::histogram::{Histogram, shared};
use std::cell::{Cell, RefCell};
use std::rc::Weak;
use std::time::{Duration, Instant};
use vela_host::Registry;
use vela_sys::process::now;
use vela_vm::{Cx, JsValue, Throw};

/// One that is enabled. Its histogram dies with the program's object for it.
struct Monitor {
    histogram: Weak<RefCell<Histogram>>,
    kind: Kind,
}

enum Kind {
    /// Records the time between two timers of `every`. No `next`: too far away to come.
    Interval { every: Duration, next: Option<Instant> },
    /// Records what each iteration took, apart from sleeping.
    Iteration { checked: u64, prepared: u64, timeout: Option<u64> },
}

thread_local! {
    static MONITORS: RefCell<Handles<Monitor>> = const { RefCell::new(Handles::new()) };
    static ANY: Cell<bool> = const { Cell::new(false) };
}

/// Calls `each` for the monitors whose histogram is alive, and forgets the others.
fn for_each(mut each: impl FnMut(&mut Kind, &mut Histogram)) {
    if !ANY.get() {
        return;
    }
    MONITORS.with_borrow_mut(|monitors| {
        let mut dead = Vec::new();
        let mut any = false;
        monitors.for_each_with_id(|id, monitor| match monitor.histogram.upgrade() {
            Some(histogram) => {
                any = true;
                each(&mut monitor.kind, &mut histogram.borrow_mut());
            }
            None => dead.push(id),
        });
        for id in dead {
            monitors.remove(id);
        }
        ANY.set(any);
    });
}

/// Whether something is monitored.
pub fn watched() -> bool {
    ANY.get()
}

/// The timers phase: records for the intervals that passed.
pub fn timers() {
    for_each(|kind, histogram| {
        if let Kind::Interval { every, next: Some(next) } = kind {
            let time = Instant::now();
            if *next <= time {
                histogram.record_delta();
                *next = time + *every;
            }
        }
    });
}

/// When the next interval passes: the loop wakes for it, though it does not go on for it.
pub fn next() -> Option<Instant> {
    let mut first: Option<Instant> = None;
    for_each(|kind, _| {
        if let Kind::Interval { next: Some(next), .. } = kind {
            first = Some(first.map_or(*next, |first| first.min(*next)));
        }
    });
    first
}

/// The loop is about to poll, for at most `timeout` (none: for as long as it takes).
pub fn prepare(timeout: Option<Duration>) {
    for_each(|kind, _| {
        if let Kind::Iteration { prepared, timeout: polls, .. } = kind {
            *prepared = now();
            *polls = timeout.map(|timeout| timeout.as_nanos() as u64);
        }
    });
}

/// The loop polled.
pub fn check() {
    for_each(|kind, histogram| {
        if let Kind::Iteration { checked, prepared, timeout } = kind {
            let time = now();
            let late = timeout.map_or(0, |timeout| time.saturating_sub(*prepared).saturating_sub(timeout));
            let took = prepared.saturating_sub(*checked) + late;
            histogram.record(took.max(1) as i64);
            *checked = time;
        }
    });
}

pub(crate) fn install(registry: &mut Registry) {
    let mut module = registry.module("vela:node/loop_delay");
    let result = (|| {
        module
            // Records in the histogram every `resolution` milliseconds, or each iteration
            // when undefined, until `stop` of the number this gives.
            .function("start", |cx: &mut Cx, handle: JsValue, resolution: Option<f64>| -> Result<u32, Throw> {
                let histogram = std::rc::Rc::downgrade(&shared(cx, handle)?);
                let time = now();
                let kind = match resolution {
                    Some(resolution) => {
                        let every = Duration::from_millis(resolution as u64);
                        Kind::Interval { every, next: Instant::now().checked_add(every) }
                    }
                    None => Kind::Iteration { checked: time, prepared: time, timeout: Some(0) },
                };
                ANY.set(true);
                Ok(MONITORS.with_borrow_mut(|monitors| monitors.insert(Monitor { histogram, kind })))
            })?
            .function("stop", |_: &mut Cx, id: u32| {
                MONITORS.with_borrow_mut(|monitors| monitors.remove(id));
            })?;
        Ok::<_, vela_host::RegistrationError>(())
    })();
    result.expect("vela:node/loop_delay installs");
}
