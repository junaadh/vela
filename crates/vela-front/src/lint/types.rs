//! `mismatched-types`: a value that is certainly not of the type written for it. What is
//! not certain (a named type, a generic, an import, `null` and `undefined`) is not reported:
//! this is no type checker, and a warning must not be wrong.

use super::{Finding, Lint};
use rustc_hash::FxHashMap as HashMap;
use swc_common::Span;
use swc_ecma_ast as ast;
use swc_ecma_visit::{Visit, VisitWith};

/// A set of the kinds of value there are.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Kinds(u8);

impl Kinds {
    const NUMBER: Self = Self(1);
    const STRING: Self = Self(2);
    const BOOLEAN: Self = Self(4);
    const BIGINT: Self = Self(8);
    const SYMBOL: Self = Self(16);
    const NULLISH: Self = Self(32);
    /// Arrays, functions and other objects.
    const OBJECT: Self = Self(64);

    const NAMES: [(Self, &'static str); 7] = [
        (Self::NUMBER, "number"),
        (Self::STRING, "string"),
        (Self::BOOLEAN, "boolean"),
        (Self::BIGINT, "bigint"),
        (Self::SYMBOL, "symbol"),
        (Self::NULLISH, "undefined"),
        (Self::OBJECT, "object"),
    ];

    fn or(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    fn meets(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }

    fn is_one(self) -> bool {
        self.0.is_power_of_two()
    }

    fn shown(self) -> String {
        let names = Self::NAMES.iter().filter(|(kind, _)| self.meets(*kind)).map(|&(_, name)| name);
        names.collect::<Vec<_>>().join(" | ")
    }
}

/// The kinds of value `ty` takes. None when that cannot be told here.
fn annotated(ty: &ast::TsType) -> Option<Kinds> {
    use ast::TsKeywordTypeKind as Keyword;
    Some(match ty {
        ast::TsType::TsKeywordType(keyword) => match keyword.kind {
            Keyword::TsNumberKeyword => Kinds::NUMBER,
            Keyword::TsStringKeyword => Kinds::STRING,
            Keyword::TsBooleanKeyword => Kinds::BOOLEAN,
            Keyword::TsBigIntKeyword => Kinds::BIGINT,
            Keyword::TsSymbolKeyword => Kinds::SYMBOL,
            Keyword::TsObjectKeyword => Kinds::OBJECT,
            Keyword::TsVoidKeyword | Keyword::TsUndefinedKeyword | Keyword::TsNullKeyword => Kinds::NULLISH,
            _ => return None,
        },
        ast::TsType::TsLitType(literal) => match &literal.lit {
            ast::TsLit::Number(_) => Kinds::NUMBER,
            ast::TsLit::Str(_) | ast::TsLit::Tpl(_) => Kinds::STRING,
            ast::TsLit::Bool(_) => Kinds::BOOLEAN,
            ast::TsLit::BigInt(_) => Kinds::BIGINT,
        },
        ast::TsType::TsArrayType(_) | ast::TsType::TsTupleType(_) | ast::TsType::TsFnOrConstructorType(_) => Kinds::OBJECT,
        ast::TsType::TsParenthesizedType(inner) => annotated(&inner.type_ann)?,
        ast::TsType::TsUnionOrIntersectionType(ast::TsUnionOrIntersectionType::TsUnionType(union)) => {
            let mut kinds = Kinds(0);
            for ty in &union.types {
                kinds = kinds.or(annotated(ty)?);
            }
            kinds
        }
        _ => return None,
    })
}

fn annotation(written: Option<&ast::TsTypeAnn>) -> Option<Kinds> {
    annotated(&written?.type_ann)
}

/// A parameter as a caller sees it: its name and what it takes, when that is known.
type Param = Option<(String, Kinds)>;

/// What is declared of the file's names. A name declared twice is not certain: None.
#[derive(Default)]
struct Declared {
    values: HashMap<ast::Id, Option<Kinds>>,
    functions: HashMap<ast::Id, Option<Vec<Param>>>,
}

impl Declared {
    fn value(&mut self, name: &ast::Ident, kinds: Option<Kinds>) {
        self.values.entry(name.to_id()).and_modify(|known| *known = None).or_insert(kinds);
    }

    fn function<'p>(&mut self, name: &ast::Ident, params: Option<impl Iterator<Item = &'p ast::Pat>>) {
        let params = params.map(|params| params.map(param).collect());
        self.functions.entry(name.to_id()).and_modify(|known| *known = None).or_insert(params);
        self.value(name, None);
    }
}

fn param(pattern: &ast::Pat) -> Param {
    let (pattern, optional) = match pattern {
        ast::Pat::Assign(assign) => (&*assign.left, true),
        pattern => (pattern, false),
    };
    let binding = pattern.as_ident()?;
    let kinds = annotation(binding.type_ann.as_deref())?;
    let kinds = if optional || binding.id.optional { kinds.or(Kinds::NULLISH) } else { kinds };
    Some((binding.id.sym.to_string(), kinds))
}

impl Visit for Declared {
    fn visit_var_declarator(&mut self, declarator: &ast::VarDeclarator) {
        if let ast::Pat::Ident(binding) = &declarator.name {
            match declarator.init.as_deref() {
                Some(ast::Expr::Arrow(arrow)) if binding.type_ann.is_none() => {
                    self.function(&binding.id, Some(arrow.params.iter()));
                }
                _ => self.value(&binding.id, annotation(binding.type_ann.as_deref())),
            }
        }
        declarator.visit_children_with(self);
    }

