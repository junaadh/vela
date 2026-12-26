//! Node's `--config-file` (src/node_config_file.cc): a JSON file with options. Those of its
//! `nodeOptions` count as in `NODE_OPTIONS`, unless there is that variable; those of a namespace, such
//! as `test`, as at the start of the command line.

use std::collections::HashSet;

use serde_json::value::RawValue;
use vela_front::members::Members;

use crate::node_args::{self, Kind};

/// What is read when no file is named.
pub const DEFAULT: &str = "node.config.json";
const BARE: [&str; 3] = ["--config-file", "--experimental-config-file", "--experimental-default-config-file"];

/// What a file asks for.
#[derive(Default)]
pub struct Config {
    pub node_options: Vec<String>,
    pub flags: Vec<String>,
}

/// The file that `args` name last, `parser` being the command line's own. The error is Node's text,
/// without the program's name.
fn named(args: &[String], parser: fn() -> clap::Command) -> Result<Option<&str>, String> {
    let flag = |arg: &str| BARE.iter().any(|bare| arg.strip_prefix(bare).is_some_and(|rest| rest.is_empty() || rest.starts_with('=')));
    if !args.iter().any(|arg| flag(arg)) {
        return Ok(None);
    }
    let mut found = None;
    for arg in node_args::options(args, &mut parser()).into_iter().map(|at| args[at].as_str()).filter(|arg| flag(arg)) {
        match arg.split_once('=') {
            None => found = Some(DEFAULT),
            Some((name, _)) if name == BARE[2] => return Err(format!("{name} does not take an argument")),
            Some((name, "")) => return Err(format!("{name}= requires an argument")),
            Some((_, path)) => found = Some(path),
        }
    }
    Ok(found)
}

/// `arg` as `process.execArgv` has it, which names the file.
pub fn spelled(arg: &str) -> String {
    if BARE.contains(&arg) { format!("{}={DEFAULT}", BARE[0]) } else { arg.to_owned() }
}

impl Config {
    /// What the file that `args` name has.
    pub fn read(args: &[String], parser: fn() -> clap::Command) -> Result<Option<Self>, String> {
        let Some(path) = named(args, parser)? else { return Ok(None) };
        let text = match std::fs::read(path) {
            Ok(text) => text,
            Err(error) => {
                // libuv's words.
                let reason = match error.kind() {
                    std::io::ErrorKind::NotFound => "no such file or directory".to_owned(),
                    std::io::ErrorKind::PermissionDenied => "permission denied".to_owned(),
                    std::io::ErrorKind::IsADirectory => "illegal operation on a directory".to_owned(),
                    _ => error.to_string(),
                };
                eprintln!("Cannot read configuration from {path}: {reason}");
                return Err(format!("{path}: not found"));
            }
        };
        let mut config = Self::default();
        if let Err(problem) = config.parse(path, &text) {
            if !problem.is_empty() {
                eprintln!("{problem}");
            }
            return Err(format!("{path}: invalid content"));
        }
        // An option's value may not bring others.
        if node_args::split_node_options(&config.node_options.join(" ")).map_err(str::to_owned)?.len() != config.node_options.len() {
            return Err("The number of NODE_OPTIONS doesn't match the number of flags in the config file".to_owned());
        }
        Ok(Some(config))
    }

    fn parse(&mut self, path: &str, text: &[u8]) -> Result<(), String> {
        let text = std::str::from_utf8(text).map_err(|_| format!("Can't parse {path}"))?;
        let root: &RawValue = serde_json::from_str(text).map_err(|_| format!("Can't parse {path}"))?;
        let Some(fields) = object(root) else { return Err(format!("Root value unexpected not an object for {path}\n")) };
        let configs = fields.0.iter().any(|(name, _)| name == "configs");
        if configs && fields.0.iter().any(|(name, _)| !matches!(name.as_str(), "configs" | "$schema")) {
            return Err(format!("\"configs\" cannot be mixed with other configuration fields for {path}"));
        }
        self.fields(path, &fields, true)
    }

