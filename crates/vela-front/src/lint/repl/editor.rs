//! Static editor queries. Never lower or execute the unfinished input.
use super::*;
use swc_ecma_visit::{Visit, VisitWith};

// Parse a synthetic property in context, including inside assignments and calls.
pub fn receiver(text: &str, closers: &str) -> Option<Vec<String>> {
    struct Find {
        pos: usize,
        result: Option<Vec<String>>,
    }
    impl Visit for Find {
        fn visit_member_expr(&mut self, expr: &ast::MemberExpr) {
            if expr.prop.span().lo.0 as usize == self.pos {
                self.result = lookup(&expr.obj);
            } else {
                expr.visit_children_with(self);
            }
        }
    }
    let dot = if text.ends_with("?.") { "" } else { "." };
    let module = parse(&format!("{text}{dot}__vela_cursor{closers}"))?;
    let mut find = Find {
        pos: text.len() + dot.len() + 1,
        result: None,
    };
    module.visit_with(&mut find);
    find.result
}

fn lookup(expr: &ast::Expr) -> Option<Vec<String>> {
    use ast::{Expr, Lit};
    let class = match expr.unwrap_parens() {
        Expr::Array(_) => "Array",
        Expr::Lit(Lit::Str(_)) | Expr::Tpl(_) => "String",
        Expr::Lit(Lit::Num(_)) => "Number",
        Expr::Lit(Lit::Bool(_)) => "Boolean",
        Expr::Lit(Lit::BigInt(_)) => "BigInt",
        Expr::Lit(Lit::Regex(_)) => "RegExp",
        Expr::TsAs(a) => return lookup(&a.expr),
        Expr::TsNonNull(a) => return lookup(&a.expr),
        Expr::New(n) => {
            let mut names = path(&n.callee)?;
            names.push("prototype".into());
            return Some(names);
        }
        Expr::Member(m) => {
            let mut names = lookup(&m.obj)?;
            names.push(member_key(&m.prop)?);
            return Some(names);
        }
        Expr::OptChain(chain) => {
            let ast::OptChainBase::Member(m) = &*chain.base else {
                return None;
            };
            let mut names = lookup(&m.obj)?;
            names.push(member_key(&m.prop)?);
            return Some(names);
        }
        _ => return path(expr),
    };
    Some(vec![class.into(), "prototype".into()])
}

fn part(text: &str, node: &impl Spanned) -> String {
    let span = node.span();
    text.get(span.lo.0 as usize - 1..span.hi.0 as usize - 1)
        .unwrap_or_default()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn parameters(
    text: &str,
    params: &[impl Spanned],
    types: Option<&ast::TsTypeParamDecl>,
    ret: Option<&ast::TsTypeAnn>,
) -> String {
    let generic = types.map(|n| part(text, n)).unwrap_or_default();
    // `name: T = undefined` is how the built-ins write an optional parameter that
    // `length` does not count: shown as TypeScript declares it.
    let optional = |p: String| match p.strip_suffix(" = undefined").and_then(|p| p.split_once(": ")) {
        Some((name, ty)) => format!("{name}?: {}", ty.strip_suffix(" | undefined").unwrap_or(ty)),
        None => p,
    };
    let args = params
        .iter()
        .map(|p| optional(part(text, p)))
        .collect::<Vec<_>>()
        .join(", ");
    let result = ret.map(|r| part(text, r)).unwrap_or_default();
    format!("{generic}({args}){result}")
}

fn function(text: &str, f: &ast::Function) -> String {
    parameters(
        text,
        &f.params,
        f.type_params.as_deref(),
        f.return_type.as_deref(),
    )
}

fn method(prop: &ast::PropOrSpread) -> Option<&ast::MethodProp> {
    if let ast::PropOrSpread::Prop(prop) = prop
        && let ast::Prop::Method(m) = &**prop
    {
        return Some(m);
    }
    None
}

pub fn signature(source: &str) -> Option<String> {
    // A method needs an object literal around it. An arrow or ordinary
    // function only needs parentheses to be parsed as an expression.
    for text in [format!("({source})"), format!("({{{source}}})")] {
        let Some(module) = parse(&text) else { continue };
        let [ast::ModuleItem::Stmt(ast::Stmt::Expr(stmt))] = &module.body[..] else {
            continue;
        };
        match stmt.expr.unwrap_parens() {
            ast::Expr::Fn(f) => return Some(function(&text, &f.function)),
            ast::Expr::Arrow(f) => {
                return Some(parameters(
                    &text,
                    &f.params,
                    f.type_params.as_deref(),
                    f.return_type.as_deref(),
                ));
            }
            ast::Expr::Object(o) => return Some(function(&text, &method(o.props.first()?)?.function)),
            ast::Expr::Class(c) => {
                return c.class.body.iter().find_map(|m| match m {
                    ast::ClassMember::Constructor(c) => Some(parameters(&text, &c.params, None, None)),
                    _ => None,
                });
            }
            _ => {}
        }
    }
    None
}

// Built-ins deliberately hide their source from JS. Index their TypeScript
// declarations once, preserving the difference between static and instance methods.
pub fn builtin_signature(names: &[&str]) -> Option<String> {
    static INDEX: std::sync::OnceLock<HashMap<String, String>> = std::sync::OnceLock::new();
    let index = INDEX.get_or_init(|| {
        let mut index = HashMap::default();
        let Some(module) = parse(&PRELUDE_SOURCE) else {
            return index;
        };
        for item in &module.body {
            let ast::ModuleItem::Stmt(ast::Stmt::Decl(decl)) = item else {
                continue;
            };
            match decl {
                ast::Decl::Class(class) => {
                    let name = &class.ident.sym;
                    for item in &class.class.body {
                        match item {
                            ast::ClassMember::Constructor(c) => {
                                index.insert(
                                    name.to_string(),
                                    parameters(&PRELUDE_SOURCE, &c.params, None, None),
                                );
                            }
                            ast::ClassMember::Method(m) if let ast::PropName::Ident(key) = &m.key => {
                                let sep = if m.is_static { "." } else { ".prototype." };
                                index.insert(
                                    format!("{name}{sep}{}", key.sym),
                                    function(&PRELUDE_SOURCE, &m.function),
                                );
                            }
                            _ => {}
                        }
                    }
                }
                ast::Decl::Var(vars) => {
                    for var in &vars.decls {
                        if let ast::Pat::Ident(name) = &var.name
                            && let Some(ast::Expr::Object(obj)) = var.init.as_deref()
                        {
                            for m in obj.props.iter().filter_map(method) {
                                if let ast::PropName::Ident(key) = &m.key {
                                    index.insert(
                                        format!("{}.{}", name.sym, key.sym),
                                        function(&PRELUDE_SOURCE, &m.function),
                                    );
                                }
                            }
                        }
                    }
                }
                ast::Decl::Fn(f) => {
                    index.insert(f.ident.sym.to_string(), function(&PRELUDE_SOURCE, &f.function));
                }
                _ => {}
            }
        }
        index
    });
    index.get(&names.join(".")).cloned()
}
