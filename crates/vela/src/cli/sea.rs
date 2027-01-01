//! Single executable applications: how one starts, and Node's `--build-sea`, which makes one from a
//! configuration file (src/node_sea.cc and src/node_sea_bin.cc; the messages are Node's).

mod archive;
pub mod program;

use serde_json::Value;
use std::io;
use std::path::{Path, PathBuf};
use vela_sys::embedded::application::File;
use vela_sys::embedded::{self, Application, Extension, Kind, ROOT, Tree, container, tree};

/// The application this executable is, with its files mounted; for `main`, before all else.
pub fn started() -> Result<Option<&'static Application<'static>>, &'static str> {
    let found = embedded::application()?;
    if let Some(application) = found.filter(|application| application.mounts) {
        embedded::mount(Tree::new(application.files.iter().copied()));
    }
    Ok(found)
}

/// Whether this process is to run the command line it was given and not the program in it.
pub fn is_vela(application: &Application) -> bool {
    application.kind == Kind::Program && std::env::var_os(embedded::BE_VELA).is_some_and(|value| value == "1")
}

/// Whether Vela's library runs its main script: it is no file.
pub fn embeds(application: &Application) -> bool {
    application.kind != Kind::Program && !application.mounts
}

/// The command line of `application`, as if `vela` was given it: its options, the main file, and
/// what the user gave. The error is Node's text.
pub fn arguments(application: &Application, given: Vec<String>, split: impl Fn(&str) -> Result<Vec<String>, String>) -> Result<Vec<String>, String> {
    let mut args: Vec<String> = application.options.iter().map(|option| option.to_string()).collect();
    let mut rest = Vec::with_capacity(given.len());
    for arg in given {
        match arg.strip_prefix("--node-options=").filter(|_| application.extension == Extension::Cli) {
            Some(options) => args.extend(split(options)?),
            None => rest.push(arg),
        }
    }
    args.push(if embeds(application) { "--".into() } else { main_file(application) });
    args.extend(rest);
    Ok(args)
}

/// Where the main file is.
fn main_file(application: &Application) -> String {
    let name = match application.kind {
        Kind::Program => application.main,
        _ => base_name(application.main),
    };
    Path::new(ROOT).join(name).display().to_string()
}

fn base_name(path: &str) -> &str {
    path.trim_end_matches('/').rsplit(['/', std::path::MAIN_SEPARATOR]).next().unwrap_or(path)
}

/// Node's configuration of an application.
#[derive(Default)]
struct Config {
    main: String,
    output: String,
    executable: Option<PathBuf>,
    is_module: bool,
    quiet: bool,
    snapshot: bool,
    code_cache: bool,
    mounts: bool,
    archive: Option<String>,
    assets: Vec<(String, String)>,
    options: Vec<String>,
    extension: Extension,
}

fn strings(value: &Value) -> Option<Vec<String>> {
    value.as_array()?.iter().map(|item| item.as_str().map(str::to_owned)).collect()
}

impl Config {
    fn read(path: &str) -> Result<Self, String> {
        let text = std::fs::read(path).map_err(|error| format!("Cannot read single executable configuration from {path}: {}", vela_node::uv_message(&error)))?;
        let json: Value = serde_json::from_slice(&text).map_err(|error| format!("Cannot parse JSON from {path}: {error}"))?;
        let Value::Object(fields) = json else {
            return Err(format!("Cannot parse JSON from {path}: The JSON element does not have the requested type."));
        };
        let mut config = Self::default();
        for (key, value) in &fields {
            let wrong = |what: &str| format!("\"{key}\" field of {path} is not {what}");
            let filled = || value.as_str().filter(|text| !text.is_empty()).map(str::to_owned).ok_or_else(|| wrong("a non-empty string"));
            let switch = || value.as_bool().ok_or_else(|| wrong("a Boolean"));
            let text = || value.as_str().ok_or_else(|| wrong("a string"));
            match key.as_str() {
                "main" => config.main = filled()?,
                "output" => config.output = filled()?,
                "executable" => config.executable = Some(filled()?.into()),
                "disableExperimentalSEAWarning" => config.quiet = switch()?,
                "useSnapshot" => config.snapshot = switch()?,
                "useCodeCache" => config.code_cache = switch()?,
                "useVfs" => config.mounts = switch()?,
                "vfsArchive" => config.archive = Some(text()?.into()),
                "assets" => {
                    let assets = value.as_object().and_then(|assets| assets.iter().map(|(key, path)| Some((key.clone(), path.as_str()?.to_owned()))).collect());
                    config.assets = assets.ok_or_else(|| wrong("a map of strings"))?;
                }
                "execArgv" => config.options = strings(value).ok_or_else(|| wrong("an array of strings"))?,
                "execArgvExtension" => {
                    config.extension = match text()? {
                        "none" => Extension::None,
                        "env" => Extension::Env,
                        "cli" => Extension::Cli,
                        _ => return Err(format!("\"{key}\" field of {path} must be one of \"none\", \"env\", or \"cli\"")),
                    }
                }
                "mainFormat" => {
                    config.is_module = match text()? {
                        "commonjs" => false,
                        "module" => true,
                        _ => return Err(format!("\"{key}\" field of {path} must be one of \"commonjs\" or \"module\"")),
                    }
                }
                _ => {}
            }
        }
        config.check(path)?;
        Ok(config)
    }

