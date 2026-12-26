//! What `node:sea` and `vela:sea` know of the application this executable is, and its files as
//! `node:fs` reads them: the ones the loader reads too (see [vela_sys::embedded]).

use crate::{Cx, JsValue, Throw};
use std::path::Path;
use vela_host::Registry;
use vela_sys::embedded::application::File;
use vela_sys::embedded::{self, Application, Entry, Kind};

/// The application, once `main` found it whole.
fn application() -> Option<&'static Application<'static>> {
    embedded::application().ok().flatten()
}

/// What it can ask for by name: of a program, each of its files.
fn assets(application: &'static Application<'static>) -> impl Iterator<Item = (&'static str, &'static [u8])> {
    let files = application.files.iter().filter(|_| application.kind == Kind::Program).filter_map(|&(name, file)| match file {
        File::Content(content) => Some((name, content)),
        _ => None,
    });
    application.assets.iter().copied().chain(files)
}

fn find(path: &str, follow: bool) -> Option<(String, Entry<'static>)> {
    embedded::mounted()?.find(Path::new(path), follow)
}

pub(crate) fn install(registry: &mut Registry) {
    registry
        .module("vela:node/sea")
        .function("isSea", |_: &mut Cx| -> bool { application().is_some() })
        .and_then(|module| module.function("isVfsEnabled", |_: &mut Cx| -> bool { application().is_some_and(|application| application.mounts) }))
        .and_then(|module| {
            module.function("isExperimentalSeaWarningNeeded", |_: &mut Cx| -> bool {
                application().is_some_and(|application| application.kind != Kind::Program && !application.quiet)
            })
        })
        // Whether `vela compile` made it.
        .and_then(|module| module.function("isProgram", |_: &mut Cx| -> bool { application().is_some_and(|application| application.kind == Kind::Program) }))
        .and_then(|module| {
            module.function("embeddedRoot", |_: &mut Cx| -> Option<String> {
                application().filter(|application| application.mounts).map(|_| embedded::ROOT.into())
            })
        })
        // The main script's path and text, and whether it is a module; nothing when it is a file.
        .and_then(|module| {
            module.function("mainScript", |_: &mut Cx| -> Option<(String, String, bool)> {
                let application = application().filter(|application| application.kind != Kind::Program && !application.mounts)?;
                Some((application.main.into(), String::from_utf8_lossy(application.source).into_owned(), application.kind == Kind::Module))
            })
        })
        .and_then(|module| {
            module.function("getAsset", |cx: &mut Cx, key: String| -> Result<Option<JsValue>, Throw> {
                let asset = application().and_then(|application| assets(application).find(|(name, _)| *name == key));
                asset.map(|(_, content)| Ok(cx.new_array_buffer(content)?.value())).transpose()
            })
        })
        .and_then(|module| {
            module.function("getAssetKeys", |_: &mut Cx| -> Vec<String> {
                application().map_or_else(Vec::new, |application| assets(application).map(|(key, _)| key.to_string()).collect())
            })
        })
        // How many bytes the file has; -1 for a folder, -2 for a link, and -3 for nothing.
        .and_then(|module| {
            module.function("stat", |_: &mut Cx, path: String, follow: bool| -> f64 {
                match find(&path, follow) {
                    Some((_, Entry::File(content))) => content.len() as f64,
                    Some((_, Entry::Folder(_))) => -1.0,
                    Some((_, Entry::Link(_))) => -2.0,
                    None => -3.0,
                }
            })
        })
        .and_then(|module| {
            module.function("read", |cx: &mut Cx, path: String| -> Result<Option<JsValue>, Throw> {
                let Some((_, Entry::File(content))) = find(&path, true) else { return Ok(None) };
                Ok(Some(cx.new_array_buffer(content)?.value()))
            })
        })
        .and_then(|module| {
            module.function("list", |_: &mut Cx, path: String| -> Option<Vec<String>> {
                let Some((_, Entry::Folder(names))) = find(&path, true) else { return None };
                Some(names.iter().map(|name| name.to_string()).collect())
            })
        })
        .and_then(|module| module.function("realPath", |_: &mut Cx, path: String| -> Option<String> { find(&path, true).map(|(path, _)| path) }))
        // Where a link leads, from the root.
        .and_then(|module| {
            module.function("link", |_: &mut Cx, path: String| -> Option<String> {
                let Some((_, Entry::Link(to))) = find(&path, false) else { return None };
                Some(to.into())
            })
        })
        .expect("vela:node/sea registers once");
}
