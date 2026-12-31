//! `vela build` without a file: what the package's build.ts says.
//!
//! The build file runs in a `vela` of its own, where `vela:build` makes a plan of it, and so does each
//! executable: a process makes one.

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

/// `Plan` of `vela:build`.
#[derive(Deserialize)]
struct Plan {
    problems: Vec<String>,
    options: Option<String>,
    executables: Vec<Executable>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Executable {
    main: String,
    output: String,
    include: Vec<String>,
    conditions: Vec<String>,
    node_options: Option<String>,
    native: bool,
}

/// Builds the executables of `names`, or all, of the package around the working directory.
pub fn package(names: &[String], release: bool, set: &[String]) -> Result<i32, Error> {
    let Some(package) = Package::around(&std::env::current_dir()?)? else {
        let what = match names.first() {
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
    let answer = folder.path().join("plan.json");
    let asked = serde_json::json!({
        "release": release,
        "set": set,
        "names": names,
    });
    // JSON is JavaScript.
    let code = format!(
        "import {{ writeFileSync }} from 'node:fs';
import {{ pathToFileURL }} from 'node:url';
import {{ plan }} from 'vela:build';
const file = await import(pathToFileURL({}).href);
const target = {{ os: process.platform, arch: process.arch }};
writeFileSync({}, JSON.stringify(await plan(file.default, {{ ...{asked}, target }})));",
        serde_json::json!(package.build),
        serde_json::json!(answer),
    );
    let status = Command::new(&vela).args(["--input-type=module", "-e", &code]).current_dir(&package.folder).status()?;
    if !status.success() {
        // It said why.
        return Ok(status.code().unwrap_or(1));
    }
    let name = package.build.strip_prefix(&package.folder).unwrap_or(&package.build).display();
    let answer = std::fs::read(&answer).map_err(|_| format!("{name} ended the process before it was read"))?;
    let plan: Plan = serde_json::from_slice(&answer)?;
    if !plan.problems.is_empty() {
        return Err(plan.problems.iter().map(|problem| format!("{name}: {problem}")).collect::<Vec<_>>().join("\n").into());
    }
    if let Some(options) = &plan.options {
        generated(&package.folder, "options.ts", options)?;
    }
    for executable in &plan.executables {
        let output = package.folder.join(&executable.output);
        if let Some(parent) = output.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut command = Command::new(&vela);
        command.current_dir(&package.folder).arg("build").arg("--output").arg(&executable.output);
        for path in &executable.include {
            command.arg(format!("--include={path}"));
        }
        for condition in &executable.conditions {
            command.arg(format!("--conditions={condition}"));
        }
        if let Some(options) = &executable.node_options {
            command.arg(format!("--node-options={options}"));
        }
        if executable.native {
            command.arg("--native");
        }
        // Not a name of an executable, whatever is there.
        let status = command.arg("--").arg(Path::new(".").join(&executable.main)).status()?;
        if !status.success() {
            return Ok(status.code().unwrap_or(1));
        }
    }
    Ok(0)
}

/// Writes a module that the build makes, in a folder git does not see. One that is as it was stays, so
/// that nothing which watches it runs again.
fn generated(package: &Path, name: &str, text: &str) -> std::io::Result<()> {
    let own = package.join(".vela");
    let folder = own.join("gen");
    std::fs::create_dir_all(&folder)?;
    let ignore = own.join(".gitignore");
    if !ignore.exists() {
        std::fs::write(ignore, "*\n")?;
    }
    let path = folder.join(name);
    if std::fs::read(&path).is_ok_and(|there| there == text.as_bytes()) {
        return Ok(());
    }
    std::fs::write(path, text)
}
