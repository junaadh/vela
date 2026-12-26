//! `normalizeString` of Node's lib/path.js, what its `relative` does with two resolved paths,
//! and its searches for the parts of a POSIX path, as host functions in `vela:node/path`:
//! programs that build call them for every file they touch, most often with a path that is
//! normal already.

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

/// Where the normal form of an absolute `path` is in it, without the slash at the start.
fn below_root<T: Copy + Into<u16>>(path: &[T]) -> Option<(usize, usize)> {
    if path.len() == 1 { Some((1, 1)) } else { normal(path, false) }
}

/// The way from one absolute normal path to another, both without the slash at the start: up
/// how many directories, then down what of `to` starts here.
fn way<T: Copy + Into<u16>, U: Copy + Into<u16>>(from: &[T], to: &[U]) -> (usize, usize) {
    let same = from.iter().zip(to).take_while(|&(&a, &b)| a.into() == b.into()).count();
    let ends = |unit: Option<u16>| unit.is_none_or(|unit| unit == SLASH);
    let (next_from, next_to) = (from.get(same).map(|&unit| unit.into()), to.get(same).map(|&unit| unit.into()));
    // What both begin with, up to the end of a segment.
    let shared = if ends(next_from) && ends(next_to) {
        same
    } else {
        to[..same].iter().rposition(|&unit| unit.into() == SLASH).unwrap_or(0)
    };
    let left = &from[shared..];
    let slashes = left.iter().filter(|&&unit| unit.into() == SLASH).count();
    // Each segment of `left` has a slash before it, but the first of a whole path.
    let up = if shared > 0 || left.is_empty() { slashes } else { slashes + 1 };
    (up, if shared > 0 { (shared + 1).min(to.len()) } else { 0 })
}

/// `..` as often as `up` says, at least once, then `rest`.
fn climb<T: Copy + From<u8>>(up: usize, rest: &[T]) -> Vec<T> {
    let mut path = Vec::with_capacity(3 * up + rest.len());
    for _ in 0..up {
        path.extend(b"../".map(T::from));
    }
    path.extend(rest);
    if rest.is_empty() {
        path.pop();
    }
    path
}

/// `path.posix.relative` of two absolute paths.
fn relative(cx: &mut Cx, from: JsString, to: JsString) -> Result<JsString, Throw> {
    // Mostly both are normal and a byte a unit.
    let plain = cx.with_latin1(from, |from| {
        cx.with_latin1(to, |to| {
            let ((from_start, from_end), (start, end)) = (below_root(from)?, below_root(to)?);
            let (up, down) = way(&from[from_start..from_end], &to[start..end]);
            Some(if up == 0 { Ok((start + down, end)) } else { Err(climb(up, &to[start + down..end])) })
        })
    })?;
    match plain.transpose()?.flatten().flatten() {
        Some(Ok((start, end))) => cx.substring(to, start, end),
        Some(Err(path)) => cx.string_from_latin1(&path),
        None => {
            let from = normalize_string(&cx.units(from)?, false, false);
            let to = normalize_string(&cx.units(to)?, false, false);
            let (up, down) = way(&from, &to);
            cx.string_from_units(&if up == 0 { to[down..].to_vec() } else { climb(up, &to[down..]) })
        }
    }
}

/// `end`, the end of the last segment of `path` without the slashes after it, and where that
/// segment starts. None when there are only slashes.
fn last_segment<T: Copy + Into<u16>>(path: &[T]) -> Option<(usize, usize)> {
    let is_slash = |&unit: &T| unit.into() == SLASH;
    let end = path.iter().rposition(|unit| !is_slash(unit))? + 1;
    Some((path[..end].iter().rposition(is_slash).map_or(0, |at| at + 1), end))
}

/// What `path.posix.dirname` gives for a `path` that is not empty.
enum Dirname {
    Root,
    /// `//`, for what is right below two slashes.
    TwoSlashes,
    Here,
    Until(usize),
}

