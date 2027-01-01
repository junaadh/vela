//! Which Node and TypeScript a program's semantics follow, where they differ by version
//! (Node 18 on, TypeScript 4.0 on):
//! `"vela": { "node": "22", "typescript": "5.4" }` in the nearest `package.json`, else
//! its `engines.node` and its `typescript` dependency, else what the `package.json` of the
//! workspace around it says in the same way, else the latest of each.

use std::fmt;
use std::path::{Path, PathBuf};

/// A release, `major.minor.patch`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

impl Version {
    pub const fn new(major: u32, minor: u32, patch: u32) -> Self {
        Self {
            major,
            minor,
            patch,
        }
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// The Node and TypeScript versions whose semantics a compile follows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Target {
    pub node: Version,
    pub typescript: Version,
}

/// What `import.meta` has besides `url` (see [`Target::import_meta`]).
#[derive(Clone, Copy)]
pub(crate) struct ImportMeta {
    pub(crate) resolve: bool,
    pub(crate) paths: bool,
    pub(crate) main: bool,
}

impl Default for Target {
    fn default() -> Self {
        Self {
            node: Runtime::Node.latest(),
            typescript: Runtime::TypeScript.latest(),
        }
    }
}

impl Target {
    /// Node's CommonJS lexer is merve (24.14 and 25.6.1 on), not `cjs-module-lexer`.
    pub(crate) fn merve_lexer(&self) -> bool {
        let node = self.node;
        node >= Version::new(25, 6, 1) || (node.major == 24 && node >= Version::new(24, 14, 0))
    }

    /// A CommonJS module's namespace has a `'module.exports'` export (23 on).
    pub(crate) fn module_exports_export(&self) -> bool {
        self.node >= Version::new(23, 0, 0)
    }

    /// `require` loads an ES module (22.12 on); before, it throws `ERR_REQUIRE_ESM`.
    pub(crate) fn require_module(&self) -> bool {
        self.node >= Version::new(22, 12, 0)
    }

    /// The Node version as one number, `major * 10000 + minor * 100 + patch`, which the
    /// prelude compares with to leave out what that Node does not have.
    pub(crate) fn node_number(&self) -> u32 {
        let Version { major, minor, patch } = self.node;
        major * 10_000 + minor.min(99) * 100 + patch.min(99)
    }

    /// The prelude's globals the target Node does not have yet, which programs do not
    /// see (MDN's browser-compat-data's versions).
    pub(crate) fn gated_globals(&self) -> &'static [&'static str] {
        if self.node < Version::new(22, 0, 0) {
            &["Iterator", "Float16Array", "SuppressedError", "DisposableStack", "AsyncDisposableStack"]
        } else if self.node < Version::new(24, 0, 0) {
            &["Float16Array", "SuppressedError", "DisposableStack", "AsyncDisposableStack"]
        } else {
            &[]
        }
    }

    /// Whether the target Node is `since` or later.
    pub(crate) fn node_at_least(&self, since: Version) -> bool {
        self.node >= since
    }

    /// Whether the target TypeScript is `since` or later.
    pub(crate) fn typescript_at_least(&self, since: Version) -> bool {
        self.typescript >= since
    }

    /// Node reads import attributes (`with { type: "json" }`): 18.20 (not 19) and 20.10 on.
    pub(crate) fn import_with(&self) -> bool {
        let node = self.node;
        node >= Version::new(20, 10, 0) || (node >= Version::new(18, 20, 0) && node.major == 18)
    }

    /// Which of `import.meta`'s properties beyond `url` the target Node has: `resolve`
    /// (18.19, 20.6 on), `filename` and `dirname` (20.11, 21.2 on), `main` (22.18,
    /// 24.2 on).
    pub(crate) fn import_meta(&self) -> ImportMeta {
        let node = self.node;
        let from = |backport: Version, since: Version| node >= since || (node.major == backport.major && node >= backport);
        ImportMeta {
            resolve: from(Version::new(18, 19, 0), Version::new(20, 6, 0)),
            paths: from(Version::new(20, 11, 0), Version::new(21, 2, 0)),
            main: from(Version::new(22, 18, 0), Version::new(24, 2, 0)),
        }
    }

