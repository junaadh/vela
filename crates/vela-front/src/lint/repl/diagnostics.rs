//! Diagnostics specific to interactive submissions.
use super::*;

pub struct SyntaxIssue {
    pub offset: usize,
    pub message: String,
}

/// Suppress errors caused by the cursor reaching the end of an incomplete
/// construct. Submission still goes through the compiler's normal diagnostics.
pub fn syntax_issue(text: &str) -> Option<SyntaxIssue> {
    use swc_ecma_parser::error::SyntaxError::*;
    let error = parse_result(text, None).err()?;
    if text.trim_start().starts_with('{') && parse(&format!("({text}\n)")).is_some() {
        return None;
    }
    let offset = (error.span().lo.0 as usize).checked_sub(1)?;
    if offset >= text.trim_end().len() || !text.is_char_boundary(offset) {
        return None;
    }
    match error.kind() {
        Eof | UnterminatedBlockComment | UnterminatedStrLit | UnterminatedTpl | UnterminatedRegExp => {
            return None;
        }
        ConstDeclarationsRequireInitialization | PatVarWithoutInit if !text[offset..].contains(';') => {
            return None;
        }
        Expected(_, got) | Unexpected { got, .. } if got == "<eof>" || got == "eof" => return None,
        _ => {}
    }
    Some(SyntaxIssue {
        offset,
        message: error.kind().msg().into_owned(),
    })
}

fn executable(dir: &Path, name: &str) -> bool {
    #[cfg(windows)]
    {
        ["exe", "cmd", "bat", "com"]
            .iter()
            .any(|ext| dir.join(name).with_extension(ext).is_file())
    }
    #[cfg(not(windows))]
    {
        let Ok(meta) = dir.join(name).metadata() else {
            return false;
        };
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if meta.permissions().mode() & 0o111 == 0 {
                return false;
            }
        }
        meta.is_file()
    }
}

fn managers(dir: &Path) -> Vec<&'static str> {
    // Search PATH in shell order without starting any package manager.
    let Some(path) = std::env::var_os("PATH") else {
        return vec![];
    };
    let mut available = Vec::new();
    for bin in std::env::split_paths(&path) {
        for name in ["bun", "npm", "pnpm", "yarn"] {
            if !available.contains(&name) && executable(&bin, name) {
                available.push(name);
            }
        }
    }
    if available.len() > 1 {
        for ancestor in dir.ancestors() {
            for (file, name) in [
                ("pnpm-lock.yaml", "pnpm"),
                ("yarn.lock", "yarn"),
                ("bun.lock", "bun"),
                ("bun.lockb", "bun"),
                ("package-lock.json", "npm"),
                ("npm-shrinkwrap.json", "npm"),
            ] {
                if ancestor.join(file).is_file() {
                    return if available.contains(&name) {
                        vec![name]
                    } else {
                        available
                    };
                }
            }
        }
    }
    available
}

// Only suggest plain package names. Never interpolate arbitrary module text
// into a shell command or suggest reinstalling a package for a bad subpath.
pub fn install_hint(specifier: &str, importer: &Path) -> Option<String> {
    if packages::is_builtin(specifier) {
        return None;
    }
    let valid = |s: &str| {
        !s.is_empty()
            && !s.starts_with(['.', '-'])
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._~-".contains(&b))
    };
    let mut segments = specifier.split('/');
    let first = segments.next()?;
    let name = if let Some(scope) = first.strip_prefix('@') {
        let package = segments.next()?;
        if !valid(scope) || !valid(package) {
            return None;
        }
        format!("{first}/{package}")
    } else {
        if !valid(first) {
            return None;
        }
        first.to_string()
    };
    if packages::is_builtin(&name) || !segments.all(valid) {
        return None;
    }
    let path = std::path::absolute(importer).ok()?;
    let dir = path.parent()?;
    if dir
        .ancestors()
        .any(|p| p.join("node_modules").join(&name).is_dir())
    {
        return None;
    }
    let commands: Vec<_> = managers(dir)
        .into_iter()
        .map(|manager| {
            let action = if manager == "npm" { "install" } else { "add" };
            format!("`{manager} {action} {name}`")
        })
        .collect();
    (!commands.is_empty()).then(|| format!("Install the missing package with {}", commands.join(" or ")))
}

pub(super) fn compile_hint(error: &mut CompileError) {
    if !error
        .help
        .as_deref()
        .is_some_and(|help| help.starts_with("no `node_modules/"))
    {
        return;
    }
    let Some((specifier, _)) = error
        .message
        .strip_prefix("Cannot find package '")
        .and_then(|s| s.split_once("' imported from "))
    else {
        return;
    };
    error.help = install_hint(specifier, Path::new(&error.source));
    if error.message.ends_with(" imported from  [ERR_MODULE_NOT_FOUND]") {
        error.message = format!("Cannot find package '{specifier}' [ERR_MODULE_NOT_FOUND]");
    }
}
