//! Types written in JSDoc comments in JavaScript (`@param {number} x`, `@type {string}`),
//! read as type evidence the way a `.d.ts` gives it. JSDoc may be wrong, which costs
//! nothing but speed: evidence only picks a typed copy behind a guard. So only plain
//! `number`, `string` and `boolean` count (and `Number`, `String`, `Boolean`, which
//! TypeScript reads as those in JSDoc); anything optional, nullable or a union gives none.

use swc_common::comments::{CommentKind, Comments, SingleThreadedComments};
use swc_common::{BytePos, DUMMY_SP, Spanned};
use swc_ecma_ast as ast;
use swc_ecma_visit::{VisitMut, VisitMutWith};

/// Annotates the functions and variables in `module` (JavaScript) that JSDoc types.
pub(crate) fn apply(module: &mut ast::Module, comments: &SingleThreadedComments) {
    // Most files have no tag with a type: nothing to walk for.
    let typed = comments.borrow_all().0.values().flatten().any(|comment| {
        comment.kind == CommentKind::Block && comment.text.starts_with('*') && comment.text.contains('@') && comment.text.contains('{')
    });
    if typed {
        module.visit_mut_with(&mut Reader { comments });
    }
}

#[derive(Default)]
struct Tags {
    /// `@param {type} name`, by name.
    params: Vec<(String, ast::TsKeywordTypeKind)>,
    /// `@type {type}`.
    ty: Option<ast::TsKeywordTypeKind>,
}

struct Reader<'a> {
    comments: &'a SingleThreadedComments,
}

impl Reader<'_> {
    fn tags(&self, at: BytePos) -> Tags {
        let mut tags = Tags::default();
        for comment in self.comments.get_leading(at).unwrap_or_default() {
            if comment.kind == CommentKind::Block && comment.text.starts_with('*') {
                read(&comment.text, &mut tags);
            }
        }
        tags
    }

    fn function<'p>(&self, tags: &Tags, params: impl Iterator<Item = &'p mut ast::Pat>) {
        for param in params {
            let ast::Pat::Ident(binding) = param else {
                continue;
            };
            let inline = self.tags(binding.span.lo).ty;
            let named = tags
                .params
                .iter()
                .find(|(name, _)| *name == *binding.id.sym)
                .map(|(_, kind)| *kind);
            if let Some(kind) = inline.or(named) {
                annotate(binding, kind);
            }
        }
    }

    /// A function-valued expression `tags` describe.
    fn value(&self, tags: &Tags, value: &mut ast::Expr) {
        match value {
            ast::Expr::Fn(function) => self.function(
                tags,
                function
                    .function
                    .params
                    .iter_mut()
                    .map(|param| &mut param.pat),
            ),
            ast::Expr::Arrow(arrow) => self.function(tags, arrow.params.iter_mut()),
            ast::Expr::Paren(inner) => self.value(tags, &mut inner.expr),
            _ => {}
        }
    }

    fn declaration(&self, tags: &Tags, declaration: &mut ast::Decl) {
        match declaration {
            ast::Decl::Fn(function) => {
                self.function(
                    tags,
                    function
                        .function
                        .params
                        .iter_mut()
                        .map(|param| &mut param.pat),
                );
            }
            ast::Decl::Var(var) => {
                for item in &mut var.decls {
                    if let (ast::Pat::Ident(binding), Some(kind)) = (&mut item.name, tags.ty) {
                        annotate(binding, kind);
                    }
                    if let Some(init) = item.init.as_deref_mut() {
                        self.value(tags, init);
                    }
                }
            }
            _ => {}
        }
    }
}