    /// Node reads import assertions (`assert { type: "json" }`): until 22, which removed them.
    pub(crate) fn import_assert(&self) -> bool {
        self.node < Version::new(22, 0, 0)
    }

    /// The target for the program whose entry is in `dir`: `config`'s ranges first,
    /// then the nearest `package.json`, then its workspace's, then the latest versions.
    pub(crate) fn resolve(
        dir: &Path,
        config: &TargetConfig,
    ) -> Result<Self, (Option<PathBuf>, String)> {
        let mut manifests = Vec::new();
        if let Some(path) = find_package(dir) {
            let text = crate::files::read_to_string(&path)
                .map_err(|error| (Some(path.clone()), format!("cannot read it: {error}")))?;
            let value: serde_json::Value = serde_json::from_str(&text)
                .map_err(|error| (Some(path.clone()), format!("cannot parse it: {error}")))?;
            let workspace = find_workspace(&path);
            manifests.push((path, value));
            manifests.extend(workspace);
        }
        let pick = |runtime: Runtime,
                    flag: &Option<String>,
                    sources: &[(&str, &str)]|
         -> Result<Version, (Option<PathBuf>, String)> {
            if let Some(range) = flag {
                return runtime.pick(range).map_err(|message| (None, message));
            }
            for ((manifest, package), (pointer, shown)) in manifests.iter().flat_map(|from| sources.iter().map(move |source| (from, source))) {
                if let Some(range) = package.pointer(pointer).and_then(|value| value.as_str()) {
                    // A dependency's `workspace:*` or git URL says nothing of the version.
                    if !pointer.starts_with("/vela/") && parse_range(range).is_none() {
                        continue;
                    }
                    // What the project was written for, not a request: a range outside
                    // what Vela follows runs as the nearest version it does.
                    if !pointer.starts_with("/vela/") {
                        return Ok(runtime.nearest(range));
                    }
                    return runtime
                        .pick(range)
                        .map_err(|message| (Some(manifest.clone()), format!("`{shown}`: {message}")));
                }
            }
            Ok(runtime.latest())
        };
        Ok(Self {
            node: pick(
                Runtime::Node,
                &config.node,
                &[
                    ("/vela/node", "vela.node"),
                    ("/engines/node", "engines.node"),
                ],
            )?,
            typescript: pick(
                Runtime::TypeScript,
                &config.typescript,
                &[
                    ("/vela/typescript", "vela.typescript"),
                    ("/devDependencies/typescript", "devDependencies.typescript"),
                    ("/dependencies/typescript", "dependencies.typescript"),
                ],
            )?,
        })
    }
}

/// `vela.errors` of the `package.json` nearest to `file`: how uncaught errors are reported.
pub fn package_errors(file: &Path) -> Option<String> {
    let text = crate::files::read_to_string(&find_package(file.parent()?)?).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    Some(value.pointer("/vela/errors")?.as_str()?.to_owned())
}

/// Version ranges that override the project's: the command line's `--node` and
/// `--typescript`.
#[derive(Clone, Debug, Default)]
pub struct TargetConfig {
    node: Option<String>,
    typescript: Option<String>,
}

impl TargetConfig {
    pub fn new() -> Self {
        Self::default()
    }

    /// Follows the newest Node release `range` allows (`"22"`, `"^24.14"`, `">=23"`).
    pub fn node(&mut self, range: &str) -> Result<&mut Self, String> {
        Runtime::Node.pick(range)?;
        self.node = Some(range.into());
        Ok(self)
    }

    /// Follows the newest TypeScript release `range` allows.
    pub fn typescript(&mut self, range: &str) -> Result<&mut Self, String> {
        Runtime::TypeScript.pick(range)?;
        self.typescript = Some(range.into());
        Ok(self)
    }
}

#[derive(Clone, Copy)]
enum Runtime {
    Node,
    TypeScript,
}

