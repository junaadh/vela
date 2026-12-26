//! One SWC position space per compilation. A file's first byte identifies
//! that revision even when generated sources reuse a display name.
use bytes_str::BytesStr;
use crate::{Diagnostic, LintConfig, LoaderConfig, Unit, lint, modules, packages};
use serde_json::{Value, value::RawValue};
use rustc_hash::{FxHashMap as HashMap, FxHashSet as HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use swc_common::{BytePos, FileName, SourceFile, SourceMap, Span};

#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub(crate) struct FileId {
    pub start: BytePos,
}

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
struct DirectoryId(usize);
#[derive(Clone, Copy, Eq, Hash, PartialEq)]
struct SpecifierId(usize);
type Resolution = Result<Option<(modules::Found, String)>, packages::Problem>;

/// A file's text, which the map shares with `Source::text` and the functions' source texts.
struct Text(Arc<str>);

impl AsRef<[u8]> for Text {
    fn as_ref(&self) -> &[u8] {
        self.0.as_bytes()
    }
}

/// `text` without its byte order mark.
pub(crate) fn unmarked(text: Arc<str>) -> Arc<str> {
    match text.strip_prefix('\u{feff}') {
        Some(rest) => rest.into(),
        None => text,
    }
}

/// Where each line of a text starts, and its characters of more than one byte.
pub(crate) struct Lines {
    starts: Vec<u32>,
    /// Each such character's position, and how many bytes more than UTF-16 units there are
    /// up to its end.
    wide: Vec<(u32, u32)>,
}

impl Lines {
    pub(crate) fn of(text: &str) -> Self {
        let bytes = text.as_bytes();
        let mut starts = vec![0];
        for (at, &byte) in bytes.iter().enumerate() {
            if byte == b'\n' || (byte == b'\r' && bytes.get(at + 1) != Some(&b'\n')) {
                starts.push(at as u32 + 1);
            }
        }
        // The end of the text is on the line it ends.
        if starts.len() > 1 && starts.last() == Some(&(bytes.len() as u32)) {
            starts.pop();
        }
        let mut wide = Vec::new();
        if !text.is_ascii() {
            let mut extra = 0;
            for (at, character) in text.char_indices().filter(|(_, character)| !character.is_ascii()) {
                extra += (character.len_utf8() - character.len_utf16()) as u32;
                wide.push((at as u32, extra));
            }
        }
        Self { starts, wide }
    }

    /// How many UTF-16 units, as JavaScript counts columns, are before the byte at `at`.
    fn units(&self, at: u32) -> u32 {
        match self.wide.partition_point(|(wide, _)| *wide < at) {
            0 => at,
            count => at - self.wide[count - 1].1,
        }
    }

    /// Where the bytes `lo..hi` start, and how much of their first line they cover.
    pub(crate) fn locate(&self, lo: u32, hi: u32) -> vela_ir::Loc {
        let line = self.starts.partition_point(|start| *start <= lo);
        let end = self.starts.get(line).map_or(hi, |next| hi.min(next - 1));
        let before = self.units(lo);
        vela_ir::Loc {
            line: line as u32,
            column: before - self.units(self.starts[line - 1]) + 1,
            len: (self.units(end.max(lo)) - before).max(1),
        }
    }
}

/// Where a script says its text is, and what its `import()`s are asked of (`vm.Script`'s
/// options).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Origin {
    /// Added to every line.
    pub line: i32,
    /// Added to the columns of line `first`, counted from 0.
    pub column: i32,
    pub first: u32,
    /// The host's id for whom to ask, else they are resolved from the file.
    pub imports: Option<u32>,
}

impl Origin {
    pub(crate) fn place(&self, mut loc: vela_ir::Loc) -> vela_ir::Loc {
        if loc.line == self.first + 1 {
            loc.column = loc.column.saturating_add_signed(self.column).max(1);
        }
        loc.line = loc.line.saturating_add_signed(self.line).max(1);
        loc
    }
}

