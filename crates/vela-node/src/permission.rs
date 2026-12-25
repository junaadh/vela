//! Node's permission model (src/permission/): what `--permission` lets a program do.
//!
//! The host functions that touch a file, a process, a socket or an addon ask here before they do,
//! so that no JavaScript goes around it. Without the flag all it costs them is one load of
//! [`OPTIONS`]. What is granted is the program's own thread's: nothing is locked.

use std::cell::{Cell, RefCell};
use std::path::Path;
use std::sync::OnceLock;
use vela_host::{Callback, ErrorKind, FromJs, Persistent, Registry, Typed};
use vela_vm::{Cx, JsValue, Throw};

/// What can be granted, as Node's `PermissionScope` has it. JavaScript knows a scope by its number
/// (internal/process/permission.ts).
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    FileSystem,
    FileSystemRead,
    FileSystemWrite,
    ChildProcess,
    Wasi,
    WorkerThreads,
    Inspector,
    Net,
    Addon,
    Ffi,
    OpensslStore,
}

/// Each scope's name in errors, its name for `process.permission`, and the flag that grants it.
const SCOPES: [(Scope, &str, &str, &str); 11] = [
    (Scope::FileSystem, "FileSystem", "fs", ""),
    (Scope::FileSystemRead, "FileSystemRead", "fs.read", "--allow-fs-read"),
    (Scope::FileSystemWrite, "FileSystemWrite", "fs.write", "--allow-fs-write"),
    (Scope::ChildProcess, "ChildProcess", "child", "--allow-child-process"),
    (Scope::Wasi, "WASI", "wasi", "--allow-wasi"),
    (Scope::WorkerThreads, "WorkerThreads", "worker", "--allow-worker"),
    (Scope::Inspector, "Inspector", "inspector", "--allow-inspector"),
    (Scope::Net, "Net", "net", "--allow-net"),
    (Scope::Addon, "Addon", "addon", "--allow-addons"),
    (Scope::Ffi, "FFI", "ffi", "--allow-ffi"),
    (Scope::OpensslStore, "OpenSSLStore", "openssl.store", "--allow-openssl-store"),
];

impl Scope {
    fn labelled(label: &str) -> Option<Scope> {
        SCOPES.iter().find(|scope| scope.2 == label).map(|scope| scope.0)
    }
}

/// What the flags say.
#[derive(Default)]
pub struct Options {
    /// `--permission-audit`: what is not granted is told of, and done.
    pub audit: bool,
    /// `--allow-fs-read`, with what is granted without it: see [`enable`].
    pub read: Vec<String>,
    pub write: Vec<String>,
    /// The other scopes that have their flag.
    pub granted: Vec<Scope>,
    /// The descriptor of the channel to the parent, which is no other socket to take.
    pub channel: Option<i32>,
}

static OPTIONS: OnceLock<Options> = OnceLock::new();

/// Turns the model on, for as long as this process runs. Before any of its program does.
pub fn enable(options: Options) {
    // The first stays: nothing may loosen it.
    let _ = OPTIONS.set(options);
}

pub fn enabled() -> bool {
    OPTIONS.get().is_some()
}

/// The paths granted for reading or for writing.
#[derive(Default)]
struct Paths {
    /// `*` was granted.
    all: bool,
    tree: Tree,
    /// Each grant, also one that another covers: it is left when that one is dropped.
    granted: Vec<Vec<u8>>,
}

impl Paths {
    fn new(paths: &[String]) -> Paths {
        let mut made = Paths::default();
        for path in paths {
            if path == "*" {
                made.all = true;
                break;
            }
            made.grant(with_wildcard(resolve(path.as_bytes())));
        }
        made
    }

    fn grant(&mut self, path: Vec<u8>) {
        if !self.tree.finds(&path) {
            self.tree.insert(&path);
        }
        if !self.granted.contains(&path) {
            self.granted.push(path);
        }
    }