impl VisitMut for Reader<'_> {
    fn visit_mut_module_item(&mut self, item: &mut ast::ModuleItem) {
        let tags = self.tags(item.span().lo);
        match item {
            ast::ModuleItem::ModuleDecl(ast::ModuleDecl::ExportDecl(export)) => {
                self.declaration(&tags, &mut export.decl)
            }
            ast::ModuleItem::ModuleDecl(ast::ModuleDecl::ExportDefaultExpr(export)) => {
                self.value(&tags, &mut export.expr)
            }
            _ => {}
        }
        item.visit_mut_children_with(self);
    }

    fn visit_mut_stmt(&mut self, statement: &mut ast::Stmt) {
        let tags = self.tags(statement.span().lo);
        match statement {
            ast::Stmt::Decl(declaration) => self.declaration(&tags, declaration),
            ast::Stmt::Expr(expression) => {
                if let ast::Expr::Assign(assign) = &mut *expression.expr {
                    self.value(&tags, &mut assign.right);
                }
            }
            _ => {}
        }
        statement.visit_mut_children_with(self);
    }

    fn visit_mut_class_method(&mut self, method: &mut ast::ClassMethod) {
        let tags = self.tags(method.span.lo);
        self.function(
            &tags,
            method
                .function
                .params
                .iter_mut()
                .map(|param| &mut param.pat),
        );
        method.visit_mut_children_with(self);
    }

    fn visit_mut_constructor(&mut self, constructor: &mut ast::Constructor) {
        let tags = self.tags(constructor.span.lo);
        let params = constructor
            .params
            .iter_mut()
            .filter_map(|param| match param {
                ast::ParamOrTsParamProp::Param(param) => Some(&mut param.pat),
                ast::ParamOrTsParamProp::TsParamProp(_) => None,
            });
        self.function(&tags, params);
        constructor.visit_mut_children_with(self);
    }

    fn visit_mut_prop(&mut self, prop: &mut ast::Prop) {
        match prop {
            ast::Prop::KeyValue(pair) => {
                let tags = self.tags(pair.key.span().lo);
                self.value(&tags, &mut pair.value);
            }
            ast::Prop::Method(method) => {
                let tags = self.tags(method.key.span().lo);
                self.function(
                    &tags,
                    method
                        .function
                        .params
                        .iter_mut()
                        .map(|param| &mut param.pat),
                );
            }
            _ => {}
        }
        prop.visit_mut_children_with(self);
    }

    fn visit_mut_expr(&mut self, expression: &mut ast::Expr) {
        if matches!(expression, ast::Expr::Fn(_) | ast::Expr::Arrow(_)) {
            let tags = self.tags(expression.span().lo);
            self.value(&tags, expression);
        }
        expression.visit_mut_children_with(self);
    }
}

pub(crate) fn annotate(binding: &mut ast::BindingIdent, kind: ast::TsKeywordTypeKind) {
    if binding.type_ann.is_none() {
        binding.type_ann = Some(Box::new(ast::TsTypeAnn {
            span: DUMMY_SP,
            type_ann: Box::new(ast::TsType::TsKeywordType(ast::TsKeywordType {
                span: DUMMY_SP,
                kind,
            })),
        }));
    }
}

/// The `@param` and `@type` tags of one JSDoc comment's text (after `/*`).
fn read(text: &str, tags: &mut Tags) {
    let mut rest = text;
    while let Some(at) = rest.find('@') {
        rest = &rest[at + 1..];
        let name_end = rest
            .find(|c: char| !c.is_ascii_alphanumeric())
            .unwrap_or(rest.len());
        let tag = &rest[..name_end];
        rest = rest[name_end..].trim_start_matches([' ', '\t', '*']);
        let Some(ty) = braced(rest) else { continue };
        rest = rest[ty.len() + 2..].trim_start_matches([' ', '\t']);
        let kind = keyword(ty);
        match tag {
            "type" => tags.ty = kind,
            "param" | "arg" | "argument" => {
                // `[name]` is optional: no evidence.
                let name_end = rest
                    .find(|c: char| !(c.is_alphanumeric() || c == '_' || c == '$'))
                    .unwrap_or(rest.len());
                if let Some(kind) = kind
                    && name_end > 0
                {
                    tags.params.push((rest[..name_end].to_string(), kind));
                }
            }
            _ => {}
        }
    }
}

/// The text inside `{...}` at the start of `text`, braces balanced.
fn braced(text: &str) -> Option<&str> {
    let inner = text.strip_prefix('{')?;
    let mut depth = 1;
    for (at, c) in inner.char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(&inner[..at]);
                }
            }
            _ => {}
        }
    }
    None
}

fn keyword(ty: &str) -> Option<ast::TsKeywordTypeKind> {
    let mut ty = ty.trim().trim_start_matches('!');
    while let Some(inner) = ty.strip_prefix('(').and_then(|ty| ty.strip_suffix(')')) {
        ty = inner.trim();
    }
    match ty {
        "number" | "Number" => Some(ast::TsKeywordTypeKind::TsNumberKeyword),
        "string" | "String" => Some(ast::TsKeywordTypeKind::TsStringKeyword),
        "boolean" | "Boolean" => Some(ast::TsKeywordTypeKind::TsBooleanKeyword),
        _ => None,
    }
}