fn dirname<T: Copy + Into<u16>>(path: &[T]) -> Dirname {
    let rooted = path[0].into() == SLASH;
    // The slash before the last segment, but for one the path starts with.
    match last_segment(path).and_then(|(start, _)| start.checked_sub(1)) {
        None | Some(0) if rooted => Dirname::Root,
        None | Some(0) => Dirname::Here,
        Some(1) if rooted => Dirname::TwoSlashes,
        Some(end) => Dirname::Until(end),
    }
}

/// Where `path.posix.basename` is in `path`, without `suffix` if it ends with that and is more.
fn basename<T: Copy + Into<u16>>(path: &[T], suffix: &[u16]) -> (usize, usize) {
    // A suffix longer than the path is none.
    let suffix = if suffix.len() <= path.len() { suffix } else { &[] };
    let same = |(&unit, &other): (&T, &u16)| unit.into() == other;
    if suffix.len() == path.len() && path.iter().zip(suffix).all(same) {
        return (0, 0);
    }
    let Some((start, end)) = last_segment(path) else {
        // Node gives the slashes back when it was to look for a suffix.
        return (0, if suffix.is_empty() { 0 } else { path.len() });
    };
    let segment = &path[start..end];
    let matched = segment.iter().rev().zip(suffix.iter().rev()).take_while(|&pair| same(pair)).count();
    if matched == suffix.len() {
        // All of it is the suffix: it stays.
        return (start, if matched == segment.len() { end } else { end - matched });
    }
    // The start of the path came before it was known whether the suffix is there: Node then
    // takes the path to its end.
    (start, if matched == segment.len() { path.len() } else { end })
}

/// Where `path.posix.extname` is in `path`.
fn extname<T: Copy + Into<u16>>(path: &[T]) -> (usize, usize) {
    let Some((start, end)) = last_segment(path) else { return (0, 0) };
    let is_dot = |&unit: &T| unit.into() == DOT;
    match path[start..end].iter().rposition(is_dot) {
        // Not of a name that starts with its only dot, nor of `..`.
        Some(at) if at > 0 && !(at == 1 && end - start == 2 && is_dot(&path[start])) => (start + at, end),
        _ => (0, 0),
    }
}

/// `$f(units of $path, ...)`, for units of either width.
macro_rules! of_units {
    ($cx:ident, $path:ident, $f:ident $(, $more:expr)*) => {
        match $cx.with_latin1($path, |path| $f(path $(, $more)*))? {
            Some(found) => found,
            None => $f(&$cx.units($path)? $(, $more)*),
        }
    };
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
        .and_then(|module| module.function("relative", relative))
        .and_then(|module| {
            module.function("dirname", |cx: &mut Cx, path: JsString| -> Result<JsString, Throw> {
                match of_units!(cx, path, dirname) {
                    Dirname::Root => cx.string("/"),
                    Dirname::TwoSlashes => cx.string("//"),
                    Dirname::Here => cx.string("."),
                    Dirname::Until(end) => cx.substring(path, 0, end),
                }
            })
        })
        .and_then(|module| {
            module.function("basename", |cx: &mut Cx, path: JsString| -> Result<JsString, Throw> {
                let (start, end) = of_units!(cx, path, basename, &[]);
                cx.substring(path, start, end)
            })
        })
        .and_then(|module| {
            module.function("basenameWithout", |cx: &mut Cx, path: JsString, suffix: JsString| -> Result<JsString, Throw> {
                let (start, end) = {
                    let suffix = cx.units(suffix)?;
                    of_units!(cx, path, basename, &suffix)
                };
                cx.substring(path, start, end)
            })
        })
        .and_then(|module| {
            module.function("extname", |cx: &mut Cx, path: JsString| -> Result<JsString, Throw> {
                let (start, end) = of_units!(cx, path, extname);
                cx.substring(path, start, end)
            })
        })
        .expect("vela:node/path registers once");
}