    fn has(&self, path: &[u8]) -> bool {
        self.all || (!path.is_empty() && !self.granted.is_empty() && self.tree.finds(&resolve(path)))
    }

    /// Only what was granted is dropped: not a part of it, and nothing of `*`.
    fn drop(&mut self, path: &[u8]) {
        if path.is_empty() {
            *self = Paths::default();
        } else if !self.all {
            let path = with_wildcard(resolve(path));
            if let Some(at) = self.granted.iter().position(|granted| *granted == path) {
                self.granted.remove(at);
                self.tree = Tree::default();
                for path in &self.granted {
                    self.tree.insert(path);
                }
            }
        }
    }
}

/// What this thread's program may do yet.
struct State {
    read: Paths,
    write: Paths,
    others: [bool; SCOPES.len()],
}

impl State {
    fn new(options: &Options) -> State {
        let mut others = [false; SCOPES.len()];
        for &scope in &options.granted {
            others[scope as usize] = true;
        }
        State { read: Paths::new(&options.read), write: Paths::new(&options.write), others }
    }

    fn has(&self, scope: Scope, resource: &[u8]) -> bool {
        match scope {
            Scope::FileSystem => self.read.all && self.write.all,
            Scope::FileSystemRead => self.read.has(resource),
            Scope::FileSystemWrite => self.write.has(resource),
            _ => self.others[scope as usize],
        }
    }

    fn drop(&mut self, scope: Scope, resource: &[u8]) {
        if matches!(scope, Scope::FileSystem | Scope::FileSystemRead) {
            self.read.drop(resource);
        }
        if matches!(scope, Scope::FileSystem | Scope::FileSystemWrite) {
            self.write.drop(resource);
        }
        self.others[scope as usize] = false;
    }
}

/// Tells JavaScript what was not granted or was dropped: the scope, the resource, and which.
type Publish = Callback<fn(u32, String, bool)>;

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    /// Taken while it runs: what its subscribers do is not published.
    static PUBLISH: Cell<Option<Publish>> = const { Cell::new(None) };
}

fn with_state<R>(options: &Options, read: impl FnOnce(&mut State) -> R) -> R {
    STATE.with_borrow_mut(|state| read(state.get_or_insert_with(|| State::new(options))))
}

fn publish(cx: &mut Cx, scope: Scope, resource: &[u8], dropped: bool) -> Result<(), Throw> {
    let Some(callback) = PUBLISH.take() else { return Ok(()) };
    let result = callback.call(cx, (scope as u32, String::from_utf8_lossy(resource).into_owned(), dropped));
    PUBLISH.set(Some(callback));
    result
}

/// Whether `scope` is granted for `resource` (all of it when that is empty). Told of when it is not.
pub(crate) fn granted(cx: &mut Cx, scope: Scope, resource: &[u8]) -> Result<bool, Throw> {
    let Some(options) = OPTIONS.get() else { return Ok(true) };
    let granted = with_state(options, |state| state.has(scope, resource));
    if !granted {
        publish(cx, scope, resource, false)?;
    }
    Ok(granted)
}

/// Throws Node's ERR_ACCESS_DENIED unless `scope` is granted for `resource`.
#[inline]
pub(crate) fn check(cx: &mut Cx, scope: Scope, resource: &str) -> Result<(), Throw> {
    match OPTIONS.get() {
        None => Ok(()),
        Some(options) => check_enabled(cx, options, scope, resource),
    }
}

#[cold]
fn check_enabled(cx: &mut Cx, options: &Options, scope: Scope, resource: &str) -> Result<(), Throw> {
    // Calling JavaScript spends the handles made before: the error is made after.
    if granted(cx, scope, resource.as_bytes())? || options.audit {
        return Ok(());
    }
    let (_, name, _, flag) = SCOPES[scope as usize];
    let advice = if flag.is_empty() { String::new() } else { format!("Use {flag} to manage permissions.") };
    refuse(cx, &format!("Access to this API has been restricted. {advice}"), name, resource)
}

