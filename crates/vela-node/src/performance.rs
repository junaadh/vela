//! What Node's `internalBinding('performance')` gives besides histograms
//! (`vela:node/performance`): when the process got how far, and its garbage collections.

use crate::{ORIGIN, started};
use std::sync::OnceLock;
use std::time::Instant;
use vela_host::{Registry, Typed};
use vela_vm::{Cx, Throw};

/// The steps of a process's start, in their order (`performance.nodeTiming`).
#[derive(Clone, Copy)]
pub enum Milestone {
    /// The command line is read.
    NodeStart,
    /// There is a VM.
    V8Start,
    /// A program begins...
    Environment,
    /// ...and Node's library is ready for it.
    BootstrapComplete,
}

static MILESTONES: [OnceLock<Instant>; 4] = [const { OnceLock::new() }; 4];

/// The process got to `milestone` now, if it had not before.
pub fn reached(milestone: Milestone) {
    MILESTONES[milestone as usize].get_or_init(Instant::now);
}

/// Nanoseconds from the process's start to `at`; -1 if that has not come.
fn since_start(at: Option<Instant>) -> f64 {
    at.map_or(-1.0, |at| at.saturating_duration_since(started()).as_nanos() as f64)
}

pub(crate) fn install(registry: &mut Registry) {
    let mut module = registry.module("vela:node/performance");
    let result = (|| {
        module
            // Microseconds from 1970 to this process's start.
            .function("startedAt", |_: &mut Cx| -> f64 {
                started();
                ORIGIN.get().map_or(0.0, |(_, since_epoch)| since_epoch.as_micros() as f64)
            })?
            // By their numbers, the [Milestone]s, then the loop's start and exit.
            .function("milestone", |_: &mut Cx, which: u32| -> f64 {
                let metrics = vela_host::loop_metrics();
                since_start(match which {
                    0..4 => MILESTONES[which as usize].get().copied(),
                    4 => metrics.started,
                    _ => metrics.ended,
                })
            })?
            .function("markBootstrapComplete", |_: &mut Cx| reached(Milestone::BootstrapComplete))?
            .function("trackCollections", |cx: &mut Cx, on: bool| cx.track_collections(on))?
            // Of each: when it began (as `milestone`), the nanoseconds it took, 1 if the program
            // asked for it, and the heap's total, used and external bytes before and after.
            .function("takeCollections", |cx: &mut Cx| -> Result<Typed<f64>, Throw> {
                let collections = cx.take_collections();
                let mut numbers = Vec::with_capacity(collections.len() * 9);
                for one in collections {
                    numbers.extend([since_start(Some(one.began)), one.took.as_nanos() as f64, f64::from(u8::from(one.requested))]);
                    for heap in [one.before, one.after] {
                        numbers.extend([heap.total as f64, heap.used as f64, heap.external as f64]);
                    }
                }
                Ok(Typed(numbers))
            })?;
        Ok::<_, vela_host::RegistrationError>(())
    })();
    result.expect("vela:node/performance installs");
}
