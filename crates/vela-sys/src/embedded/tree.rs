//! A read-only tree of files in memory.

use super::application::File;
use std::collections::HashMap;
use std::path::{Component, Path};

/// As many links as a path may lead through, macOS's `MAXSYMLINKS`.
const MAX_LINKS: usize = 32;

#[derive(Clone, Copy, Debug)]
pub enum Entry<'t> {
    File(&'static [u8]),
    /// The names in it, sorted.
    Folder(&'t [&'static str]),
    /// To another path in the tree.
    Link(&'static str),
}

#[derive(Debug)]
enum Node {
    File(&'static [u8]),
    Folder(Vec<&'static str>),
    Link(&'static str),
}

/// By path from the root, which is `""`, with `/` between names.
#[derive(Debug)]
pub struct Tree {
    nodes: HashMap<&'static str, Node>,
}

impl Default for Tree {
    fn default() -> Self {
        Self { nodes: HashMap::from([("", Node::Folder(Vec::new()))]) }
    }
}

impl Tree {
    /// The tree of `files`, whose paths are clean ([clean]). Of two with one path the first stays.
    pub fn new(files: impl IntoIterator<Item = (&'static str, File<'static>)>) -> Self {
        let mut tree = Self::default();
        for (path, file) in files {
            if tree.nodes.contains_key(path) {
                continue;
            }
            tree.nodes.insert(path, match file {
                File::Content(content) => Node::File(content),
                File::Link(to) => Node::Link(to),
                File::Folder => Node::Folder(Vec::new()),
            });
            // Its folders, up to one that is known.
            let mut at = path;
            loop {
                let (folder, name) = at.rsplit_once('/').unwrap_or(("", at));
                let known = tree.nodes.contains_key(folder);
                if let Node::Folder(names) = tree.nodes.entry(folder).or_insert_with(|| Node::Folder(Vec::new())) {
                    names.push(name);
                }
                if known {
                    break;
                }
                at = folder;
            }
        }
        for node in tree.nodes.values_mut() {
            if let Node::Folder(names) = node {
                names.sort_unstable();
                names.dedup();
            }
        }
        tree
    }

    /// What is at `path`, and the path without links that leads to it. `follow`: whether a link
    /// that `path` itself names is followed.
    pub fn find(&self, path: &Path, follow: bool) -> Option<(String, Entry<'_>)> {
        let mut at = String::new();
        self.walk(path, follow, &mut at, &mut 0)?;
        let entry = match self.nodes.get(&*at)? {
            Node::File(content) => Entry::File(content),
            Node::Folder(names) => Entry::Folder(names),
            Node::Link(to) => Entry::Link(to),
        };
        Some((at, entry))
    }

    fn walk(&self, path: &Path, follow: bool, at: &mut String, links: &mut usize) -> Option<()> {
        let mut components = path.components().peekable();
        while let Some(component) = components.next() {
            match component {
                Component::Normal(name) => {
                    if !matches!(self.nodes.get(&**at)?, Node::Folder(_)) {
                        return None;
                    }
                    let folder = at.len();
                    if folder > 0 {
                        at.push('/');
                    }
                    at.push_str(name.to_str()?);
                    if let Node::Link(to) = self.nodes.get(&**at)?
                        && (follow || components.peek().is_some())
                    {
                        *links += 1;
                        if *links > MAX_LINKS {
                            return None;
                        }
                        at.clear();
                        self.walk(Path::new(to), true, at, links)?;
                    }
                }
                Component::ParentDir => {
                    // The one of the root is not in the tree.
                    if at.is_empty() {
                        return None;
                    }
                    at.truncate(at.rfind('/').unwrap_or(0));
                }
                Component::CurDir | Component::RootDir | Component::Prefix(_) => {}
            }
        }
        Some(())
    }
}

/// `path` as a tree has it: `/` between names, no `.` or `..`, not absolute.
pub fn clean(path: &str) -> String {
    let mut names: Vec<&str> = Vec::new();
    for name in path.split(['/', '\\']) {
        match name {
            "" | "." => {}
            ".." => {
                names.pop();
            }
            name => names.push(name),
        }
    }
    names.join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree() -> Tree {
        Tree::new([
            ("app/main.js", File::Content(b"main" as &[u8])),
            ("app/lib/a.js", File::Content(b"a")),
            ("app/node_modules/dep", File::Link("store/dep")),
            ("store/dep/index.js", File::Content(b"dep")),
            ("loop", File::Link("loop")),
            ("hollow", File::Folder),
        ])
    }

    fn real(path: &str) -> Option<String> {
        tree().find(Path::new(path), true).map(|(path, _)| path)
    }

    #[test]
    fn folders_are_known_by_what_they_hold() {
        let tree = tree();
        let Some((_, Entry::Folder(names))) = tree.find(Path::new(""), true) else { panic!("the root is a folder") };
        assert_eq!(names, ["app", "hollow", "loop", "store"]);
        let Some((_, Entry::Folder(names))) = tree.find(Path::new("app/"), true) else { panic!("it is a folder") };
        assert_eq!(names, ["lib", "main.js", "node_modules"]);
        assert!(matches!(tree.find(Path::new("hollow"), true), Some((_, Entry::Folder([])))));
    }

    #[test]
    fn links_are_followed() {
        assert_eq!(real("app/node_modules/dep/index.js").as_deref(), Some("store/dep/index.js"));
        assert_eq!(real("app/node_modules/dep/../dep").as_deref(), Some("store/dep"));
        assert!(matches!(tree().find(Path::new("app/node_modules/dep"), false), Some((_, Entry::Link("store/dep")))));
        assert_eq!(real("loop"), None);
    }

    #[test]
    fn what_is_not_there_is_not_found() {
        assert_eq!(real("app/lib/../main.js").as_deref(), Some("app/main.js"));
        for path in ["app/none.js", "app/main.js/x", "..", "app/../../app", "none/../app"] {
            assert_eq!(real(path), None, "{path}");
        }
        assert_eq!(clean("./a//b/../c.js"), "a/c.js");
        assert_eq!(clean("/a\\b"), "a/b");
    }
}
