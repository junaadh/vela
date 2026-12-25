//! Host functions backing `fs.watch` (`vela:node/fs_watch`): the kernel's change
//! notification (`vela_sys::watch`), where Node has `uv_fs_event`. `next` waits on the
//! worker pool until the watch has events, so nothing polls.

use vela_host::{Registry, Resolver};
use vela_vm::{Cx, Throw};

use crate::permission::{Scope, check};
use crate::{EINVAL, uv_error};

pub(crate) fn install(registry: &mut Registry) {
    registry
        .module("vela:node/fs_watch")
        .function(
            "start",
            |cx: &mut Cx, path: String, recursive: bool| -> Result<(f64, f64), Throw> {
                check(cx, Scope::FileSystemRead, &path)?;
                Ok(match vela_sys::watch::start(&path, recursive) {
                    Ok(id) => (0.0, f64::from(id)),
                    Err(error) => (f64::from(uv_error(error.raw_os_error().unwrap_or(EINVAL)).0), 0.0),
                })
            },
        )
        .and_then(|module| {
            // Events as `"r<name>"` (rename) or `"c<name>"` (change); empty once stopped.
            module.async_function("next", |id: f64, resolver: Resolver<Vec<String>>| {
                resolver.spawn_blocking(move || {
                    let events = vela_sys::watch::next(id as u32).unwrap_or_default();
                    Ok::<_, String>(
                        events
                            .into_iter()
                            .map(|e| format!("{}{}", if e.rename { 'r' } else { 'c' }, e.name))
                            .collect(),
                    )
                })
            })
        })
        .and_then(|module| {
            module.function("setRefed", |_: &mut Cx, id: f64, refed: bool| vela_sys::watch::set_refed(id as u32, refed))
        })
        .and_then(|module| {
            module.function("stop", |_: &mut Cx, id: f64| {
                vela_sys::watch::stop(id as u32);
            })
        })
        .expect("vela:node/fs_watch installs");
}
