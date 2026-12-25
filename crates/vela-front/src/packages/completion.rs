//! Enumerate public package specifiers for the interactive editor.
use super::*;

pub(crate) enum Subpaths {
    Exports(Vec<String>),
    Files {
        root: PathBuf,
        folders: std::collections::HashMap<String, Vec<String>>,
    },
}

impl Subpaths {
    pub(crate) fn names(&mut self, package_len: usize, prefix: &str) -> &[String] {
        match self {
            Self::Exports(names) => names,
            Self::Files { root, folders } => {
                // Read one directory at a time, caching it while the user types.
                let Some((parent, _)) = prefix.rsplit_once('/') else {
                    return &[];
                };
                folders.entry(parent.to_owned()).or_insert_with(|| {
                    let mut dir = root.clone();
                    for segment in parent[package_len..].split('/').skip(1) {
                        if matches!(segment, "" | "." | "..") || segment.contains(['\\', ':']) {
                            return vec![];
                        }
                        dir.push(segment);
                    }
                    let Ok(entries) = std::fs::read_dir(dir) else {
                        return vec![];
                    };
                    entries
                        .flatten()
                        .filter_map(|entry| {
                            let file = entry.file_name().into_string().ok()?;
                            let slash = if entry.path().is_dir() { "/" } else { "" };
                            Some(format!("{parent}/{file}{slash}"))
                        })
                        .collect()
                })
            }
        }
    }
}

pub(crate) fn subpaths(dir: &Path, name: &str, mode: Mode, module_sync: bool) -> Subpaths {
    let conditions = conditions(mode, module_sync, Default::default());
    let resolver = Resolver {
        files: &Files::default(),
        probe_extensions: false,
        mode,
        conditions: &conditions,
    };
    // Stop at the first installation, even when it has no export map.
    let Some(root) = module_roots(dir)
        .map(|modules| modules.join(name))
        .find(|p| p.is_dir())
    else {
        return Subpaths::Exports(vec![]);
    };
    let package = match manifest(&root) {
        Ok(Some(package)) if package.exports.is_some() => package,
        Ok(_) => {
            return Subpaths::Files {
                root,
                folders: Default::default(),
            };
        }
        Err(_) => return Subpaths::Exports(vec![]),
    };
    let Some(Json::Obj(map)) = &package.exports else {
        return Subpaths::Exports(vec![]);
    };
    if map.iter().any(|(key, _)| !key.starts_with('.')) {
        return Subpaths::Exports(vec![]);
    }
    let mut names = Vec::new();
    let mut files = None;
    for (key, value) in map {
        let Some(public) = key.strip_prefix("./") else {
            continue;
        };
        if public.is_empty() || public.ends_with('/') || bad_segments(public) {
            continue;
        }
        let pattern = public.contains('*').then_some("*");
        let Ok(Target::File(target)) = resolver.target(&package, value, pattern, false, key) else {
            continue;
        };
        if pattern.is_none() {
            if target.path.is_file() {
                names.push(format!("{name}/{public}"));
            }
            continue;
        }
        // Invert "./features/*" -> "./src/*.js", then check the winning
        // rule again: a more specific pattern may exclude a private subtree.
        let Ok(relative) = target.path.strip_prefix(&root) else {
            continue;
        };
        let target = relative.to_string_lossy().replace(std::path::MAIN_SEPARATOR, "/");
        let Some((base, trailer)) = target.split_once('*') else {
            continue;
        };
        for file in files.get_or_insert_with(|| package_files(&root)).iter() {
            let Some(matched) = file.strip_prefix(base).and_then(|s| s.strip_suffix(trailer)) else {
                continue;
            };
            if matched.is_empty() || matched.contains('*') {
                continue;
            }
            let candidate = key.replace('*', matched);
            if let Ok(Target::File(place)) = resolver.mapped(&package, map, &candidate, false)
                && place.path.is_file()
            {
                names.push(format!("{name}/{}", &candidate[2..]));
            }
        }
    }
    names.sort();
    names.dedup();
    Subpaths::Exports(names)
}

// Only wildcard maps require a walk. Do not descend into dependencies or
// follow directory links. Bound the work a single editor prompt can trigger.
fn package_files(root: &Path) -> Vec<String> {
    let mut pending = vec![root.to_owned()];
    let mut files = Vec::new();
    let mut remaining = 16_384;
    while let Some(dir) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            if remaining == 0 {
                return files;
            }
            remaining -= 1;
            let Ok(kind) = entry.file_type() else { continue };
            if kind.is_dir() {
                if entry.file_name() != "node_modules" && entry.file_name() != ".git" {
                    pending.push(entry.path());
                }
            } else if kind.is_file()
                && let Ok(path) = entry.path().strip_prefix(root)
                && let Some(path) = path.to_str()
            {
                files.push(path.replace(std::path::MAIN_SEPARATOR, "/"));
            }
        }
    }
    files
}