    fn visit_fn_decl(&mut self, declaration: &ast::FnDecl) {
        let function = &declaration.function;
        // Overloads and ambient functions have no body.
        let params = function.body.is_some().then(|| function.params.iter().map(|param| &param.pat));
        self.function(&declaration.ident, params);
        function.visit_with(self);
    }

    fn visit_param(&mut self, param: &ast::Param) {
        self.bound(&param.pat);
        param.visit_children_with(self);
    }

    fn visit_arrow_expr(&mut self, arrow: &ast::ArrowExpr) {
        arrow.params.iter().for_each(|param| self.bound(param));
        arrow.visit_children_with(self);
    }
}

impl Declared {
    fn bound(&mut self, pattern: &ast::Pat) {
        let (pattern, defaulted) = match pattern {
            ast::Pat::Assign(assign) => (&*assign.left, true),
            pattern => (pattern, false),
        };
        if let ast::Pat::Ident(binding) = pattern {
            let known = annotation(binding.type_ann.as_deref()).filter(|_| defaulted || !binding.id.optional);
            self.value(&binding.id, known);
        }
    }
}

struct Mismatches<'f> {
    declared: Declared,
    findings: &'f mut Vec<Finding>,
    /// What the function around returns, when that is written and certain.
    returns: Option<Kinds>,
}

impl Mismatches<'_> {
    /// What `value` certainly is.
    fn kinds(&self, value: &ast::Expr) -> Option<Kinds> {
        use ast::BinaryOp as Op;
        Some(match value {
            ast::Expr::Lit(literal) => match literal {
                ast::Lit::Num(_) => Kinds::NUMBER,
                ast::Lit::Str(_) => Kinds::STRING,
                ast::Lit::Bool(_) => Kinds::BOOLEAN,
                ast::Lit::BigInt(_) => Kinds::BIGINT,
                ast::Lit::Regex(_) => Kinds::OBJECT,
                _ => return None,
            },
            ast::Expr::Tpl(_) => Kinds::STRING,
            ast::Expr::Array(_) | ast::Expr::Object(_) | ast::Expr::Arrow(_) | ast::Expr::Fn(_) => Kinds::OBJECT,
            ast::Expr::Paren(paren) => self.kinds(&paren.expr)?,
            ast::Expr::TsNonNull(inner) => self.kinds(&inner.expr)?,
            ast::Expr::TsSatisfies(inner) => self.kinds(&inner.expr)?,
            ast::Expr::TsAs(cast) => annotated(&cast.type_ann)?,
            // A union may have been narrowed on the way here.
            ast::Expr::Ident(name) => self.declared.values.get(&name.to_id()).copied()?.filter(|kinds| kinds.is_one())?,
            ast::Expr::Unary(unary) => match unary.op {
                ast::UnaryOp::Bang => Kinds::BOOLEAN,
                ast::UnaryOp::TypeOf => Kinds::STRING,
                ast::UnaryOp::Plus => Kinds::NUMBER,
                ast::UnaryOp::Minus => self.kinds(&unary.arg).filter(|&kinds| kinds == Kinds::NUMBER || kinds == Kinds::BIGINT)?,
                _ => return None,
            },
            ast::Expr::Cond(cond) => self.kinds(&cond.cons)?.or(self.kinds(&cond.alt)?),
            ast::Expr::Bin(binary) => match binary.op {
                Op::EqEq | Op::NotEq | Op::EqEqEq | Op::NotEqEq | Op::Lt | Op::LtEq | Op::Gt | Op::GtEq | Op::In | Op::InstanceOf => {
                    Kinds::BOOLEAN
                }
                Op::Add | Op::Sub | Op::Mul | Op::Div | Op::Mod | Op::Exp => {
                    let (left, right) = (self.kinds(&binary.left), self.kinds(&binary.right));
                    let is = |kind| left == Some(kind) && right == Some(kind);
                    if binary.op == Op::Add && (left == Some(Kinds::STRING) || right == Some(Kinds::STRING)) {
                        Kinds::STRING
                    } else if is(Kinds::NUMBER) {
                        Kinds::NUMBER
                    } else if is(Kinds::BIGINT) {
                        Kinds::BIGINT
                    } else {
                        return None;
                    }
                }
                _ => return None,
            },
            _ => return None,
        })
    }

    /// Reports `value` where `wanted` is written, when no part of it can be right.
    fn check(&mut self, wanted: Option<Kinds>, value: &ast::Expr, what: impl FnOnce(String) -> String) {
        if let Some(wanted) = wanted
            && let Some(found) = self.kinds(value)
            && !wanted.meets(found)
        {
            self.report(value_span(value), wanted, found, what);
        }
    }

    fn report(&mut self, span: Span, wanted: Kinds, found: Kinds, what: impl FnOnce(String) -> String) {
        let shown = wanted.shown();
        self.findings.push(Finding {
            lint: Lint::MismatchedTypes,
            span,
            message: format!("expected `{shown}`, found `{}`", found.shown()),
            help: Some(what(shown)),
        });
    }

    fn in_function(&mut self, returns: Option<Kinds>, body: impl FnOnce(&mut Self)) {
        let outer = std::mem::replace(&mut self.returns, returns);
        body(self);
        self.returns = outer;
    }

    fn returned(&mut self, value: &ast::Expr) {
        self.check(self.returns, value, |wanted| format!("the function is declared to return `{wanted}`"));
    }
}