/// Does `check`, and gives `value` back: a handle does not outlast the JavaScript that may hear of it.
#[inline]
pub(crate) fn keeping<T: FromJs + Into<JsValue>>(
    cx: &mut Cx,
    value: T,
    check: impl FnOnce(&mut Cx) -> Result<(), Throw>,
) -> Result<T, Throw> {
    if !enabled() {
        return Ok(value);
    }
    let kept = Persistent::new(cx, value)?;
    check(cx)?;
    kept.get(cx)
}

/// [`check`] for what was asked for before: it is not told of again.
pub(crate) fn check_again(cx: &mut Cx, scope: Scope, resource: &str) -> Result<(), Throw> {
    let publish = PUBLISH.take();
    let checked = check(cx, scope, resource);
    PUBLISH.set(publish);
    checked
}

fn refuse(cx: &mut Cx, message: &str, permission: &str, resource: &str) -> Result<(), Throw> {
    let error = cx.new_error(ErrorKind::Error, message)?;
    for (name, value) in [("code", "ERR_ACCESS_DENIED"), ("permission", permission), ("resource", resource)] {
        let value = cx.string(value)?;
        cx.set(error, name, value)?;
    }
    Err(Throw::Value(error.value()))
}

/// Throws whenever the model is on, as node:fs does for what is done to a file by its descriptor, which
/// may have been opened for reading.
pub(crate) fn check_off(cx: &mut Cx, api: &str) -> Result<(), Throw> {
    if enabled() {
        return refuse(cx, &format!("{api} API is disabled when Permission Model is enabled."), "", "");
    }
    Ok(())
}

/// [`check`] for what opens `path` with `flags`.
pub(crate) fn check_open(cx: &mut Cx, path: &str, flags: i32) -> Result<(), Throw> {
    if !enabled() {
        return Ok(());
    }
    let access = flags & libc::O_ACCMODE;
    if access != libc::O_WRONLY {
        check(cx, Scope::FileSystemRead, path)?;
    }
    // Some write to the file though it is opened for reading.
    if access != libc::O_RDONLY || flags & (libc::O_APPEND | libc::O_CREAT | libc::O_TRUNC) != 0 {
        check(cx, Scope::FileSystemWrite, path)?;
    }
    Ok(())
}

/// [`check`] for what reads `from` and writes `to`.
pub(crate) fn check_copy(cx: &mut Cx, from: &str, to: &str) -> Result<(), Throw> {
    check(cx, Scope::FileSystemRead, from)?;
    check(cx, Scope::FileSystemWrite, to)
}

/// [`check`] for what makes `from` known as `to`, or moves it there: through the new name all can be
/// done to it.
pub(crate) fn check_move(cx: &mut Cx, from: &str, to: &str) -> Result<(), Throw> {
    check(cx, Scope::FileSystemRead, from)?;
    check(cx, Scope::FileSystemWrite, from)?;
    check(cx, Scope::FileSystemWrite, to)
}

/// For what loads an addon, with `global`, which it gives back. Without its flag Node loads none at
/// all, and says so otherwise than when the permission was dropped.
pub fn check_addon(cx: &mut Cx, global: JsValue) -> Result<JsValue, Throw> {
    let Some(options) = OPTIONS.get() else { return Ok(global) };
    if !options.audit && !options.granted.contains(&Scope::Addon) {
        let error = cx.new_error(ErrorKind::Error, "Cannot load native addon because loading addons is disabled.")?;
        let code = cx.string("ERR_DLOPEN_DISABLED")?;
        cx.set(error, "code", code)?;
        return Err(Throw::Value(error.value()));
    }
    keeping(cx, global, |cx| check(cx, Scope::Addon, ""))
}

/// [`check`] for what makes a folder of a name that starts with `prefix`.
pub(crate) fn check_temporary(cx: &mut Cx, prefix: &str) -> Result<(), Throw> {
    if enabled() { check(cx, Scope::FileSystemWrite, &format!("{prefix}XXXXXX")) } else { Ok(()) }
}