#[derive(Default)]
pub(crate) struct Sources {
    pub map: Arc<SourceMap>,
    // Source to nearest config, and config to the options it contributes.
    owners: HashMap<FileId, FileId>,
    nearest: HashMap<PathBuf, Option<FileId>>,
    loaded: HashMap<PathBuf, FileId>,
    configs: HashMap<FileId, Config>,
    active: HashSet<FileId>,
    problems: Vec<lint::Finding>,
    directories: HashMap<PathBuf, DirectoryId>,
    specifiers: HashMap<String, SpecifierId>,
    resolutions: HashMap<(DirectoryId, Option<FileId>, SpecifierId, packages::Mode), (Resolution, Vec<packages::Warning>)>,
    pub files: packages::Files,
    pub watch: Option<fn(&Path)>,
}

#[derive(Clone)]
struct Setting {
    value: Value,
    span: Span,
}

#[derive(Default)]
pub(crate) struct Config {
    options: HashMap<String, Setting>,
    pub paths: modules::Paths,
}

impl Config {
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.options.get(key).map(|setting| &setting.value)
    }

    pub fn location(&self, key: &str, map: &SourceMap) -> String {
        let at = map.lookup_char_pos(self.options[key].span.lo);
        let name = match &*at.file.name {
            FileName::Real(path) => lint::shown(path),
            other => other.to_string(),
        };
        format!("{name}:{}:{}", at.line, at.col.0 + 1)
    }
}

impl Sources {
    /// `text` has no byte order mark: the map would drop it from its positions.
    pub fn add(&mut self, path: &Path, text: Arc<str>, project: bool) -> Arc<SourceFile> {
        let text = BytesStr::from_owned_utf8(Text(text)).expect("a `str` is UTF-8");
        let file = self
            .map
            .new_source_file(FileName::Real(path.to_owned()).into(), text);
        if project {
            let dir = path.parent().unwrap_or(Path::new("."));
            let dir = std::path::absolute(dir).unwrap_or_else(|_| dir.to_owned());
            if let Some(config) = self.nearest_config(&dir) {
                self.owners.insert(
                    FileId {
                        start: file.start_pos,
                    },
                    config,
                );
            }
        }
        file
    }

