//! `vela build` without a file: what the package's build.ts says.
//!
//! `vela:build_workspace` says which packages are built, a package's dependencies before it. Each build
//! file runs in a `vela` of its own, where `vela:build` makes a plan of it and `vela:build_run` does
//! it. Each executable is made by a `vela` of its own: a process makes one.

use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::process::Command;
use vela::Error;

/// A package with something to build.
struct Package {
    folder: PathBuf,
}

/// Whether the package of `manifest` names a build file, or a program by its TypeScript in `bin`.
fn builds(manifest: &serde_json::Value) -> bool {
    let source = |main: &serde_json::Value| {
        let extension = main.as_str().and_then(|main| Path::new(main).extension());
        extension.is_some_and(|extension| ["ts", "mts", "cts", "tsx"].iter().any(|known| extension == *known))
    };
    let programs = match manifest.get("bin") {
        Some(serde_json::Value::Object(bin)) => bin.values().any(source),
        Some(bin) => source(bin) && manifest.get("name").is_some(),
        None => false,
    };
    programs || manifest.get("vela").and_then(|vela| vela.get("build")).is_some()
}

impl Package {
    /// Whether the package that `from` is in is that of `folder`: a `package.json` on the way up with
    /// no name and no build file, as one that only says the type of its files, is not one.
    fn holding(from: &Path, folder: &Path) -> bool {
        let nearest = from.ancestors().find(|at| {
            *at == folder
                || std::fs::read(at.join("package.json")).ok().and_then(|text| serde_json::from_slice::<serde_json::Value>(&text).ok()).is_some_and(
                    |manifest| manifest.get("name").is_some() || builds(&manifest),
                )
        });
        nearest == Some(folder)
    }

    /// The nearest around `from` whose `package.json` says `"vela": { "build": "./build.ts" }`, or has a
    /// `bin` of TypeScript.
    fn around(from: &Path) -> Result<Option<Self>, Error> {
        for folder in from.ancestors() {
            let manifest = folder.join("package.json");
            let Ok(text) = std::fs::read(&manifest) else { continue };
            let value: serde_json::Value = serde_json::from_slice(&text).map_err(|error| format!("{}: {error}", manifest.display()))?;
            // What it says is checked with the rest.
            if builds(&value) {
                return Ok(Some(Self { folder: folder.to_owned() }));
            }
        }
        Ok(None)
    }
}

/// What the command line asks of the build files.
pub struct Asked<'a> {
    pub names: &'a [String],
    pub steps: &'a [String],
    pub set: &'a [String],
    pub packages: &'a [String],
    pub release: bool,
    pub prepare: bool,
}

/// `Answer` of `vela:build_workspace`.
#[derive(Deserialize)]
struct Found {
    problems: Vec<String>,
    several: bool,
    workspace: serde_json::Value,
    packages: Vec<Member>,
}

/// A package to build, after those it depends on.
#[derive(Deserialize)]
struct Member {
    name: String,
    folder: PathBuf,
    build: PathBuf,
    asked: bool,
    depended: bool,
    dependencies: Vec<Dependency>,
}

#[derive(Deserialize)]
struct Dependency {
    name: String,
    index: usize,
}

/// `Outcome` of `vela:build_run`.
#[derive(Deserialize)]
struct Outcome {
    problems: Vec<String>,
    code: i32,
    steps: Vec<String>,
    /// The libraries without a runtime made so far: the main file, and what is read in place of it.
    #[serde(rename = "standIns")]
    stand_ins: Vec<(PathBuf, PathBuf)>,
}

/// The folders being built, which a `vela build` started by one of their steps must not build again.
const BUILDING: &str = "VELA_BUILDING";

/// Runs `code` in a `vela` of its own, in `folder`: how it ended, if it did not end well.
fn evaluate(code: &str, folder: &Path, variables: &[(&str, &std::ffi::OsStr)]) -> Result<Option<i32>, Error> {
    let mut command = Command::new(std::env::current_exe()?);
    command.args(["--input-type=module", "-e", code]).current_dir(folder).envs(variables.iter().copied());
    let status = command.status()?;
    // It said why.
    Ok((!status.success()).then(|| status.code().unwrap_or(1)))
}

/// Waits until no other `vela build` is at work in `root`, the workspace or the package: they
/// would write over each other's `.vela`, and an executable would get the options of another. It
/// lasts as long as what is returned. A build that a step of one starts is part of that one's turn.
fn turn(root: &Path, building: &[PathBuf]) -> Option<std::fs::File> {
    if building.iter().any(|folder| folder.starts_with(root)) {
        return None;
    }
    // The folder itself is locked, so that nothing is left in it. Where that cannot be, none waits.
    let folder = std::fs::File::open(root).ok()?;
    if let Err(std::fs::TryLockError::WouldBlock) = folder.try_lock() {
        eprintln!("waiting for another `vela build` in {}", root.display());
        folder.lock().ok()?;
    }
    Some(folder)
}

