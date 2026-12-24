//! `normalizeString` of Node's lib/path.js, as a host function in `vela:node/path`: programs
//! that build call it for every file they touch, most often with a path that is normal already.

use vela_host::Registry;
use vela_vm::{Cx, JsString, Throw};

const SLASH: u16 = b'/' as u16;
const BACKSLASH: u16 = b'\\' as u16;
const DOT: u16 = b'.' as u16;

/// Where in `path` its normal form is, if that is only without a slash at the start and at
/// the end: no segment is empty, `.` or `..`.
fn normal<T: Copy + Into<u16>>(path: &[T], windows: bool) -> Option<(usize, usize)> {
    let at = |i: usize| -> u16 { path[i].into() };
    let start = usize::from(!path.is_empty() && at(0) == SLASH);
    let mut segment = start;
    for i in start..=path.len() {
        let unit = if i < path.len() { at(i) } else { SLASH };
        if windows && i < path.len() && matches!(unit, SLASH | BACKSLASH) {
            // Each becomes a backslash.
            return None;
        }
        if unit != SLASH {
            continue;
        }
        match i - segment {
            // The end, after a slash there.
            0 if i == path.len() && segment > start => return Some((start, i - 1)),
            0 => return None,
            1 if at(segment) == DOT => return None,
            2 if at(segment) == DOT && at(segment + 1) == DOT => return None,
            _ => segment = i + 1,
        }
    }
    Some((start, path.len()))
}

/// Resolves `.` and `..` in `path`, as Node's function of this name does step by step.
fn normalize_string(path: &[u16], above_root: bool, windows: bool) -> Vec<u16> {
    let separator = if windows { BACKSLASH } else { SLASH };
    let is_separator = |unit: u16| unit == SLASH || windows && unit == BACKSLASH;
    let mut res: Vec<u16> = Vec::with_capacity(path.len());
    let mut last_segment = 0;
    // Where the segment starts: one past the last slash.
    let mut segment = 0;
    // How many dots it has been so far; `None` when there is something else in it.
    let mut dots = Some(0);
    let mut unit = 0;
    for i in 0..=path.len() {
        if i < path.len() {
            unit = path[i];
        } else if is_separator(unit) {
            break;
        } else {
            unit = SLASH;
        }
        if !is_separator(unit) {
            dots = if unit == DOT { dots.map(|n| n + 1) } else { None };
            continue;
        }
        if segment == i || dots == Some(1) {
            // Nothing.
        } else if dots == Some(2) {
            let up = res.len() < 2 || last_segment != 2 || !res.ends_with(&[DOT, DOT]);
            if up && !res.is_empty() {
                let cut = if res.len() > 2 { res.len().checked_sub(last_segment + 1) } else { None };
                res.truncate(cut.unwrap_or(0));
                last_segment = match cut {
                    Some(_) => res.iter().rev().take_while(|&&unit| unit != separator).count(),
                    None => 0,
                };
            } else if above_root {
                if !res.is_empty() {
                    res.push(separator);
                }
                res.extend([DOT, DOT]);
                last_segment = 2;
            }
        } else {
            if !res.is_empty() {
                res.push(separator);
            }
            res.extend(&path[segment..i]);
            last_segment = i - segment;
        }
        segment = i + 1;
        dots = Some(0);
    }
    res
}

pub(crate) fn install(registry: &mut Registry) {
    registry
        .module("vela:node/path")
        .function("normalizeString", |cx: &mut Cx, path: JsString, above_root: bool, windows: bool| -> Result<JsString, Throw> {
            let whole = match cx.with_latin1(path, |bytes| normal(bytes, windows))? {
                Some(whole) => whole,
                None => normal(&cx.units(path)?, windows),
            };
            if let Some((start, end)) = whole {
                return cx.substring(path, start, end);
            }
            let res = normalize_string(&cx.units(path)?, above_root, windows);
            cx.string_from_units(&res)
        })
        .expect("vela:node/path registers once");
}
