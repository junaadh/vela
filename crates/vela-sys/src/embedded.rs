//! The application inside this executable, if it is one: what `vela compile` and Node's
//! `--build-sea` put into a copy of `vela` ([container::attach]), and its files, which are read
//! where the system mapped them.

pub mod application;
pub mod container;
pub mod tree;

pub use application::{Application, Extension, Kind};
pub use tree::{Entry, Tree};

use std::path::Path;
use std::sync::OnceLock;

/// The folder all of an application's files are in. It is Node's for its first virtual file
/// system: `/dev/null` is no folder, so no file of the system can have such a path.
#[cfg(not(windows))]
pub const ROOT: &str = "/dev/null/vfs/0";
#[cfg(windows)]
pub const ROOT: &str = r"\\.\NUL\vfs\0";

/// The variable by which a compiled program is started as `vela` instead, with the arguments of
/// that: `fork` sets it. Its files are there all the same.
pub const BE_VELA: &str = "VELA_BE_VELA";

/// The application this executable is. A damaged one is an error: it cannot run as `vela`.
pub fn application() -> Result<Option<&'static Application<'static>>, &'static str> {
    static APPLICATION: OnceLock<Result<Option<Application<'static>>, &'static str>> = OnceLock::new();
    match APPLICATION.get_or_init(|| container::payload().map(Application::read).transpose()) {
        Ok(found) => Ok(found.as_ref()),
        Err(problem) => Err(problem),
    }
}

/// The files under [ROOT]. One set for the process: its threads load the same modules.
static MOUNTED: OnceLock<Tree> = OnceLock::new();

/// From now on the files of `tree` are under [ROOT]. The first tree stays.
pub fn mount(tree: Tree) {
    let _ = MOUNTED.set(tree);
}

pub fn mounted() -> Option<&'static Tree> {
    MOUNTED.get()
}

/// The mounted tree and the path in it, when `path` is under [ROOT].
pub fn inside(path: &Path) -> Option<(&'static Tree, &Path)> {
    let tree = mounted()?;
    Some((tree, path.strip_prefix(ROOT).ok()?))
}
