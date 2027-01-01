//! Local package scripts and installed executables. No registry or install fallback.
use std::env;
use std::ffi::OsString;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use vela::Error;

fn bare(name: &str) -> bool {
    matches!(Path::new(name).components().next(), Some(Component::Normal(part)) if part == name)
}

fn bins(root: &Path) -> impl Iterator<Item = PathBuf> + '_ {
    root.ancestors().map(|dir| dir.join("node_modules/.bin"))
}

/// The PATH of what runs in the package at `root`, and the folder in it that must live as long.
///
/// A private PATH entry handles both explicit 'node' and #!/usr/bin/env node,
/// including nested commands. Never change the parent environment or node_modules.
pub fn search_path(root: &Path) -> Result<(tempfile::TempDir, OsString), Error> {
    let shim = tempfile::Builder::new().prefix("vela-").tempdir()?;
    let runtime = env::current_exe()?;
    #[cfg(unix)]
    std::os::unix::fs::symlink(&runtime, shim.path().join("node"))?;
    #[cfg(windows)]
    fs::copy(&runtime, shim.path().join("node.exe"))?;
    let inherited = env::var_os("PATH").unwrap_or_default();
    let paths = std::iter::once(shim.path().to_owned())
        .chain(bins(root))
        .chain(runtime.parent().map(Path::to_owned))
        .chain(env::split_paths(&inherited));
    let paths = env::join_paths(paths)?;
    Ok((shim, paths))
}

fn launch(mut command: Command, root: &Path) -> Result<i32, Error> {
    let (_shim, paths) = search_path(root)?;
    let status = command.env("PATH", paths).status()?;
    #[cfg(unix)]
    if let Some(signal) = std::os::unix::process::ExitStatusExt::signal(&status) {
        return Ok(128 + signal);
    }
    Ok(status.code().unwrap_or(1))
}

pub fn binary(name: &str, args: &[String]) -> Result<i32, Error> {
    if !bare(name) {
        return Err(format!("expected a local binary name, got '{name}'").into());
    }
    let cwd = env::current_dir()?;
    let bin = bins(&cwd)
        .map(|dir| dir.join(name))
        .find(|path| path.is_file())
        .ok_or_else(|| format!("'{name}' is not installed in node_modules/.bin"))?;
    let target = bin.canonicalize()?;
    let mut command = match target.extension().and_then(|s| s.to_str()) {
        Some("js" | "cjs" | "mjs" | "ts" | "mts" | "cts" | "jsx" | "tsx") => {
            let mut cmd = Command::new(env::current_exe()?);
            cmd.arg(target);
            cmd
        }
        _ => Command::new(bin),
    };
    command.args(args);
    launch(command, &cwd)
}

// Return None to leave file invocation and its compiler options to the CLI.
pub fn script(name: &str, args: &[String], explicit: bool) -> Result<Option<i32>, Error> {
    if name.starts_with('-') || !bare(name) || Path::new(name).is_file() {
        return Ok(None);
    }
    let cwd = env::current_dir()?;
    let Some(root) = cwd
        .ancestors()
        .find(|dir| dir.join("package.json").is_file())
    else {
        return Ok(None);
    };
    let file = root.join("package.json");
    let package: serde_json::Value = serde_json::from_slice(&fs::read(&file)?)
        .map_err(|err| format!("{}: {err}", file.display()))?;
    let Some(script) = package["scripts"][name].as_str() else {
        if explicit && Path::new(name).extension().is_none() && !Path::new(name).exists() {
            return Err(format!("missing script '{name}' in {}", file.display()).into());
        }
        return Ok(None);
    };
    let args = if args.first().is_some_and(|s| s == "--") {
        &args[1..]
    } else {
        args
    };
    let mut command = Command::new("/bin/sh");
    // Keep user arguments out of shell source, even with whitespace or metacharacters.
    let source = if args.is_empty() {
        script.to_owned()
    } else {
        format!(r#"{script} "$@""#)
    };
    command
        .current_dir(root)
        .env("INIT_CWD", &cwd)
        .env("npm_package_json", file)
        .env("npm_lifecycle_event", name)
        .env("npm_lifecycle_script", script)
        .arg("-c")
        .arg(source)
        .arg(name)
        .args(args);
    launch(command, root).map(Some)
}