    /// What does not go together.
    fn check(&self, path: &str) -> Result<(), String> {
        if self.snapshot && self.code_cache {
            eprintln!("\"useCodeCache\" is redundant when \"useSnapshot\" is true");
        }
        if self.is_module && self.snapshot {
            return Err("\"mainFormat\": \"module\" is not supported when \"useSnapshot\" is true".into());
        }
        for (used, name) in [(self.snapshot, "useSnapshot"), (self.code_cache, "useCodeCache")] {
            if self.mounts && used {
                return Err(format!("\"useVfs\" is not supported when \"{name}\" is true"));
            }
        }
        if let Some(archive) = &self.archive {
            if !self.mounts {
                return Err("\"vfsArchive\" requires \"useVfs\" to be true".into());
            }
            if !self.assets.is_empty() {
                return Err("\"vfsArchive\" cannot be used together with \"assets\"".into());
            }
            if archive.is_empty() {
                return Err(format!("\"vfsArchive\" field of {path} is not a non-empty string"));
            }
        }
        for (value, name) in [(&self.main, "main"), (&self.output, "output")] {
            if value.is_empty() {
                return Err(format!("\"{name}\" field of {path} is not a non-empty string"));
            }
        }
        // Vela's own, and not Node's: it starts from no snapshot of a heap.
        if self.snapshot {
            return Err("\"useSnapshot\" is not supported by Vela".into());
        }
        Ok(())
    }
}

/// Node's `--build-sea=path`.
pub fn build(path: &str) -> i32 {
    match Config::read(path).and_then(|config| write_node(&config)) {
        Ok(executable) => {
            println!("Generated single executable {} + {path} -> {}", executable.0.display(), executable.1);
            0
        }
        Err(message) => {
            eprintln!("{message}");
            1
        }
    }
}

fn write_node(config: &Config) -> Result<(PathBuf, String), String> {
    let executable = match &config.executable {
        Some(path) => path.clone(),
        None => this_executable()?,
    };
    let base = Base::read(&executable)?;
    let read = |path: &str| std::fs::read(path).map_err(|error| vela_node::uv_message(&error));
    let main = read(&config.main).map_err(|error| format!("Cannot read main script {}:{error}", config.main))?;
    if config.code_cache {
        // It has to parse for that, as in Node.
        let extension = if config.is_module { "mjs" } else { "cjs" };
        let name = Path::new(&config.main).with_extension(extension);
        vela_front::check_syntax(&name, String::from_utf8_lossy(&main).into_owned()).map_err(|error| format!("{error}\nCannot generate V8 code cache"))?;
    }
    let mut assets = Vec::with_capacity(config.assets.len());
    for (key, path) in &config.assets {
        assets.push((key.as_str(), read(path).map_err(|error| format!("Cannot read asset {path}: {error}"))?));
    }
    // Node reads the archive each time the application starts.
    let archived = match &config.archive {
        None => Vec::new(),
        Some(path) => {
            let archive = read(path).map_err(|error| format!("Cannot read vfsArchive {path}: {error}"))?;
            if !archive.starts_with(b"PK") {
                return Err(format!("vfsArchive {path} is not a ZIP archive"));
            }
            archive::files(&archive).map_err(|problem| format!("Cannot read vfsArchive {path}: {problem}"))?
        }
    };
    let contents = || assets.iter().map(|(key, content)| (*key, content)).chain(archived.iter().map(|(name, content)| (name.as_str(), content)));
    // In its files the main script is at the root, whatever an asset there is called.
    let paths: Vec<String> = contents().map(|(name, _)| tree::clean(name)).collect();
    let mut files = Vec::new();
    if config.mounts {
        files.push((base_name(&config.main), File::Content(&*main)));
        files.extend(paths.iter().zip(contents()).filter(|(path, _)| !path.is_empty()).map(|(path, (_, content))| (path.as_str(), File::Content(content))));
    }
    let application = Application {
        kind: if config.is_module { Kind::Module } else { Kind::Script },
        extension: config.extension,
        quiet: config.quiet,
        mounts: config.mounts,
        only: false,
        main: &config.main,
        source: &main,
        options: config.options.iter().map(String::as_str).collect(),
        assets: assets.iter().map(|(key, content)| (*key, &**content)).collect(),
        files,
        code: &[],
        native: &[],
        wasm: Vec::new(),
    };
    base.write(&application, Path::new(&config.output))?;
    Ok((executable, config.output.clone()))
}

fn this_executable() -> Result<PathBuf, String> {
    std::env::current_exe().map_err(|error| format!("Error: Couldn't find this executable: {error}"))
}

/// The `vela` that an application is put into.
struct Base {
    bytes: Vec<u8>,
    permissions: std::fs::Permissions,
}

impl Base {
    fn read(path: &Path) -> Result<Self, String> {
        let failed = |what: &str, error: &io::Error| format!("Error: Couldn't {what} executable {}: {}", path.display(), vela_node::uv_message(error));
        let permissions = path.metadata().map_err(|error| failed("stat", &error))?.permissions();
        let bytes = std::fs::read(path).map_err(|error| failed("read", &error))?;
        Ok(Self { bytes, permissions })
    }

    /// Writes the application to `output`. A program that is running from there goes on: its file is
    /// replaced, not written to.
    fn write(self, application: &Application, output: &Path) -> Result<(), String> {
        let name = output.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        let bytes = container::attach(self.bytes, &application.bytes(), &name, vela_node::sha256).map_err(|error| format!("Error: {error}"))?;
        let failed = |error: io::Error| format!("Error: Couldn't write output executable: {}: {}", output.display(), vela_node::uv_message(&error));
        let mut part = output.as_os_str().to_owned();
        part.push(format!(".{}.part", std::process::id()));
        let written = std::fs::write(&part, bytes)
            .and_then(|()| std::fs::set_permissions(&part, self.permissions))
            .and_then(|()| std::fs::rename(&part, output));
        written.map_err(|error| {
            let _ = std::fs::remove_file(&part);
            failed(error)
        })
    }
}