/// [`check`] for taking descriptor `fd` for a stream: whatever it is connected to is the network,
/// but for the standard streams and the channel to the parent.
pub(crate) fn check_adopt(cx: &mut Cx, fd: i32) -> Result<(), Throw> {
    match OPTIONS.get() {
        Some(options) if !(0..=2).contains(&fd) && options.channel != Some(fd) => check(cx, Scope::Net, ""),
        _ => Ok(()),
    }
}

/// Whether the module loader may read `path`. It has no VM to tell of it with, as Node has while it
/// resolves.
pub fn may_load(path: &Path) -> bool {
    let Some(options) = OPTIONS.get() else { return true };
    options.audit || with_state(options, |state| state.read.has(path.as_os_str().as_encoded_bytes()))
}

/// Whether the program may read `path`, or with `write` write it: for Vela's own work on its behalf.
pub fn may_use(path: &Path, write: bool) -> bool {
    let Some(options) = OPTIONS.get() else { return true };
    let scope = if write { Scope::FileSystemWrite } else { Scope::FileSystemRead };
    options.audit || with_state(options, |state| state.has(scope, path.as_os_str().as_encoded_bytes()))
}

/// Whether addons are refused: a package's `node-addons` files are then none of its exports.
pub fn refuses_addons() -> bool {
    OPTIONS.get().is_some_and(|options| !options.audit && !with_state(options, |state| state.has(Scope::Addon, b"")))
}

/// Node's `PathResolve`: absolute and without `.`, `..` and a slash at its end. Links stay.
fn resolve(path: &[u8]) -> Vec<u8> {
    let current = if path.starts_with(b"/") { None } else { std::env::current_dir().ok() };
    let current = current.as_ref().map_or(&b""[..], |dir| dir.as_os_str().as_encoded_bytes());
    let mut parts: Vec<&[u8]> = Vec::new();
    for part in current.split(|&byte| byte == b'/').chain(path.split(|&byte| byte == b'/')) {
        match part {
            b"" | b"." => {}
            b".." => {
                parts.pop();
            }
            _ => parts.push(part),
        }
    }
    let mut resolved = Vec::with_capacity(current.len() + path.len() + 1);
    for part in parts {
        resolved.push(b'/');
        resolved.extend_from_slice(part);
    }
    if resolved.is_empty() {
        resolved.push(b'/');
    }
    resolved
}

/// Node's `WildcardIfDir`: a folder is all that is in it.
fn with_wildcard(mut path: Vec<u8>) -> Vec<u8> {
    use std::os::unix::ffi::OsStrExt as _;
    if Path::new(std::ffi::OsStr::from_bytes(&path)).is_dir() {
        if path.last() != Some(&b'/') {
            path.push(b'/');
        }
        path.push(b'*');
    }
    path
}

/// Node's `RadixTree` of granted paths, with what it makes of a `*` in the middle of one.
#[derive(Default)]
struct Tree {
    root: Node,
}

#[derive(Default)]
struct Node {
    prefix: Vec<u8>,
    /// By the first byte of their prefix.
    children: Vec<(u8, Node)>,
    /// What follows a `*`.
    wildcard: Option<Box<Node>>,
    /// A path ends here though others go on.
    leaf: bool,
}

impl Tree {
    fn finds(&self, path: &[u8]) -> bool {
        let mut node = &self.root;
        if node.children.is_empty() {
            return false;
        }
        let mut at = 0;
        loop {
            if at == path.len() && node.ends() {
                return true;
            }
            let Some(next) = node.next(path, at) else { return false };
            node = next;
            at += node.prefix.len();
            // Without the slash and the star.
            if node.wildcard.is_some() && path.len() + 2 >= at {
                return true;
            }
        }
    }