    /// What the code of the file at `path` depends on besides its text: how it loads, the
    /// target, the settings of its `tsconfig.json` and the types in its declaration file.
    pub fn around(&mut self, path: &Path, kind: modules::Kind, target: crate::target::Target) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = rustc_hash::FxHasher::default();
        kind.hash(&mut hasher);
        target.hash(&mut hasher);
        let dir = path.parent().unwrap_or(Path::new("."));
        if let Some(config) = self.nearest_config(dir) {
            let mut options: Vec<_> = self.configs[&config].options.iter().map(|(key, setting)| (key, setting.value.to_string())).collect();
            options.sort_unstable();
            options.hash(&mut hasher);
        }
        modules::declaration_file(path).and_then(|types| crate::files::read(&types).ok()).hash(&mut hasher);
        hasher.finish()
    }

    pub fn config(&self, file: FileId) -> Option<&Config> {
        self.configs.get(self.owners.get(&file)?)
    }

    fn nearest_config(&mut self, dir: &Path) -> Option<FileId> {
        let mut visited = Vec::new();
        let mut found = None;
        for here in crate::files::ancestors(dir) {
            if let Some(id) = self.nearest.get(here) {
                found = *id;
                break;
            }
            visited.push(here.to_owned());
            let path = here.join("tsconfig.json");
            if crate::files::is_file(&path) && crate::files::may_read(&path) {
                found = self.load(path, None);
                break;
            }
            // Installed dependencies do not inherit the consuming app's settings.
            if here.ends_with("node_modules") {
                break;
            }
        }
        for here in visited {
            self.nearest.insert(here, found);
        }
        found
    }

    fn problem(&mut self, span: Span, message: String) {
        self.problems.push(lint::Finding {
            lint: lint::Lint::InvalidTsconfig,
            span,
            message,
            help: None,
        });
    }

    pub fn diagnostics(&mut self, settings: &LintConfig) -> Vec<Diagnostic> {
        let mut out = Vec::new();
        let layer = lint::Layer::settings(settings);
        self.problems.sort_by_key(|finding| finding.span.lo);
        for finding in self.problems.drain(..) {
            let file = self.map.lookup_source_file(finding.span.lo);
            let FileName::Real(path) = &*file.name else {
                continue;
            };
            let mut findings = lint::FileLints::default();
            findings.extend(vec![finding]);
            out.extend(lint::resolve(
                findings,
                std::slice::from_ref(&layer),
                &lint::shown(path),
                &Arc::from(file.src.as_str()),
                file.start_pos,
            ));
        }
        out
    }

    // Loader conditions and symlink policy are fixed for the entire compilation.
    // Keep the caller's span out of the cache so failures point at the actual use.
    pub fn resolve(
        &mut self,
        unit: &Unit,
        specifier: &str,
        mode: packages::Mode,
        loader: &LoaderConfig,
        module_sync: bool,
    ) -> Resolution {
        let base = unit.base.as_deref().unwrap_or(Path::new(""));
        let config = if unit.source.typescript && !base.iter().any(|part| part == "node_modules") {
            self.owners.get(&unit.source.file).copied()
        } else {
            None
        };
        let dir = self.directories.get(base).copied().unwrap_or_else(|| {
            let id = DirectoryId(self.directories.len());
            self.directories.insert(base.to_owned(), id);
            id
        });
        let name = self.specifiers.get(specifier).copied().unwrap_or_else(|| {
            let id = SpecifierId(self.specifiers.len());
            self.specifiers.insert(specifier.to_owned(), id);
            id
        });
        let find = || {
                let paths = config.map(|id| &self.configs[&id].paths);
                if let Some(found) = paths.and_then(|paths| paths.lookup(specifier)) {
                    let found = match found {
                        modules::Found::Code(path) => modules::Found::Code(self.files.module_path(path, loader.preserve_symlinks)),
                        other => other,
                    };
                    return Ok(Some((found, String::new())));
                }
                let conditions = packages::conditions(mode, module_sync, loader);
                packages::resolve(
                    &self.files,
                    specifier,
                    base,
                    mode,
                    &conditions,
                    loader.preserve_symlinks,
                    paths.is_some_and(|paths| paths.probe_extensions),
                )
        };
        let (found, warnings) = self.resolutions.entry((dir, config, name, mode)).or_insert_with(|| (find(), packages::take_warnings()));
        // `require` looks for it again when it runs, and warns then.
        if mode == packages::Mode::Import {
            packages::tell(warnings, specifier, unit.path.as_deref().unwrap_or(base), mode);
        }
        found.clone()
    }

    fn load(&mut self, path: PathBuf, via: Option<Span>) -> Option<FileId> {
        let path = crate::files::canonicalize(&path).unwrap_or(path);
        if let Some(&id) = self.loaded.get(&path) {
            if self.active.contains(&id) {
                if let Some(span) = via {
                    self.problem(
                        span,
                        format!("circular tsconfig inheritance through {}", path.display()),
                    );
                }
                return None;
            }
            return Some(id);
        }
        if let Some(watch) = self.watch {
            watch(&path);
        }
        let text = match crate::files::read_to_string(&path) {
            Ok(text) => text,
            Err(error) => {
                let span = via.unwrap_or_else(|| {
                    let pos = self.add(&path, Arc::from(""), false).start_pos;
                    Span::new(pos, pos)
                });
                self.problem(span, format!("cannot read {}: {error}", path.display()));
                return None;
            }
        };
        let file = self.add(&path, unmarked(text.into()), false);
        let id = FileId {
            start: file.start_pos,
        };
        self.loaded.insert(path.clone(), id);
        self.active.insert(id);
        let config = self.parse_config(&file, path.parent().unwrap_or(Path::new(".")));
        self.active.remove(&id);
        self.configs.insert(id, config);
        Some(id)
    }

    fn parse_config(&mut self, file: &SourceFile, dir: &Path) -> Config {
        let mut config = Config::default();
        let json = jsonc(&file.src);
        let root = match serde_json::from_str::<HashMap<String, &RawValue>>(&json) {
            Ok(root) => root,
            Err(error) => {
                let row = json
                    .split_inclusive('\n')
                    .take(error.line().saturating_sub(1))
                    .map(str::len)
                    .sum::<usize>();
                let offset = (row + error.column().saturating_sub(1)).min(json.len());
                let offset = file.src.floor_char_boundary(offset);
                let pos = file.start_pos + BytePos(offset as u32);
                let len = file.src[offset..].chars().next().map_or(0, char::len_utf8);
                self.problem(
                    Span::new(pos, pos + BytePos(len as u32)),
                    format!("cannot parse tsconfig: {error}"),
                );
                return config;
            }
        };
        // RawValue borrows a slice of the length-preserving JSONC buffer.
        let span = |value: &RawValue| {
            let raw = value.get();
            let offset = raw.as_ptr().addr() - json.as_ptr().addr();
            let start = file.start_pos + BytePos(offset as u32);
            Span::new(start, start + BytePos(raw.len() as u32))
        };
        if let Some(base) = root.get("extends") {
            let bases =
                serde_json::from_str::<Vec<&RawValue>>(base.get()).unwrap_or_else(|_| vec![*base]);
            for base in bases {
                let Ok(name) = serde_json::from_str::<String>(base.get()) else {
                    self.problem(span(base), "expected a config path in `extends`".into());
                    continue;
                };
                let Some(path) = config_file(dir, &name) else {
                    self.problem(span(base), format!("cannot find extended config `{name}`"));
                    continue;
                };
                if let Some(parent) = self.load(path, Some(span(base))) {
                    config.options.extend(self.configs[&parent].options.clone());
                }
            }
        }
        if let Some(options) = root.get("compilerOptions") {
            match serde_json::from_str::<HashMap<String, &RawValue>>(options.get()) {
                Ok(options) => {
                    for (key, raw) in options {
                        match serde_json::from_str::<Value>(raw.get()) {
                            Ok(value) => {
                                let valid = match key.as_str() {
                                    "paths" => value.as_object().is_some_and(|entries| {
                                        entries
                                            .iter()
                                            .all(|(key, values)| valid_mapping(key, values))
                                    }),
                                    "baseUrl" | "moduleResolution" | "jsx" | "jsxFactory"
                                    | "jsxFragmentFactory" | "jsxImportSource" => value.is_string(),
                                    "experimentalDecorators" => value.is_boolean(),
                                    _ => true,
                                };
                                if !valid {
                                    self.problem(
                                        span(raw),
                                        format!("invalid value for `compilerOptions.{key}`"),
                                    );
                                }
                                config.options.insert(
                                    key,
                                    Setting {
                                        value,
                                        span: span(raw),
                                    },
                                );
                            }
                            Err(error) => self.problem(span(raw), error.to_string()),
                        }
                    }
                }
                Err(_) => self.problem(
                    span(options),
                    "expected an object for `compilerOptions`".into(),
                ),
            }
        }
        let origin = |key: &str| {
            let file = self
                .map
                .lookup_source_file(config.options.get(key)?.span.lo);
            let FileName::Real(path) = &*file.name else {
                return None;
            };
            path.parent().map(Path::to_owned)
        };
        let base_url = config.get("baseUrl").and_then(Value::as_str);
        let base = base_url
            .and_then(|base| Some(origin("baseUrl")?.join(base)))
            .or_else(|| origin("paths"))
            .unwrap_or_else(|| dir.to_owned());
        let probe_extensions = config
            .get("moduleResolution")
            .and_then(Value::as_str)
            .is_some_and(|mode| {
                ["bundler", "node", "node10"]
                    .iter()
                    .any(|name| mode.eq_ignore_ascii_case(name))
            });
        let mappings = config
            .get("paths")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
            .filter_map(|(key, values)| {
                if !valid_mapping(key, values) {
                    return None;
                }
                let targets = values
                    .as_array()?
                    .iter()
                    .filter_map(|value| value.as_str().map(String::from))
                    .collect();
                Some((key.clone(), targets))
            })
            .collect();
        config.paths = modules::Paths {
            base,
            mappings,
            base_url: base_url.is_some(),
            probe_extensions,
        };
        config
    }
}

