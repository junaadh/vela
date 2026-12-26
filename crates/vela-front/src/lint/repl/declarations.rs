//! Keep the type names and documentation that TypeScript erases before execution.
use super::*;
use swc_common::comments::{CommentKind, Comments, SingleThreadedComments};

#[derive(Default)]
pub struct Declarations {
    pending: Option<String>,
    pub types: HashSet<String>,
    pub docs: std::collections::HashMap<String, String>,
    // Local binding -> (module, original name). A namespace has no original name.
    pub imports: HashMap<String, (String, Option<String>)>,
}

fn summary(comments: &SingleThreadedComments, at: BytePos) -> Option<String> {
    let comments = comments.get_leading(at)?;
    let doc = comments.last()?;
    if doc.kind != CommentKind::Block {
        return None;
    }
    let text = doc.text.strip_prefix('*')?;
    let summary = text
        .lines()
        .map(|line| line.trim().trim_start_matches('*').trim())
        .map(|line| line.strip_prefix("@description ").unwrap_or(line))
        .skip_while(|line| line.is_empty())
        .take_while(|line| !line.is_empty() && !line.starts_with('@'))
        .flat_map(str::split_whitespace)
        .collect::<Vec<_>>()
        .join(" ");
    (!summary.is_empty()).then_some(summary)
}

impl Declarations {
    pub fn record(&mut self, text: &str) {
        // A standalone documentation block may be submitted on the line
        // immediately before its declaration.
        let trimmed = text.trim();
        if trimmed.starts_with("/**") && trimmed.find("*/") == Some(trimmed.len() - 2) {
            self.pending = Some(trimmed.to_owned());
            return;
        }
        let joined = self.pending.take().map(|doc| format!("{doc}\n{text}"));
        let text = joined.as_deref().unwrap_or(text);
        let comments = SingleThreadedComments::default();
        let Some(module) = parse_with_comments(text, Some(&comments)) else {
            return;
        };
        let mut aliases = Vec::new();
        for item in &module.body {
            use ast::{Decl, ModuleDecl, ModuleItem};
            let decl = match item {
                ModuleItem::Stmt(ast::Stmt::Decl(decl)) => decl,
                ModuleItem::ModuleDecl(ModuleDecl::ExportDecl(export)) => &export.decl,
                ModuleItem::ModuleDecl(ModuleDecl::ExportNamed(export)) => {
                    for spec in &export.specifiers {
                        if let ast::ExportSpecifier::Named(n) = spec
                            && let Some(alias) = n.exported.as_ref().and_then(export_name)
                            && let Some(name) = export_name(&n.orig)
                        {
                            aliases.push((alias, name));
                        }
                    }
                    continue;
                }
                ModuleItem::ModuleDecl(ModuleDecl::Import(import)) => {
                    let Some(src) = import.src.value.as_str() else {
                        continue;
                    };
                    for spec in &import.specifiers {
                        let local = spec.local().sym.to_string();
                        if import.type_only || spec.is_type_only() {
                            self.types.insert(local);
                            continue;
                        }
                        let original = match spec {
                            ast::ImportSpecifier::Named(n) => Some(
                                n.imported
                                    .as_ref()
                                    .and_then(export_name)
                                    .unwrap_or(&local)
                                    .to_owned(),
                            ),
                            _ => None,
                        };
                        self.imports.insert(local, (src.to_owned(), original));
                    }
                    continue;
                }
                _ => continue,
            };
            let doc = summary(&comments, item.span().lo);
            let mut add = |id: &ast::Ident, is_type: bool| {
                let key = id.sym.to_string();
                if is_type {
                    self.types.insert(key.clone());
                }
                if let Some(doc) = &doc {
                    self.docs.insert(key, doc.clone());
                } else {
                    self.docs.remove(&key);
                }
            };
            match decl {
                Decl::TsInterface(t) => add(&t.id, true),
                Decl::TsTypeAlias(t) => add(&t.id, true),
                Decl::TsEnum(t) => add(&t.id, true),
                Decl::Fn(f) => add(&f.ident, false),
                Decl::Class(c) => {
                    add(&c.ident, true);
                    for m in &c.class.body {
                        if let ast::ClassMember::Method(m) = m
                            && let ast::PropName::Ident(key) = &m.key
                            && let Some(doc) = summary(&comments, m.span.lo)
                        {
                            let sep = if m.is_static { "." } else { ".prototype." };
                            self.docs.insert(format!("{}{sep}{}", c.ident.sym, key.sym), doc);
                        }
                    }
                }
                Decl::Var(v) => {
                    for var in &v.decls {
                        for id in super::super::pattern_names(&var.name) {
                            add(id, false);
                        }
                    }
                }
                _ => {}
            }
        }
        for (alias, name) in aliases {
            if let Some(doc) = self.docs.get(name).cloned() {
                self.docs.insert(alias.into(), doc);
            }
        }
    }
}