    fn fields(&mut self, path: &str, fields: &Members<'_>, versions: bool) -> Result<(), String> {
        let mut given = HashSet::new();
        let mut namespaces = Vec::new();
        for (name, value) in &fields.0 {
            match name.as_str() {
                "$schema" => {}
                "nodeVersion" => {
                    let version = integer(value).ok_or_else(|| format!("\"nodeVersion\" value unexpected for {path} (should be an integer)"))?;
                    if version != major() {
                        return Err(format!("\"nodeVersion\" {version} does not match current Node.js version {} for {path}", major()));
                    }
                }
                "configs" if !versions => return Err(format!("\"configs\" is not allowed inside a versioned config for {path}")),
                "configs" => {
                    let configs = serde_json::from_str::<Vec<&RawValue>>(value.get())
                        .map_err(|_| format!("\"configs\" value unexpected for {path} (should be an array)"))?;
                    self.versioned(path, &configs)?;
                }
                "testRunner" => return Err("the \"testRunner\" namespace has been removed. Use \"test\" instead.".to_owned()),
                namespace => {
                    let is_namespace = node_args::OPTIONS.iter().any(|option| !option.namespace.is_empty() && option.namespace == namespace);
                    if !is_namespace && namespace != "nodeOptions" {
                        return Err(format!("Unknown namespace {namespace}"));
                    }
                    if is_namespace && !namespaces.contains(&namespace) {
                        namespaces.push(namespace);
                    }
                    let options = object(value).ok_or_else(|| format!("\"{namespace}\" value unexpected for {path} (should be an object)"))?;
                    self.options(namespace, &options, &mut given)?;
                }
            }
        }
        // A namespace's own switch is on unless it says otherwise.
        self.flags.extend(namespaces.iter().filter(|namespace| !given.contains(**namespace)).map(|namespace| format!("--{namespace}")));
        Ok(())
    }

    /// Takes the first of `configs` for this version of Node.
    fn versioned(&mut self, path: &str, configs: &[&RawValue]) -> Result<(), String> {
        for (at, config) in configs.iter().enumerate() {
            let config = object(config).ok_or_else(|| format!("\"configs[{at}]\" value unexpected for {path} (should be an object)"))?;
            let field = |name: &str| {
                let found = config.0.iter().find(|(field, _)| field == name);
                found.map(|(_, value)| *value).ok_or_else(|| format!("\"configs[{at}].{name}\" is required for {path}"))
            };
            let version = integer(field("nodeVersion")?)
                .ok_or_else(|| format!("\"configs[{at}].nodeVersion\" value unexpected for {path} (should be an integer)"))?;
            if version == major() {
                let config = object(field("config")?)
                    .ok_or_else(|| format!("\"configs[{at}].config\" value unexpected for {path} (should be an object)"))?;
                return self.fields(path, &config, false);
            }
        }
        Err(format!("No config found for current Node.js version {} in \"configs\" for {path}", major()))
    }

    fn options<'a>(&mut self, namespace: &str, options: &Members<'_>, given: &mut HashSet<&'a str>) -> Result<(), String> {
        for (name, value) in &options.0 {
            let of = |option: &&node_args::NodeOption| {
                option.name == name && if namespace == "nodeOptions" { option.in_env } else { option.namespace == namespace }
            };
            let Some(option) = node_args::OPTIONS.iter().find(of) else {
                return Err(format!("Unknown or not allowed option {name} for namespace {namespace}"));
            };
            if !given.insert(option.name) {
                return Err(format!("Option --{name} is already defined"));
            }
            let values = shown(option, value)?;
            if namespace == "nodeOptions" { &mut self.node_options } else { &mut self.flags }.extend(values);
        }
        Ok(())
    }
}

/// `option` with `value` as the command line has it.
fn shown(option: &node_args::NodeOption, value: &RawValue) -> Result<Vec<String>, String> {
    let name = option.name;
    let text = |value: &RawValue| serde_json::from_str::<String>(value.get()).ok().map(|value| format!("--{name}={value}"));
    let one = match option.kind {
        Kind::NoOp => return Err(format!("No-op flag --{name} is currently not supported")),
        Kind::V8 => return Err(format!("V8 flag --{name} is currently not supported")),
        Kind::Switch => match value.get() {
            "true" => Some(format!("--{name}")),
            "false" => Some(format!("--no-{name}")),
            _ => None,
        },
        Kind::Text => text(value),
        Kind::Integer => integer(value).map(|value| format!("--{name}={value}")),
        Kind::Unsigned => serde_json::from_str::<u64>(value.get()).ok().map(|value| format!("--{name}={value}")),
        Kind::List => match serde_json::from_str::<Vec<&RawValue>>(value.get()) {
            Ok(values) => return values.into_iter().map(text).collect::<Option<_>>().ok_or_else(|| format!("Invalid value for --{name}")),
            Err(_) => text(value),
        },
    };
    one.map(|one| vec![one]).ok_or_else(|| format!("Invalid value for --{name}"))
}

fn object(value: &RawValue) -> Option<Members<'_>> {
    serde_json::from_str(value.get()).ok()
}

fn integer(value: &RawValue) -> Option<i64> {
    serde_json::from_str(value.get()).ok()
}

/// The version of Node this is.
fn major() -> i64 {
    vela::NODE_VERSION.trim_start_matches('v').split('.').next().and_then(|major| major.parse().ok()).unwrap_or_default()
}