fn valid_mapping(key: &str, values: &Value) -> bool {
    let Some(targets) = values.as_array() else {
        return false;
    };
    key.matches('*').count() <= 1
        && !targets.is_empty()
        && targets
            .iter()
            .all(|value| value.as_str().is_some_and(|s| s.matches('*').count() <= 1))
}

fn config_file(dir: &Path, base: &str) -> Option<PathBuf> {
    let probe = |mut path: PathBuf| {
        if crate::files::is_dir(&path) {
            let config = packages::tsconfig_entry(&path).unwrap_or_else(|| "tsconfig.json".into());
            path.push(config);
        } else if !crate::files::is_file(&path) {
            path.as_mut_os_string().push(".json");
        }
        crate::files::is_file(&path).then_some(path)
    };
    if base.starts_with('.') || base.starts_with('/') {
        probe(dir.join(base))
    } else {
        crate::packages::module_roots(dir).find_map(|modules| probe(modules.join(base)))
    }
}

/// Replace comments and trailing commas with spaces. Keep UTF-8 byte
/// offsets and line breaks intact for every diagnostic and option span.
fn jsonc(text: &str) -> String {
    let mut bytes = text.as_bytes().to_vec();
    let mut comma = None;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                comma = None;
                i += 1;
                while i < bytes.len() {
                    match bytes[i] {
                        b'\\' => i += 2,
                        b'"' => {
                            i += 1;
                            break;
                        }
                        _ => i += 1,
                    }
                }
            }
            b'/' if matches!(bytes.get(i + 1), Some(b'/' | b'*')) => {
                let block = bytes[i + 1] == b'*';
                let start = i;
                i += 2;
                while i < bytes.len() {
                    if block && bytes[i..].starts_with(b"*/") {
                        i += 2;
                        break;
                    }
                    if !block && matches!(bytes[i], b'\r' | b'\n') {
                        break;
                    }
                    i += 1;
                }
                if block && !bytes[start + 2..i].ends_with(b"*/") {
                    break;
                }
                for byte in &mut bytes[start..i] {
                    if !matches!(*byte, b'\r' | b'\n') {
                        *byte = b' ';
                    }
                }
            }
            byte => {
                if matches!(byte, b'}' | b']')
                    && let Some(at) = comma
                {
                    bytes[at] = b' ';
                }
                if !byte.is_ascii_whitespace() {
                    comma = (byte == b',').then_some(i);
                }
                i += 1;
            }
        }
    }
    String::from_utf8(bytes).expect("only whole comments and ASCII punctuation were replaced")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_where_the_map_has_them() {
        for text in ["", "a", "a\n", "\n\nab\r\nc\té = '😀';\rd\n// ü漢\nlast é", "é\r\n\r\n", "x\r"] {
            let map = SourceMap::default();
            let file = map.new_source_file(FileName::Anon.into(), text.to_string());
            let lines = Lines::of(text);
            for at in (0..=text.len()).filter(|at| text.is_char_boundary(*at) && !text.is_empty()) {
                let expected = map.lookup_char_pos(file.start_pos + BytePos(at as u32));
                let found = lines.locate(at as u32, text.len() as u32);
                assert_eq!((found.line as usize, found.column as usize), (expected.line, expected.col.0 + 1), "{text:?} {at}");
            }
        }
        let text = "let é = 1;\nnext";
        assert_eq!(Lines::of(text).locate(4, text.len() as u32).len, 6);
    }

    #[test]
    fn revisions_share_positions_without_sharing_spans() {
        let mut sources = Sources::default();
        let path = Path::new("same.js");
        let a = sources
            .parse(path, "/* é */ 1".into(), None, false)
            .unwrap();
        let b = sources.parse(path, "\n2".into(), None, false).unwrap();
        assert!(Arc::ptr_eq(&a.map, &b.map));
        assert_ne!(a.file, b.file);
        let start = b.file.start + BytePos(1);
        let span = Span::new(start, start + BytePos(1));
        assert_eq!(b.locate(span).unwrap().line, 2);
        assert!(a.locate(span).is_none());
        assert!(a.text_of(span).is_none());
    }

    #[test]
    fn the_map_shares_a_file_s_text() {
        let mut sources = Sources::default();
        for text in ["let a = 1;", "\u{feff}let a = 1;"] {
            let source = sources.parse(Path::new("same.js"), text.into(), None, false).unwrap();
            let file = sources.map.lookup_source_file(source.file.start);
            assert_eq!(&*source.text, "let a = 1;");
            assert!(std::ptr::eq(file.src.as_str(), &*source.text));
        }
    }
}