    fn insert(&mut self, path: &[u8]) {
        let mut node = &mut self.root;
        let mut from = 0;
        for to in 1..=path.len() {
            let star = path[to - 1] == b'*';
            if star || to == path.len() {
                // Node takes `to` bytes here, not those up to `to`.
                node = node.child(&path[from..path.len().min(from + to)]);
            }
            if star {
                node = &mut **node.wildcard.get_or_insert_default();
                from = to;
            }
        }
    }
}

impl Node {
    fn new(prefix: &[u8]) -> Node {
        Node { prefix: prefix.to_vec(), ..Node::default() }
    }

    fn ends(&self) -> bool {
        self.leaf || self.children.is_empty()
    }

    fn position(&self, label: u8) -> Option<usize> {
        self.children.iter().position(|child| child.0 == label)
    }

    /// The node for `path` below this one, made if it is not there.
    fn child(&mut self, path: &[u8]) -> &mut Node {
        let Some(&label) = path.first() else {
            self.leaf = true;
            return self;
        };
        let Some(at) = self.position(label) else {
            self.children.push((label, Node::new(path)));
            return &mut self.children.last_mut().expect("it was pushed").1;
        };
        let child = &mut self.children[at].1;
        let ended = child.ends();
        let shared = child.prefix.iter().zip(path).take_while(|(one, other)| one == other).count();
        if shared < child.prefix.len() {
            // What they share becomes their parent.
            let rest = child.prefix.split_off(shared);
            let parent = Node::new(&child.prefix);
            let mut old = std::mem::replace(child, parent);
            let label = rest[0];
            old.prefix = rest;
            child.children.push((label, old));
        } else if ended {
            child.leaf = true;
        }
        child.child(&path[shared..])
    }

    /// The child that goes on with `path` from `at`.
    fn next(&self, path: &[u8], mut at: usize) -> Option<&Node> {
        let label = *path.get(at)?;
        if self.children.len() > 1
            && let Some(star) = self.position(b'*')
        {
            return Some(&self.children[star].1);
        }
        let child = &self.children[self.position(label)?].1;
        for &byte in &child.prefix {
            if byte == b'*' {
                return Some(child);
            }
            match path.get(at) {
                // A folder without its slash.
                None if byte == b'/' => continue,
                Some(&here) if here == byte => at += 1,
                _ => return None,
            }
        }
        Some(child)
    }
}

/// `text` or `bytes`, of which JavaScript gives one: a path may be no UTF-8.
fn reference(text: Option<String>, bytes: Option<Typed<u8>>) -> Option<Vec<u8>> {
    text.map(String::into_bytes).or_else(|| bytes.map(|bytes| bytes.to_vec()))
}