impl Runtime {
    fn name(self) -> &'static str {
        match self {
            Runtime::Node => "Node",
            Runtime::TypeScript => "TypeScript",
        }
    }

    fn latest(self) -> Version {
        *self.releases().last().expect("known releases")
    }

    /// The oldest release, then each release where a behavior Vela follows changed, then
    /// the latest: any version behaves as the last of these at or before it.
    fn releases(self) -> &'static [Version] {
        const NODE: &[Version] = &[
            Version::new(18, 0, 0),
            Version::new(18, 19, 0),
            Version::new(18, 20, 0),
            Version::new(19, 0, 0),
            Version::new(20, 0, 0),
            Version::new(20, 6, 0),
            Version::new(20, 10, 0),
            Version::new(20, 11, 0),
            Version::new(21, 0, 0),
            Version::new(21, 2, 0),
            Version::new(22, 0, 0),
            Version::new(22, 12, 0),
            Version::new(22, 18, 0),
            Version::new(23, 0, 0),
            Version::new(24, 0, 0),
            Version::new(24, 2, 0),
            Version::new(24, 14, 0),
            Version::new(25, 0, 0),
            Version::new(25, 6, 1),
            Version::new(26, 0, 0),
            Version::new(26, 12, 1),
        ];
        const TYPESCRIPT: &[Version] = &[
            Version::new(4, 0, 0),
            Version::new(4, 1, 0),
            Version::new(4, 3, 0),
            Version::new(4, 5, 0),
            Version::new(4, 7, 0),
            Version::new(4, 9, 0),
            Version::new(5, 0, 0),
            Version::new(5, 2, 0),
            Version::new(6, 0, 0),
            Version::new(7, 0, 0),
            Version::new(7, 0, 2),
        ];
        match self {
            Runtime::Node => NODE,
            Runtime::TypeScript => TYPESCRIPT,
        }
    }

    /// The newest version Vela knows that `range` (an npm semver range) allows.
    fn pick(self, range: &str) -> Result<Version, String> {
        let alternatives =
            parse_range(range).ok_or_else(|| format!("`{range}` is not a version range"))?;
        let releases = self.releases();
        let (oldest, latest) = (releases[0], self.latest());
        let candidates = releases
            .iter()
            .copied()
            .chain(alternatives.iter().map(|&(low, _)| low))
            .filter(|version| (oldest..=latest).contains(version));
        candidates
            .filter(|version| {
                alternatives
                    .iter()
                    .any(|(low, high)| (*low..*high).contains(version))
            })
            .max()
            .ok_or_else(|| {
                format!(
                    "`{range}` allows no {} version Vela follows (from {} to {})",
                    self.name(),
                    shown(oldest),
                    latest
                )
            })
    }
}

impl Runtime {
    /// The newest version Vela follows that `range` allows; for a range wholly before
    /// them (TypeScript `^4.5`, Node `18`), the oldest; wholly after, the latest.
    fn nearest(self, range: &str) -> Version {
        self.pick(range).unwrap_or_else(|_| {
            let oldest = self.releases()[0];
            let before = parse_range(range)
                .is_some_and(|alternatives| alternatives.iter().all(|&(_, high)| high <= oldest));
            if before { oldest } else { self.latest() }
        })
    }
}

fn shown(version: Version) -> String {
    format!("{}.{}", version.major, version.minor)
}

const MAX: Version = Version::new(u32::MAX, 0, 0);

/// An npm semver range as half-open intervals, any of which allows a version:
/// `a || b`, comparator sets (`>=22 <24`), `a - b`, `^`, `~`, x-ranges and `*`.
fn parse_range(range: &str) -> Option<Vec<(Version, Version)>> {
    if range.trim() == "latest" {
        return parse_range("*");
    }
    let mut alternatives = Vec::new();
    for alternative in range.split("||") {
        let alternative = alternative.trim();
        let (mut low, mut high) = (Version::new(0, 0, 0), MAX);
        let mut narrow = |(from, to): (Version, Version)| {
            low = low.max(from);
            high = high.min(to);
        };
        if let Some((from, to)) = alternative.split_once(" - ") {
            let from = partial(from.trim())?;
            let to = partial(to.trim())?;
            narrow((from.floor(), to.after()));
        } else {
            // `>= 22` is `>=22`.
            let mut words: Vec<String> = Vec::new();
            for word in alternative.split_whitespace() {
                match words.last_mut() {
                    Some(last)
                        if matches!(last.as_str(), ">" | ">=" | "<" | "<=" | "=" | "^" | "~") =>
                    {
                        last.push_str(word)
                    }
                    _ => words.push(word.to_string()),
                }
            }
            if words.is_empty() {
                words.push("*".into());
            }
            for word in &words {
                narrow(comparator(word)?);
            }
        }
        alternatives.push((low, high));
    }
    Some(alternatives)
}