/// Does what is asked of the build files around the working directory.
pub fn packages(asked: &Asked) -> Result<i32, Error> {
    let current = std::env::current_dir()?;
    let here = Package::around(&current)?;
    let workspace = vela_front::target::workspace_root(&current);
    // At the root of a workspace, and not in a package of it, all of them are built.
    let all = asked.packages.is_empty() && workspace.as_deref().is_some_and(|root| Package::holding(&current, root));
    if here.is_none() && !all && (asked.packages.is_empty() || workspace.is_none()) {
        let what = match asked.names.first() {
            Some(name) => format!("no file {name}, and no package.json here names a build file"),
            None => "no package.json here names a build file (`\"vela\": { \"build\": \"./build.ts\" }`), or a program in TypeScript (`\"bin\": \"./src/main.ts\"`)".to_owned(),
        };
        return Err(format!("{what}. `vela build app.ts` makes an executable of a file, and `vela run build` runs a build script").into());
    }
    let temporary = tempfile::Builder::new().prefix("vela-build-").tempdir()?;
    let answer = temporary.path().join("packages.json");
    let request = serde_json::json!({
        "answer": answer,
        "workspace": workspace,
        "here": here.as_ref().map(|here| &here.folder),
        "packages": asked.packages,
        "all": all,
        "names": asked.names,
        "steps": asked.steps,
        "set": asked.set,
        "release": asked.release,
        "prepare": asked.prepare,
    });
    // JSON is JavaScript.
    let code = format!("import {{ main }} from 'vela:build_workspace'; await main({request});");
    if let Some(code) = evaluate(&code, &current, &[])? {
        return Ok(code);
    }
    let found = std::fs::read(&answer).map_err(|_| "a build file ended the process before it was read")?;
    let found: Found = serde_json::from_slice(&found)?;
    if !found.problems.is_empty() {
        return Err(found.problems.join("\n").into());
    }

    let building: Vec<PathBuf> = std::env::var_os(BUILDING).map(|folders| std::env::split_paths(&folders).collect()).unwrap_or_default();
    if let Some(member) = found.packages.iter().find(|member| building.contains(&member.folder)) {
        return Err(format!("{} is being built: a step of it runs `vela build`, which would build it again, without end", member.name).into());
    }

    let root = workspace.as_deref().and_then(|root| root.canonicalize().ok());
    let _turn = root.as_deref().or(found.packages.last().map(|member| member.folder.as_path())).and_then(|root| turn(root, &building));
    // The folders with the `node` of each package's PATH, which live as long as it can be asked for a step.
    let mut shims = Vec::new();
    let mut steps: Vec<Vec<String>> = Vec::new();
    let mut stand_ins = Vec::new();
    let file = |index: usize| temporary.path().join(format!("request-{index}.json"));
    for (index, member) in found.packages.iter().enumerate() {
        let (shim, path) = super::package::search_path(&member.folder)?;
        shims.push(shim);
        let answer = temporary.path().join(format!("outcome-{index}.json"));
        // What is asked for is for the packages that are asked for, and not for their dependencies.
        let ours = |values: &[String]| if member.asked { values.to_vec() } else { Vec::new() };
        let dependencies: Vec<_> = member
            .dependencies
            .iter()
            .map(|dependency| serde_json::json!({ "name": dependency.name, "steps": steps[dependency.index], "request": file(dependency.index) }))
            .collect();
        let request = serde_json::json!({
            "file": member.build,
            "folder": member.folder,
            "answer": answer,
            "release": asked.release,
            "set": ours(asked.set),
            "names": ours(asked.names),
            "steps": ours(asked.steps),
            "prepare": asked.prepare,
            "dependency": !member.asked,
            "several": found.several,
            "depended": member.depended,
            "workspace": found.workspace,
            "dependencies": dependencies,
            "types": vela_node::TYPES,
            "version": env!("CARGO_PKG_VERSION"),
            "path": path.to_string_lossy(),
            "standIns": stand_ins,
        });
        std::fs::write(file(index), serde_json::to_vec(&request)?)?;
        let code = format!("import {{ main }} from 'vela:build_run'; await main({});", serde_json::json!(file(index)));
        let folders = std::env::join_paths(building.iter().chain([&member.folder]))?;
        // The files the build file loads are part of what its functions are.
        let variables = [("WATCH_REPORT_DEPENDENCIES", "1".as_ref()), (BUILDING, folders.as_os_str())];
        if let Some(code) = evaluate(&code, &member.folder, &variables)? {
            return Ok(code);
        }
        let from = root.as_deref().unwrap_or(&member.folder);
        let name = member.build.strip_prefix(from).unwrap_or(&member.build).display();
        let outcome = std::fs::read(&answer).map_err(|_| format!("{name} ended the process before it was read"))?;
        let outcome: Outcome = serde_json::from_slice(&outcome)?;
        if !outcome.problems.is_empty() {
            let said = outcome.problems.iter().map(|problem| format!("{name}: {problem}")).collect::<Vec<_>>().join("\n");
            return Err(said.into());
        }
        if outcome.code != 0 {
            return Ok(outcome.code);
        }
        steps.push(outcome.steps);
        stand_ins = outcome.stand_ins;
    }
    Ok(0)
}
