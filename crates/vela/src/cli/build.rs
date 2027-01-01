//! `vela build` without a file: what the package's build.ts says.
//!
//! The build file runs in a `vela` of its own, where `vela:build` makes a plan of it and
//! `vela:build_run` does it. Each executable is made by a `vela` of its own: a process makes one.

use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::process::Command;
use vela::Error;

/// A package that names a build file.
struct Package {
    folder: PathBuf,
    build: PathBuf,
}

impl Package {
    /// The nearest around `from` whose `package.json` says `"vela": { "build": "./build.ts" }`.
    fn around(from: &Path) -> Result<Option<Self>, Error> {
        for folder in from.ancestors() {
            let manifest = folder.join("package.json");
            let Ok(text) = std::fs::read(&manifest) else { continue };
            let value: serde_json::Value = serde_json::from_slice(&text).map_err(|error| format!("{}: {error}", manifest.display()))?;
            match value.get("vela").and_then(|vela| vela.get("build")) {
                None => {}
                Some(serde_json::Value::String(build)) => return Ok(Some(Self { folder: folder.to_owned(), build: folder.join(build) })),
                Some(_) => return Err(format!("{}: vela.build is not the path of a build file", manifest.display()).into()),
            }
        }
        Ok(None)
    }
}

/// What the command line asks of the build file.
pub struct Asked<'a> {
    pub names: &'a [String],
    pub steps: &'a [String],
    pub set: &'a [String],
    pub release: bool,
    pub prepare: bool,
}

/// `Outcome` of `vela:build_run`.
#[derive(Deserialize)]
struct Outcome {
    problems: Vec<String>,
    code: i32,
}

/// Does what is asked of the build file of the package around the working directory.
pub fn package(asked: &Asked) -> Result<i32, Error> {
    let Some(package) = Package::around(&std::env::current_dir()?)? else {
        let what = match asked.names.first() {
            Some(name) => format!("no file {name}, and no package.json here names a build file"),
            None => "no package.json here names a build file (`\"vela\": { \"build\": \"./build.ts\" }`)".to_owned(),
        };
        return Err(format!("{what}. `vela build app.ts` makes an executable of a file, and `vela run build` runs a build script").into());
    };
    if !package.build.is_file() {
        return Err(format!("no file {}, which package.json names as vela.build", package.build.display()).into());
    }
    let vela = std::env::current_exe()?;
    let folder = tempfile::Builder::new().prefix("vela-build-").tempdir()?;
    let answer = folder.path().join("outcome.json");
    let (_shim, path) = super::package::search_path(&package.folder)?;
    let request = serde_json::json!({
        "file": package.build,
        "release": asked.release,
        "set": asked.set,
        "names": asked.names,
        "steps": asked.steps,
        "prepare": asked.prepare,
        "version": env!("CARGO_PKG_VERSION"),
        "path": path.to_string_lossy(),
    });
    // JSON is JavaScript. The build file, its steps and the executables are all done there.
    let code = format!(
        "import {{ writeFileSync }} from 'node:fs';
import {{ pathToFileURL }} from 'node:url';
import {{ run }} from 'vela:build_run';
const file = await import(pathToFileURL({}).href);
const target = {{ os: process.platform, arch: process.arch }};
writeFileSync({}, JSON.stringify(await run(file.default, {{ ...{request}, target }})));",
        serde_json::json!(package.build),
        serde_json::json!(answer),
    );
    // The files the build file loads are part of what its functions are.
    let status = Command::new(&vela)
        .args(["--input-type=module", "-e", &code])
        .current_dir(&package.folder)
        .env("WATCH_REPORT_DEPENDENCIES", "1")
        .status()?;
    if !status.success() {
        // It said why.
        return Ok(status.code().unwrap_or(1));
    }
    let name = package.build.strip_prefix(&package.folder).unwrap_or(&package.build).display();
    let answer = std::fs::read(&answer).map_err(|_| format!("{name} ended the process before it was read"))?;
    let outcome: Outcome = serde_json::from_slice(&answer)?;
    if !outcome.problems.is_empty() {
        let said = outcome.problems.iter().map(|problem| format!("{name}: {problem}")).collect::<Vec<_>>().join("\n");
        return Err(said.into());
    }
    Ok(outcome.code)
}