pub(crate) fn install(registry: &mut Registry) {
    let mut module = registry.module("vela:node/permission");
    let result = (|| {
        module
            .function("enabled", |_: &mut Cx| -> bool { enabled() })?
            .function("auditing", |_: &mut Cx| -> bool { OPTIONS.get().is_some_and(|options| options.audit) })?
            // Node's `permission.has` and `permission.drop`, by a scope's label.
            .function("has", |cx: &mut Cx, label: String, text: Option<String>, bytes: Option<Typed<u8>>| -> Result<bool, Throw> {
                let Some(scope) = Scope::labelled(&label) else { return Ok(false) };
                match reference(text, bytes) {
                    Some(resource) if resource.is_empty() => Ok(false),
                    resource => granted(cx, scope, &resource.unwrap_or_default()),
                }
            })?
            .function("drop", |cx: &mut Cx, label: String, text: Option<String>, bytes: Option<Typed<u8>>| -> Result<(), Throw> {
                let (Some(scope), Some(options)) = (Scope::labelled(&label), OPTIONS.get()) else { return Ok(()) };
                let resource = reference(text, bytes).unwrap_or_default();
                with_state(options, |state| state.drop(scope, &resource));
                publish(cx, scope, &resource, true)
            })?
            // Throws unless the network is granted for `resource`: for the resolver, which is JavaScript.
            .function("checkNet", |cx: &mut Cx, resource: String| -> Result<(), Throw> { check(cx, Scope::Net, &resource) })?
            // As src/node_worker.cc asks when a Worker is made. Its process is started later.
            .function("checkRead", |cx: &mut Cx, path: String| -> Result<(), Throw> {
                check(cx, Scope::FileSystemRead, &path)
            })?
            // For Node's trace file, which Vela does not write, and heap snapshots.
            .function("checkWrite", |cx: &mut Cx, path: String| -> Result<(), Throw> {
                check(cx, Scope::FileSystemWrite, &path)
            })?
            .function("checkWorker", |cx: &mut Cx| -> Result<(), Throw> { check(cx, Scope::WorkerThreads, "") })?
            .function("onPublish", |_: &mut Cx, callback: Publish| PUBLISH.set(Some(callback)))?;
        Ok::<_, vela_host::RegistrationError>(())
    })();
    result.expect("vela:node/permission installs");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(granted: &[&str]) -> Paths {
        let mut paths = Paths::default();
        for path in granted {
            paths.grant(path.as_bytes().to_vec());
        }
        paths
    }

    #[test]
    fn paths_resolve_as_nodes() {
        assert_eq!(resolve(b"/a/./b//c/../d/"), b"/a/b/d");
        assert_eq!(resolve(b"/../.."), b"/");
        let here = std::env::current_dir().unwrap();
        assert_eq!(resolve(b""), here.as_os_str().as_encoded_bytes());
        assert_eq!(resolve(b"x"), here.join("x").as_os_str().as_encoded_bytes());
        assert_eq!(with_wildcard(b"/".to_vec()), b"/*");
        assert_eq!(with_wildcard(b"/nowhere at all".to_vec()), b"/nowhere at all");
    }

    #[test]
    fn a_file_is_only_itself() {
        let paths = paths(&["/home/a.js"]);
        assert!(paths.has(b"/home/a.js"));
        assert!(paths.has(b"/home/x/../a.js"));
        for other in ["/home/a.jsx", "/home/a.j", "/home", "/home/a.js/b", "/", "/other", ""] {
            assert!(!paths.has(other.as_bytes()), "{other}");
        }
    }

    #[test]
    fn a_folder_is_all_in_it() {
        let paths = paths(&["/home/me/*"]);
        for inside in ["/home/me", "/home/me/", "/home/me/a", "/home/me/a/b"] {
            assert!(paths.has(inside.as_bytes()), "{inside}");
        }
        for outside in ["/home/mean", "/home", "/home/m", "/home/me/../you"] {
            assert!(!paths.has(outside.as_bytes()), "{outside}");
        }
    }

    #[test]
    fn paths_share_prefixes() {
        let paths = paths(&["/slower", "/slown", "/slow", "/tmp/*", "/tm"]);
        for path in ["/slower", "/slown", "/slow", "/tmp/x", "/tm"] {
            assert!(paths.has(path.as_bytes()), "{path}");
        }
        for path in ["/slo", "/slowe", "/slowness", "/tmpx", "/t"] {
            assert!(!paths.has(path.as_bytes()), "{path}");
        }
    }

    #[test]
    fn a_drop_takes_what_was_granted() {
        let mut paths = paths(&["/a/*", "/a/b", "/c"]);
        paths.drop(b"/c");
        assert!(!paths.has(b"/c") && paths.has(b"/a/x"));
        paths.drop(b"/a/b/c");
        assert!(paths.has(b"/a/b/c"));
        paths.drop(b"");
        assert!(!paths.has(b"/a/x") && !paths.has(b"/a/b"));
    }

    #[test]
    fn a_star_stays() {
        let mut paths = Paths::new(&["*".to_owned()]);
        paths.drop(b"/a");
        assert!(paths.has(b"/a") && paths.has(b""));
        paths.drop(b"");
        assert!(!paths.has(b"/a"));
    }
}