/// One comparator's interval.
fn comparator(word: &str) -> Option<(Version, Version)> {
    let (operator, rest) = match word {
        _ if word.starts_with(">=") || word.starts_with("<=") => word.split_at(2),
        _ if word.starts_with(['>', '<', '=', '^', '~']) => word.split_at(1),
        _ => ("", word),
    };
    let version = partial(rest)?;
    let floor = version.floor();
    Some(match operator {
        ">=" => (floor, MAX),
        ">" => (version.after(), MAX),
        "<=" => (Version::new(0, 0, 0), version.after()),
        "<" => (Version::new(0, 0, 0), floor),
        "^" => {
            let to = match version {
                Partial {
                    major: Some(0),
                    minor: Some(minor),
                    patch,
                } => match (minor, patch) {
                    (0, Some(patch)) => Version::new(0, 0, patch + 1),
                    _ => Version::new(0, minor + 1, 0),
                },
                _ => version.next_major(),
            };
            (floor, to)
        }
        "~" => {
            let to = match version {
                Partial {
                    major: Some(major),
                    minor: Some(minor),
                    ..
                } => Version::new(major, minor + 1, 0),
                _ => version.next_major(),
            };
            (floor, to)
        }
        _ => (floor, version.after()),
    })
}

/// A version with parts left out or written `x`: `22`, `22.x`, `22.12.1`.
#[derive(Clone, Copy)]
struct Partial {
    major: Option<u32>,
    minor: Option<u32>,
    patch: Option<u32>,
}

impl Partial {
    fn floor(self) -> Version {
        Version::new(
            self.major.unwrap_or(0),
            self.minor.unwrap_or(0),
            self.patch.unwrap_or(0),
        )
    }

    /// The first version past every one this names.
    fn after(self) -> Version {
        match (self.major, self.minor, self.patch) {
            (None, ..) => MAX,
            (Some(major), None, _) => Version::new(major + 1, 0, 0),
            (Some(major), Some(minor), None) => Version::new(major, minor + 1, 0),
            (Some(major), Some(minor), Some(patch)) => Version::new(major, minor, patch + 1),
        }
    }

    fn next_major(self) -> Version {
        match self.major {
            Some(major) => Version::new(major + 1, 0, 0),
            None => MAX,
        }
    }
}

fn partial(text: &str) -> Option<Partial> {
    let text = text.strip_prefix('v').unwrap_or(text);
    // A prerelease or build (`-rc.1`, `+sha`) behaves as its release.
    let text = text.split(['-', '+']).next()?;
    let mut parts = text.split('.');
    let mut part = || -> Option<Option<u32>> {
        match parts.next() {
            None | Some("x" | "X" | "*") => Some(None),
            Some(digits) => digits.parse().ok().map(Some),
        }
    };
    let (major, minor, patch) = (part()?, part()?, part()?);
    if parts.next().is_some() {
        return None;
    }
    // `22.x.1` names nothing more than `22.x`.
    let minor = major.and(minor);
    let patch = minor.and(patch);
    Some(Partial {
        major,
        minor,
        patch,
    })
}

fn find_package(dir: &Path) -> Option<PathBuf> {
    let mut dir = Some(dir);
    while let Some(here) = dir {
        let candidate = here.join("package.json");
        if crate::files::is_file(&candidate) && crate::files::may_read(&candidate) {
            return Some(candidate);
        }
        dir = crate::files::above(here);
    }
    None
}

/// The folder of the workspace that `folder` is in: the nearest one, it or above, whose
/// `package.json` has `workspaces` or is beside a `pnpm-workspace.yaml`.
pub fn workspace_root(folder: &Path) -> Option<PathBuf> {
    // The search begins above the package of the manifest, so this is one below.
    let (manifest, _) = find_workspace(&folder.join("below").join("package.json"))?;
    manifest.parent().map(Path::to_owned)
}

