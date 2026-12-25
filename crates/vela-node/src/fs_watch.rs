//! Host functions backing `fs.watch` (`vela:node/fs_watch`): the kernel's change
//! notification (`vela_sys::watch`), where Node has `uv_fs_event`. Nothing polls, and no
//! thread waits: there may be any number of watches.

use vela_host::{DetachedResolver, Registry, Resolver};
use vela_sys::watch;
use vela_vm::{Cx, Throw};

use crate::permission::{Scope, check};
use crate::{EINVAL, uv_error};

/// Settles `resolver` with the watch's next events: `"r<name>"` (rename) or `"c<name>"` (change),
/// without a name when it is not known. None once the watch stopped.
fn wait(id: u32, resolver: DetachedResolver<Vec<String>>) {
    let ready = resolver.on_ready(move |resolver| match watch::take(id) {
        // It was only woken.
        Some(events) if events.is_empty() => wait(id, resolver),
        events => resolver.resolve(
            events
                .unwrap_or_default()
                .into_iter()
                .map(|event| format!("{}{}", if event.rename { 'r' } else { 'c' }, event.name.unwrap_or_default()))
                .collect(),
        ),
    });
    watch::wait(id, ready);
}

pub(crate) fn install(registry: &mut Registry) {
    registry
        .module("vela:node/fs_watch")
        .function(
            "start",
            |cx: &mut Cx, path: String, recursive: bool| -> Result<(f64, f64), Throw> {
                check(cx, Scope::FileSystemRead, &path)?;
                Ok(match watch::start(&path, recursive) {
                    Ok(id) => (0.0, f64::from(id)),
                    Err(error) => (f64::from(uv_error(error.raw_os_error().unwrap_or(EINVAL)).0), 0.0),
                })
            },
        )
        .and_then(|module| {
            module.async_function("next", |id: f64, resolver: Resolver<Vec<String>>| wait(id as u32, resolver.detached()))
        })
        .and_then(|module| {
            module.function("setRefed", |_: &mut Cx, id: f64, refed: bool| watch::set_refed(id as u32, refed))
        })
        .and_then(|module| {
            module.function("stop", |_: &mut Cx, id: f64| {
                watch::stop(id as u32);
            })
        })
        .expect("vela:node/fs_watch installs");
}
