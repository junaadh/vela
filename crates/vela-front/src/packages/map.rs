//! `--experimental-package-map`: a file that says which packages there are, where each is, and
//! which each may import, instead of `node_modules` (Node's internal/modules/package_map.js).

use rustc_hash::FxHashMap as HashMap;
use std::path::{Path, PathBuf};

use super::{Json, Naming, Problem};
use crate::modules;

struct Package {
    path: PathBuf,
    /// The key of each package it may import, by the name it does.
    dependencies: HashMap<String, String>,
}

pub(crate) struct PackageMap {
    config: PathBuf,
    packages: HashMap<String, Package>,
    /// The key of the package in each directory.
    keys: HashMap<PathBuf, String>,
}

/// Why the map could not be read: the `cause` of the error.
#[derive(Clone, Debug)]
pub enum Cause {
    /// The file could not be: why, as the system says it.
    Read(PathBuf, String),
    /// It is not JSON.
    Json(PathBuf),
    /// Not a URL, relative to that one.
    Url(String, String),
    /// Not the URL of a file.
    FileUrl(String),
}

impl Cause {
    /// The error's message, where the library does not make it.
    pub fn text(&self) -> String {
        match self {
            Self::Read(path, why) => format!("{why}, open '{}'", path.display()),
            Self::Json(path) => format!("{} is not valid JSON", path.display()),
            Self::Url(..) => "Invalid URL".into(),
            Self::FileUrl(_) => "File URL path must not include encoded / characters".into(),
        }
    }

    pub fn class(&self) -> &'static str {
        match self {
            Self::Read(..) => "Error",
            Self::Json(_) => "SyntaxError",
            Self::Url(..) | Self::FileUrl(_) => "TypeError",
        }
    }

    /// For the library, which makes the error by doing it again: what, and with what.
    pub(crate) fn parts(self) -> [String; 3] {
        let shown = |path: PathBuf| path.display().to_string();
        match self {
            Self::Read(path, _) => ["read".into(), shown(path), String::new()],
            Self::Json(path) => ["json".into(), shown(path), String::new()],
            Self::Url(url, base) => ["url".into(), url, base],
            Self::FileUrl(url) => ["path".into(), url, String::new()],
        }
    }
}

fn read_problem(error: &std::io::Error) -> String {
    match error.kind() {
        std::io::ErrorKind::NotFound => "ENOENT: no such file or directory".into(),
        std::io::ErrorKind::PermissionDenied => "EACCES: permission denied".into(),
        _ => error.to_string(),
    }
}

fn invalid(config: &Path, reason: &str, cause: Option<Cause>) -> Problem {
    let message = format!("Invalid package-map.json at \"{}\": {reason}", config.display());
    Problem { help: cause.as_ref().map(Cause::text), cause, naming: Naming::Never, ..Problem::new(crate::INVALID_PACKAGE_MAP, message) }
}

impl PackageMap {
    pub(super) fn empty(given: &Path) -> Self {
        Self { config: given.into(), packages: HashMap::default(), keys: HashMap::default() }
    }

    /// The map in the file `given`, a path from the working directory.
    pub(super) fn load(given: &Path) -> Result<Self, Problem> {
        let config = super::absolute(given).unwrap_or_else(|_| given.into());
        let text = std::fs::read_to_string(&config)
            .map_err(|error| invalid(&config, "failed to read", Some(Cause::Read(config.clone(), read_problem(&error)))))?;
        // What it names is compared with the paths of modules, which have no symbolic links.
        let config = config.canonicalize().unwrap_or(config);
        let json = modules::json_value(&text)
            .and_then(|expr| Json::from_expr(&expr))
            .ok_or_else(|| invalid(&config, "invalid JSON", Some(Cause::Json(config.clone()))))?;
        Self::parse(config, &json)
    }