fn value_span(value: &ast::Expr) -> Span {
    use swc_common::Spanned;
    value.span()
}

impl Visit for Mismatches<'_> {
    fn visit_ts_type(&mut self, _: &ast::TsType) {}

    fn visit_var_declarator(&mut self, declarator: &ast::VarDeclarator) {
        if let (ast::Pat::Ident(binding), Some(init)) = (&declarator.name, &declarator.init) {
            let name = &binding.id.sym;
            self.check(annotation(binding.type_ann.as_deref()), init, |wanted| format!("`{name}` is declared as `{wanted}`"));
        }
        declarator.visit_children_with(self);
    }

    fn visit_class_prop(&mut self, prop: &ast::ClassProp) {
        if let Some(value) = &prop.value {
            self.check(annotation(prop.type_ann.as_deref()), value, |wanted| format!("the field is declared as `{wanted}`"));
        }
        prop.visit_children_with(self);
    }

    fn visit_assign_pat(&mut self, assign: &ast::AssignPat) {
        if let ast::Pat::Ident(binding) = &*assign.left {
            let name = &binding.id.sym;
            self.check(annotation(binding.type_ann.as_deref()), &assign.right, |wanted| {
                format!("`{name}` is declared as `{wanted}`")
            });
        }
        assign.visit_children_with(self);
    }

    fn visit_assign_expr(&mut self, assign: &ast::AssignExpr) {
        if assign.op == ast::AssignOp::Assign
            && let ast::AssignTarget::Simple(ast::SimpleAssignTarget::Ident(target)) = &assign.left
        {
            let name = &target.id.sym;
            let wanted = self.declared.values.get(&target.id.to_id()).copied().flatten();
            self.check(wanted, &assign.right, |wanted| format!("`{name}` is declared as `{wanted}`"));
        }
        assign.visit_children_with(self);
    }

    fn visit_call_expr(&mut self, call: &ast::CallExpr) {
        if let ast::Callee::Expr(callee) = &call.callee
            && let ast::Expr::Ident(callee) = &**callee
            && let Some(Some(params)) = self.declared.functions.get(&callee.to_id()).cloned()
        {
            // After a spread, which argument is which is not known.
            for (arg, param) in call.args.iter().take_while(|arg| arg.spread.is_none()).zip(params) {
                if let Some((name, wanted)) = param {
                    self.check(Some(wanted), &arg.expr, |_| {
                        format!("the parameter `{name}` of `{}` is declared so", callee.sym)
                    });
                }
            }
        }
        call.visit_children_with(self);
    }

    fn visit_function(&mut self, function: &ast::Function) {
        let plain = !function.is_async && !function.is_generator;
        let returns = annotation(function.return_type.as_deref()).filter(|_| plain);
        self.in_function(returns, |this| function.visit_children_with(this));
    }

    fn visit_constructor(&mut self, constructor: &ast::Constructor) {
        self.in_function(None, |this| constructor.visit_children_with(this));
    }

    fn visit_arrow_expr(&mut self, arrow: &ast::ArrowExpr) {
        let returns = annotation(arrow.return_type.as_deref()).filter(|_| !arrow.is_async);
        self.in_function(returns, |this| {
            if let ast::ArrowFunctionBody::Expr(value) = &*arrow.body {
                this.returned(value);
            }
            arrow.visit_children_with(this);
        });
    }

    fn visit_return_stmt(&mut self, statement: &ast::ReturnStmt) {
        if let Some(value) = &statement.arg {
            self.returned(value);
        }
        statement.visit_children_with(self);
    }
}

/// Reports every certain mismatch in `module`, whose names swc's resolver has marked.
pub(super) fn check(module: &ast::Module, findings: &mut Vec<Finding>) {
    let mut declared = Declared::default();
    module.visit_with(&mut declared);
    module.visit_with(&mut Mismatches { declared, findings, returns: None });
}