/// The `package.json` of the workspace that the package of `manifest` is in: the nearest one
/// above it with `workspaces`, or beside a `pnpm-workspace.yaml`.
fn find_workspace(manifest: &Path) -> Option<(PathBuf, serde_json::Value)> {
    // A program named by a relative path has a relative one too, which ends below the root.
    let manifest = std::path::absolute(manifest).ok()?;
    crate::files::ancestors(manifest.parent()?).skip(1).find_map(|root| {
        let path = root.join("package.json");
        if !crate::files::is_file(&path) || !crate::files::may_read(&path) {
            return None;
        }
        let value: serde_json::Value = serde_json::from_str(&crate::files::read_to_string(&path).ok()?).ok()?;
        let workspace = value.get("workspaces").is_some() || crate::files::is_file(&root.join("pnpm-workspace.yaml"));
        workspace.then_some((path, value))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(range: &str) -> Result<Version, String> {
        Runtime::Node.pick(range)
    }

    #[test]
    fn picks_the_newest_allowed_release() {
        assert_eq!(node("*"), Ok(Runtime::Node.latest()));
        assert_eq!(node(">=18"), Ok(Runtime::Node.latest()));
        assert_eq!(node("22"), Ok(Version::new(22, 18, 0)));
        assert_eq!(node("22.5"), Ok(Version::new(22, 5, 0)));
        assert_eq!(node("^22.0.0 || ^24.0.0"), Ok(Version::new(24, 14, 0)));
        assert_eq!(node("~24.13.1"), Ok(Version::new(24, 13, 1)));
        assert_eq!(node(">=22 <23"), Ok(Version::new(22, 18, 0)));
        assert_eq!(node(">= 23.1 < 25"), Ok(Version::new(24, 14, 0)));
        assert_eq!(node("22.0.0 - 24.13"), Ok(Version::new(24, 2, 0)));
        assert_eq!(node("v25.6.0"), Ok(Version::new(25, 6, 0)));
        assert_eq!(node("^25.2.0-rc.1"), Ok(Version::new(25, 6, 1)));
        assert!(node("^16").unwrap_err().contains("allows no Node version"));
        assert_eq!(node("^18"), Ok(Version::new(18, 20, 0)));
        assert_eq!(node("20.9"), Ok(Version::new(20, 9, 0)));
        assert_eq!(Runtime::Node.nearest("^16"), Version::new(18, 0, 0));
        assert_eq!(Runtime::Node.nearest(">=40"), Runtime::Node.latest());
        assert_eq!(Runtime::TypeScript.nearest("^4.5.2"), Version::new(4, 9, 0));
        assert_eq!(Runtime::TypeScript.nearest("^3.9"), Version::new(4, 0, 0));
        assert_eq!(Runtime::TypeScript.nearest("~5.4.2"), Version::new(5, 4, 2));
        assert!(node(">=27").is_err());
        assert!(node("latest!").is_err());
        assert_eq!(
            Runtime::TypeScript.pick("^5.4.2"),
            Ok(Version::new(5, 4, 2))
        );
        assert_eq!(
            Runtime::TypeScript.pick("~5.4.2"),
            Ok(Version::new(5, 4, 2))
        );
    }

    #[test]
    fn gates() {
        let at = |major, minor, patch| Target {
            node: Version::new(major, minor, patch),
            ..Target::default()
        };
        assert!(Target::default().merve_lexer());
        assert!(!at(22, 23, 0).merve_lexer());
        assert!(!at(24, 13, 0).merve_lexer());
        assert!(at(24, 14, 0).merve_lexer());
        assert!(!at(25, 6, 0).merve_lexer());
        assert!(at(25, 6, 1).merve_lexer());
        assert!(!at(22, 23, 0).module_exports_export());
        assert!(at(23, 0, 0).module_exports_export());
        assert!(!at(22, 11, 0).require_module());
        assert!(at(22, 12, 0).require_module());
        assert!(!at(18, 19, 0).import_with());
        assert!(at(18, 20, 3).import_with());
        assert!(!at(19, 9, 0).import_with());
        assert!(!at(20, 9, 0).import_with());
        assert!(at(20, 10, 0).import_with());
        assert!(at(21, 7, 3).import_assert());
        assert!(!at(22, 0, 0).import_assert());
        assert_eq!(at(18, 20, 3).node_number(), 182_003);
    }
}