    fn parse(config: PathBuf, json: &Json) -> Result<Self, Problem> {
        let mut map = Self { packages: HashMap::default(), keys: HashMap::default(), config };
        let bad = |reason: String, cause| Err(invalid(&map.config, &reason, cause));
        let Some(Json::Obj(packages)) = json.get("packages") else {
            return bad("missing \"packages\" object".into(), None);
        };
        let base = modules::url_of(map.config.clone());
        for (key, entry) in packages {
            let given = match entry.get("url") {
                Some(Json::Str(given)) if given.is_empty() => return bad(format!("package \"{key}\" has an empty \"url\" field"), None),
                Some(Json::Str(given)) => given,
                None => return bad(format!("package \"{key}\" is missing \"url\" field"), None),
                Some(other) => {
                    let kind = match other {
                        Json::Num(_) => "number",
                        Json::Bool => "boolean",
                        _ => "object",
                    };
                    return bad(format!("package \"{key}\" has invalid \"url\" field: expected string, got {kind}"), None);
                }
            };
            let Some(url) = base.as_ref().and_then(|base| base.join(given).ok()) else {
                let base = base.as_ref().and_then(|base| base.join("./").ok()).map_or_else(String::new, String::from);
                return bad(format!("package \"{key}\" has invalid url \"{given}\""), Some(Cause::Url(given.clone(), base)));
            };
            if url.scheme() != "file" {
                let only = "only file: URLs and relative URLs are currently supported";
                return bad(format!("package \"{key}\" has unsupported URL scheme in url \"{given}\"; {only}"), None);
            }
            let encoded = url.path().to_ascii_lowercase().contains("%2f");
            let Some(path) = modules::file_path(&url).filter(|_| !encoded) else {
                return bad(format!("package \"{key}\" has invalid file url \"{given}\""), Some(Cause::FileUrl(url.into())));
            };
            // Without the separator it may end in.
            let path: PathBuf = path.components().collect();
            if let Some(other) = map.keys.get(&path) {
                let reason = format!("packages \"{other}\" and \"{key}\" have the same url \"{given}\"; this will be supported in the future");
                return bad(reason, None);
            }
            let dependencies = match entry.get("dependencies") {
                Some(Json::Obj(pairs)) => {
                    pairs.iter().filter_map(|(name, key)| Some((name.clone(), key.string()?.to_string()))).collect()
                }
                _ => HashMap::default(),
            };
            map.keys.insert(path.clone(), key.clone());
            map.packages.insert(key.clone(), Package { path, dependencies });
        }
        Ok(map)
    }

    /// The directory of the package `name` that modules in `dir` import; `None` when theirs does not
    /// name it. `specifier` is all that was asked for.
    pub(super) fn find(&self, specifier: &str, name: &str, dir: &Path) -> Result<Option<&Path>, Problem> {
        let Some(key) = dir.ancestors().find_map(|here| self.keys.get(here)) else {
            return Err(Problem {
                naming: Naming::Within,
                suffix: format!("\": file is not within any package defined in {}", self.config.display()),
                ..Problem::new("ERR_PACKAGE_MAP_EXTERNAL_FILE", format!("Cannot resolve \"{specifier}\" from \""))
            });
        };
        let Some(key) = self.packages[key].dependencies.get(name) else { return Ok(None) };
        match self.packages.get(key) {
            Some(package) => Ok(Some(&package.path)),
            None => Err(Problem {
                naming: Naming::Never,
                ..Problem::new(
                    "ERR_PACKAGE_MAP_KEY_NOT_FOUND",
                    format!("Package key \"{key}\" referenced in dependencies but not defined in {}", self.config.display()),
                )
            }),
        }
    }
}

/// The name and subpath of `specifier`, whatever they are.
pub(super) fn split(specifier: &str) -> (&str, String) {
    let mut end = specifier.find('/');
    if specifier.starts_with('@') {
        end = end.and_then(|first| specifier[first + 1..].find('/').map(|at| first + 1 + at));
    }
    end.map_or((specifier, ".".into()), |end| (&specifier[..end], format!(".{}", &specifier[end..])))
}
