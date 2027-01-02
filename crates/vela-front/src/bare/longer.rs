//! What TypeScript says in a few words, as what it stands for: `for (const x of values)` is a loop that counts, and
//! `const { x, y } = point` is two constants.

use super::*;
use swc_ecma_visit::{VisitMut, VisitMutWith};

/// Writes it out, all through a module.
#[derive(Default)]
pub(super) struct Longer {
    /// How many names it made, none of which the code can have.
    names: usize,
}

fn named(name: &str, span: Span) -> ast::Ident {
    ast::Ident { span, sym: name.into(), ..Default::default() }
}

fn constant(name: ast::Pat, init: ast::Expr, span: Span) -> ast::VarDeclarator {
    ast::VarDeclarator { span, name, init: Some(Box::new(init)), definite: false }
}

fn declared(kind: ast::VarDeclKind, decls: Vec<ast::VarDeclarator>, span: Span) -> ast::VarDecl {
    ast::VarDecl { span, kind, decls, ..Default::default() }
}

fn member(of: &ast::Expr, prop: ast::MemberProp, span: Span) -> ast::Expr {
    ast::Expr::Member(ast::MemberExpr { span, obj: Box::new(of.clone()), prop })
}

fn number(value: usize, span: Span) -> ast::Expr {
    ast::Expr::Lit(ast::Lit::Num(ast::Number { span, value: value as f64, raw: None }))
}

fn element(of: &ast::Expr, index: ast::Expr, span: Span) -> ast::Expr {
    member(of, ast::MemberProp::Computed(ast::ComputedPropName { span, expr: Box::new(index) }), span)
}

impl Longer {
    fn name(&mut self, span: Span) -> ast::Ident {
        self.names += 1;
        named(&format!("#{}", self.names), span)
    }

    /// `from`, when it has a name that is always its own, or a new name for it and what makes that.
    fn held(&mut self, from: &ast::Expr) -> (ast::Expr, Option<ast::VarDeclarator>) {
        if root(from).is_some() {
            return (unwrapped(from).clone(), None);
        }
        let name = self.name(from.span());
        (name.clone().into(), Some(constant(ast::Pat::Ident(name.into()), from.clone(), from.span())))
    }

    /// What `one` takes apart, as a constant for each part. `None`: it has what is not known here.
    fn parts(&mut self, one: &ast::VarDeclarator) -> Option<Vec<ast::VarDeclarator>> {
        let from = one.init.as_deref()?;
        let mut parts: Vec<(ast::Pat, ast::MemberProp)> = Vec::new();
        match &one.name {
            ast::Pat::Array(pattern) if pattern.type_ann.is_none() => {
                for (at, part) in pattern.elems.iter().enumerate() {
                    let Some(part) = part else { continue };
                    let span = part.span();
                    parts.push((part.clone(), ast::MemberProp::Computed(ast::ComputedPropName { span, expr: Box::new(number(at, span)) })));
                }
            }
            ast::Pat::Object(pattern) if pattern.type_ann.is_none() => {
                for part in &pattern.props {
                    parts.push(match part {
                        ast::ObjectPatProp::Assign(short) if short.value.is_none() => (ast::Pat::Ident(short.key.clone()), ast::MemberProp::Ident(ast::IdentName { span: short.key.id.span, sym: short.key.id.sym.clone() })),
                        ast::ObjectPatProp::KeyValue(pair) => (*pair.value.clone(), ast::MemberProp::Ident(pair.key.as_ident()?.clone())),
                        _ => return None,
                    });
                }
            }
            _ => return None,
        }
        // A default is for what is undefined, and nothing is here.
        if parts.iter().any(|(part, _)| !matches!(part, ast::Pat::Ident(_) | ast::Pat::Array(_) | ast::Pat::Object(_))) {
            return None;
        }
        let (from, made) = self.held(from);
        let mut all: Vec<ast::VarDeclarator> = made.into_iter().collect();
        for (part, prop) in parts {
            let span = part.span();
            let one = constant(part, member(&from, prop, span), span);
            if one.name.is_ident() {
                all.push(one);
            } else {
                all.extend(self.parts(&one)?);
            }
        }
        Some(all)
    }

    /// `for (const x of values)`, as a loop that counts.
    fn counted(&mut self, of: &ast::ForOfStmt, labels: &[ast::Ident]) -> Option<ast::Stmt> {
        let ast::ForHead::VarDecl(head) = &of.left else { return None };
        let [one] = &*head.decls else { return None };
        if of.is_await || head.kind == ast::VarDeclKind::Var {
            return None;
        }
        let span = of.right.span();
        let (from, made) = self.held(&of.right);
        let index = self.name(span);
        let first = ast::VarDeclarator { init: Some(Box::new(element(&from, index.clone().into(), span))), ..one.clone() };
        let body = ast::BlockStmt { span: of.span, stmts: vec![ast::Stmt::Decl(ast::Decl::Var(Box::new(declared(head.kind, vec![first], head.span)))), (*of.body).clone()], ..Default::default() };
        let length = member(&from, ast::MemberProp::Ident(ast::IdentName { span, sym: "length".into() }), span);
        let counts = ast::ForStmt {
            span: of.span,
            init: Some(ast::VarDeclOrExpr::VarDecl(Box::new(declared(ast::VarDeclKind::Let, vec![constant(ast::Pat::Ident(index.clone().into()), number(0, span), span)], span)))),
            test: Some(Box::new(ast::Expr::Bin(ast::BinExpr { span, op: ast::BinaryOp::Lt, left: Box::new(index.clone().into()), right: Box::new(length) }))),
            update: Some(Box::new(ast::Expr::Update(ast::UpdateExpr { span, op: ast::UpdateOp::PlusPlus, prefix: false, arg: Box::new(index.into()) }))),
            body: Box::new(ast::Stmt::Block(body)),
        };
        let counts = labels.iter().rev().fold(ast::Stmt::For(counts), |body, label| ast::Stmt::Labeled(ast::LabeledStmt { span: of.span, label: label.clone(), body: Box::new(body) }));
        let Some(made) = made else { return Some(counts) };
        let made = ast::Stmt::Decl(ast::Decl::Var(Box::new(declared(ast::VarDeclKind::Const, vec![made], span))));
        Some(ast::Stmt::Block(ast::BlockStmt { span: of.span, stmts: vec![made, counts], ..Default::default() }))
    }
}

impl VisitMut for Longer {
    fn visit_mut_stmt(&mut self, statement: &mut ast::Stmt) {
        let mut labels = Vec::new();
        let mut inner = &*statement;
        while let ast::Stmt::Labeled(labeled) = inner {
            labels.push(labeled.label.clone());
            inner = &labeled.body;
        }
        if let ast::Stmt::ForOf(of) = inner
            && let Some(counts) = self.counted(of, &labels)
        {
            *statement = counts;
        }
        statement.visit_mut_children_with(self);
    }
    fn visit_mut_var_decl(&mut self, declaration: &mut ast::VarDecl) {
        if declaration.kind != ast::VarDeclKind::Var && declaration.decls.iter().any(|one| !one.name.is_ident()) {
            let decls = std::mem::take(&mut declaration.decls);
            declaration.decls = decls.into_iter().flat_map(|one| self.parts(&one).unwrap_or_else(|| vec![one])).collect();
        }
        declaration.visit_mut_children_with(self);
    }
}
