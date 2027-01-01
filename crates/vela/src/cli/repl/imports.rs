//! Suggestions for the open string in an import or require. Only replace
//! the last path segment so accepting a directory can immediately drill down.
use super::editor::Suggestions;

pub(super) fn complete(
    imports: &mut vela_front::lint::repl::ImportCompletions,
    before: &str,
    quote: char,
    prefix: &str,
    require: bool,
) -> Suggestions {
    let mut names = Vec::new();
    let mut start = before.len() - prefix.len();
    if prefix.starts_with("node:") {
        #[cfg(feature = "node")]
        for (name, _) in &vela_node::SOURCES {
            if name.starts_with(prefix) && !name.starts_with("node:internal/") {
                names.push((*name).to_owned());
            }
        }
    } else if (prefix.starts_with("./") || prefix.starts_with("../"))
        && let Some((parent, partial)) = prefix.rsplit_once('/')
    {
        start = before.len() - partial.len();
        let dir = parent
            .replace(&format!("\\{quote}"), &quote.to_string())
            .replace("\\\\", "\\");
        if let Ok(entries) = std::fs::read_dir(imports.directory().join(dir)) {
            for entry in entries.flatten() {
                let Ok(name) = entry.file_name().into_string() else {
                    continue;
                };
                if name.chars().any(char::is_control) || (name.starts_with('.') && !partial.starts_with('.'))
                {
                    continue;
                }
                let mut name = name.replace('\\', "\\\\").replace(quote, &format!("\\{quote}"));
                if quote == '`' {
                    name = name.replace("${", "\\${");
                }
                if !name.starts_with(partial) {
                    continue;
                }
                if entry.path().is_dir() {
                    name.push('/');
                }
                names.push(name);
            }
        }
    } else if !prefix.starts_with(['.', '/']) {
        names.extend(
            imports
                .package_names(prefix, require)
                .iter()
                .filter(|name| {
                    name.starts_with(prefix)
                        && !name.chars().any(char::is_control)
                        && !name.contains([quote, '\\'])
                        && !(quote == '`' && name.contains("${"))
                })
                .cloned(),
        );
    }
    names.sort_by(|a, b| b.ends_with('/').cmp(&a.ends_with('/')).then(a.cmp(b)));
    Suggestions {
        start,
        names,
        popup: true,
        owner: None,
    }
}
