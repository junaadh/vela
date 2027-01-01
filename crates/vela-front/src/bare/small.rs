//! What functions do for those that call them: a small one is put in the place of its calls, so that a loop sees
//! the arrays in it, and of the others it is known which fields they can change.

use super::*;
use swc_ecma_visit::{VisitMut, VisitMutWith};

/// The expressions that a small function has at most.
const SMALL: usize = 60;
/// And what is put into another one.
const MOST: usize = 4000;

/// A function that is one expression, when it is seen so.
struct Small {
    module: usize,
    parameters: Vec<(String, Type)>,
    code: ast::Expr,
    /// It gives an element or a field a value, and has none itself.
    acts: bool,
    /// What it has of its module.
    free: HashSet<String>,
    /// It has names of its module, which another does not have.
    own: bool,
    /// It calls functions.
    calls: bool,
    /// All of it is done in each call.
    steady: bool,
    size: usize,
}

/// What there is in an expression.
#[derive(Default)]
struct Look {
    names: Vec<String>,
    /// Types that the code names.
    types: bool,
    calls: bool,
    choices: bool,
    /// It changes something, or is none of what is known here.
    acts: bool,
    elements: bool,
    divides: bool,
    fields: bool,
    size: usize,
}

impl Look {
    fn at(expression: &ast::Expr) -> Self {
        let mut look = Look::default();
        expression.visit_with(&mut look);
        look
    }

    fn uses(&self, name: &str) -> usize {
        self.names.iter().filter(|known| *known == name).count()
    }
}

impl Visit for Look {
    fn visit_expr(&mut self, expression: &ast::Expr) {
        self.size += 1;
        match expression {
            ast::Expr::Ident(name) => self.names.push(name.sym.to_string()),
            ast::Expr::This(_) => self.names.push("this".into()),
            ast::Expr::Call(call) => self.calls |= !is_known(call),
            ast::Expr::Cond(_) => self.choices = true,
            ast::Expr::Bin(binary) => match binary.op {
                ast::BinaryOp::LogicalAnd | ast::BinaryOp::LogicalOr => self.choices = true,
                ast::BinaryOp::Div | ast::BinaryOp::Mod => self.divides = true,
                _ => {}
            },
            ast::Expr::Member(member) => match member.prop {
                ast::MemberProp::Computed(_) => self.elements = true,
                _ => self.fields = true,
            },
            ast::Expr::TsAs(cast) => self.types |= !is_made(&cast.type_ann),
            ast::Expr::Lit(_) | ast::Expr::Paren(_) | ast::Expr::TsNonNull(_) | ast::Expr::Unary(_) => {}
            _ => self.acts = true,
        }
        expression.visit_children_with(self);
    }
    fn visit_ts_type(&mut self, _: &ast::TsType) {}
}

/// Whether `call` is of a function that JavaScript has, which changes nothing.
fn is_known(call: &ast::CallExpr) -> bool {
    match call.callee.as_expr().map(|callee| &**callee) {
        Some(ast::Expr::Member(member)) => member.obj.as_ident().is_some_and(|name| matches!(&*name.sym, "Math" | "BigInt")),
        _ => false,
    }
}

/// Whether the type is one that [as_type] made.
fn is_made(of: &ast::TsType) -> bool {
    of.as_ts_type_ref().and_then(|of| of.type_name.as_ident()).is_some_and(|name| name.sym.starts_with('#'))
}

/// `expression as of`, where the type has to be shown. `None`: it has no name of its own.
fn as_type(expression: ast::Expr, of: Type) -> Option<ast::Expr> {
    let name = match of {
        Type::Whole(whole) => whole.name(),
        Type::F32 => "f32",
        Type::F64 | Type::Bool => return Some(expression),
        _ => return None,
    };
    let span = expression.span();
    let name = ast::Ident { span, sym: format!("#{name}").into(), ..Default::default() };
    let of = ast::TsType::TsTypeRef(ast::TsTypeRef { span, type_name: ast::TsEntityName::Ident(name), type_params: None });
    Some(ast::Expr::TsAs(ast::TsAsExpr { span, expr: Box::new(expression), type_ann: Box::new(of) }))
}

/// Puts expressions in the place of names.
struct Put<'a>(&'a HashMap<String, ast::Expr>);

impl VisitMut for Put<'_> {
    fn visit_mut_expr(&mut self, expression: &mut ast::Expr) {
        let name = match expression {
            ast::Expr::Ident(name) => &*name.sym,
            ast::Expr::This(_) => "this",
            _ => return expression.visit_mut_children_with(self),
        };
        if let Some(value) = self.0.get(name) {
            let simple = matches!(value, ast::Expr::Ident(_) | ast::Expr::This(_) | ast::Expr::Member(_) | ast::Expr::Lit(_));
            *expression = if simple { value.clone() } else { ast::Expr::Paren(ast::ParenExpr { span: value.span(), expr: Box::new(value.clone()) }) };
        }
    }
    fn visit_mut_ts_type(&mut self, _: &mut ast::TsType) {}
}

/// The names that are declared in a function.
#[derive(Default)]
struct Declared(HashSet<String>);

impl Visit for Declared {
    fn visit_var_declarator(&mut self, one: &ast::VarDeclarator) {
        self.0.extend(one.name.as_ident().map(|name| name.sym.to_string()));
        one.visit_children_with(self);
    }
}

/// Puts small functions in the place of their calls in one function.
struct Calls<'a, 'b> {
    program: &'a Program<'b>,
    small: &'a [Option<Small>],
    module: usize,
    function: usize,
    declared: HashSet<String>,
    put: usize,
}

impl Calls<'_, '_> {
    /// What does the same as `call`.
    fn instead(&mut self, call: &ast::CallExpr, acts: bool) -> Option<ast::Expr> {
        let callee = call.callee.as_expr()?;
        let (function, receiver) = match &**callee {
            ast::Expr::Ident(name) if !self.declared.contains(&*name.sym) => (self.program.function_of(self.module, &name.sym)?, None),
            ast::Expr::Member(member) if !is_known(call) => {
                root(&member.obj)?;
                let [function] = *self.program.methods(&member.prop.as_ident()?.sym) else { return None };
                (function, Some(unwrapped(&member.obj).clone()))
            }
            _ => return None,
        };
        let small = self.small[function].as_ref().filter(|small| small.acts == acts && function != self.function)?;
        if (small.own && small.module != self.module) || small.free.iter().any(|name| self.declared.contains(name)) || self.put + small.size > MOST {
            return None;
        }
        let values = receiver.into_iter().map(Ok).chain(call.args.iter().map(|argument| if argument.spread.is_some() { Err(()) } else { Ok((*argument.expr).clone()) }));
        let values: Vec<ast::Expr> = values.collect::<std::result::Result<_, _>>().ok()?;
        if values.len() != small.parameters.len() {
            return None;
        }
        let look = Look::at(&small.code);
        let mut given = HashMap::default();
        for ((name, of), value) in small.parameters.iter().zip(values) {
            let value = match of {
                // What has a name that is always its own.
                Type::Object(_) => Some(unwrapped(&value).clone()).filter(|value| root(value).is_some())?,
                Type::Array(_) => Some(value).filter(ast::Expr::is_ident)?,
                _ => {
                    let it = Look::at(&value);
                    // It is made when it is used: that has to be each time, once, and before anything is changed.
                    let once = small.steady && !small.calls && look.uses(name) == 1;
                    let same = !(it.elements || it.divides || it.choices || it.fields && small.calls) && !matches!(value, ast::Expr::Call(_));
                    if it.calls || it.acts || !(same || once) {
                        return None;
                    }
                    as_type(value, *of)?
                }
            };
            given.insert(name.clone(), value);
        }
        let mut code = small.code.clone();
        code.visit_mut_with(&mut Put(&given));
        self.put += Look::at(&code).size;
        Some(code)
    }
}

impl VisitMut for Calls<'_, '_> {
    fn visit_mut_stmt(&mut self, statement: &mut ast::Stmt) {
        statement.visit_mut_children_with(self);
        if let ast::Stmt::Expr(ast::ExprStmt { expr, .. }) = statement
            && let ast::Expr::Call(call) = &**expr
            && let Some(code) = self.instead(call, true)
        {
            **expr = code;
        }
    }
    fn visit_mut_expr(&mut self, expression: &mut ast::Expr) {
        expression.visit_mut_children_with(self);
        if let ast::Expr::Call(call) = expression
            && let Some(code) = self.instead(call, false)
        {
            *expression = ast::Expr::Paren(ast::ParenExpr { span: call.span, expr: Box::new(code) });
        }
    }
}

impl Program<'_> {
    /// The function that `name` is in `module`.
    fn function_of(&self, module: usize, name: &str) -> Option<usize> {
        let (module, name) = self.named(module, name, 0)?;
        self.modules[module].functions.get(&name).copied()
    }

    /// The methods of this name, of all classes.
    fn methods(&self, name: &str) -> Vec<usize> {
        self.classes.iter().filter_map(|class| class.methods.get(name).copied()).collect()
    }

    /// Puts the small functions in the place of their calls. Whether there was one.
    pub(super) fn put_small(&mut self) -> bool {
        let small: Vec<Option<Small>> = (0..self.functions.len()).map(|function| self.small(function)).collect();
        let mut any = false;
        for function in 0..self.functions.len() {
            let mut body = self.functions[function].body.clone();
            let mut declared = Declared(self.functions[function].parameters.iter().map(|(name, ..)| name.clone()).collect());
            if let Body::Block(statements, _) = &body {
                statements.visit_with(&mut declared);
            }
            let mut calls = Calls { program: self, small: &small, module: self.functions[function].module, function, declared: declared.0, put: 0 };
            // What was put there can have calls too.
            for _ in 0..3 {
                let before = calls.put;
                match &mut body {
                    Body::Block(statements, _) => statements.visit_mut_with(&mut calls),
                    Body::Expression(expression) => expression.visit_mut_with(&mut calls),
                    Body::Elsewhere => {}
                }
                if calls.put == before {
                    break;
                }
            }
            if calls.put > 0 {
                self.functions[function].body = body;
                any = true;
            }
        }
        any
    }

    fn small(&mut self, function: usize) -> Option<Small> {
        let Function { module, parameters, result, body, .. } = &self.functions[function];
        let (module, result, body) = (*module, *result, body.clone());
        let parameters: Vec<(String, Type)> = parameters.iter().map(|(name, of, _)| (name.clone(), *of)).collect();
        let (code, acts) = match body {
            Body::Expression(expression) if result != Type::Void => (as_type(*expression, result)?, false),
            Body::Block(statements, _) if result == Type::Void => match &*statements {
                [ast::Stmt::Expr(ast::ExprStmt { expr, .. })] => {
                    let ast::Expr::Assign(assign) = &**expr else { return None };
                    let ast::AssignTarget::Simple(ast::SimpleAssignTarget::Member(_)) = &assign.left else { return None };
                    if Look::at(&assign.right).acts {
                        return None;
                    }
                    ((**expr).clone(), true)
                }
                _ => return None,
            },
            Body::Block(statements, _) => {
                let mut known = HashMap::default();
                (self.valued(module, &statements, result, &parameters, &mut known)?, false)
            }
            _ => return None,
        };
        let look = Look::at(&code);
        if look.size > SMALL || (look.acts && !acts) {
            return None;
        }
        let free: HashSet<String> = look.names.iter().filter(|name| !parameters.iter().any(|(known, _)| known == *name)).cloned().collect();
        let own = look.types || free.iter().any(|name| !matches!(name.as_str(), "Math" | "BigInt" | "Number" | "NaN" | "Infinity") || self.named(module, name, 0).is_some());
        Some(Small { module, parameters, acts, free, own, calls: look.calls, steady: !look.choices, size: look.size, code })
    }

    /// The value that statements return, as one expression.
    fn valued(&mut self, module: usize, statements: &[ast::Stmt], result: Type, parameters: &[(String, Type)], known: &mut HashMap<String, ast::Expr>) -> Option<ast::Expr> {
        let (first, rest) = statements.split_first()?;
        match first {
            ast::Stmt::Return(back) => {
                let mut value = (**back.arg.as_ref()?).clone();
                value.visit_mut_with(&mut Put(known));
                as_type(value, result)
            }
            ast::Stmt::Block(block) if rest.is_empty() => self.valued(module, &block.stmts, result, parameters, known),
            ast::Stmt::If(branch) => {
                let mut test = (*branch.test).clone();
                test.visit_mut_with(&mut Put(known));
                let cons = self.valued(module, std::slice::from_ref(&branch.cons), result, parameters, &mut known.clone())?;
                let alt = match &branch.alt {
                    Some(other) if rest.is_empty() => self.valued(module, std::slice::from_ref(other), result, parameters, known)?,
                    Some(_) => return None,
                    None => self.valued(module, rest, result, parameters, known)?,
                };
                Some(ast::Expr::Cond(ast::CondExpr { span: branch.span, test: Box::new(test), cons: Box::new(cons), alt: Box::new(alt) }))
            }
            ast::Stmt::Decl(ast::Decl::Var(declaration)) if declaration.kind == ast::VarDeclKind::Const => {
                for one in &declaration.decls {
                    let name = one.name.as_ident()?;
                    let of = match &name.type_ann {
                        Some(of) => {
                            let told = self.problems.len();
                            let of = self.type_of(module, &of.type_ann);
                            self.problems.truncate(told);
                            of.ok()?
                        }
                        None => Type::F64,
                    };
                    let mut value = (**one.init.as_ref()?).clone();
                    value.visit_mut_with(&mut Put(known));
                    let look = Look::at(&value);
                    let name = name.sym.to_string();
                    // It is made where it is used, and not before.
                    if look.calls || look.acts || look.elements || look.divides || look.choices || known.contains_key(&name) || parameters.iter().any(|(known, _)| *known == name) {
                        return None;
                    }
                    known.insert(name, as_type(value, of)?);
                }
                self.valued(module, rest, result, parameters, known)
            }
            ast::Stmt::Empty(_) => self.valued(module, rest, result, parameters, known),
            _ => None,
        }
    }

    /// Finds [Function::changes].
    pub(super) fn changes(&mut self) {
        let uses: Vec<Changes> = self
            .functions
            .iter()
            .map(|function| {
                let mut changes = Changes { program: self, module: function.module, fields: HashSet::default(), calls: HashSet::default(), any: false };
                match &function.body {
                    Body::Block(statements, _) => statements.visit_with(&mut changes),
                    Body::Expression(expression) => expression.visit_with(&mut changes),
                    // Of what is not seen it is not known.
                    Body::Elsewhere => changes.any = true,
                }
                changes
            })
            .collect();
        let calls: Vec<HashSet<usize>> = uses.iter().map(|one| one.calls.clone()).collect();
        let mut all: Vec<Option<HashSet<String>>> = uses.into_iter().map(|one| (!one.any).then_some(one.fields)).collect();
        loop {
            let mut more = false;
            for (at, calls) in calls.iter().enumerate() {
                for &of in calls {
                    let Some(has) = &all[at] else { break };
                    let made = all[of].as_ref().map(|other| has.union(other).cloned().collect::<HashSet<String>>());
                    if made.as_ref().is_none_or(|made| made.len() > has.len()) {
                        all[at] = made;
                        more = true;
                    }
                }
            }
            if !more {
                break;
            }
        }
        for (function, changes) in self.functions.iter_mut().zip(all) {
            function.changes = changes;
        }
    }

    /// Whether `body`, which is in `module`, can give a field of this name another value.
    pub(super) fn can_change(&self, module: usize, name: &str, body: &ast::Stmt) -> bool {
        let mut changes = Changes { program: self, module, fields: HashSet::default(), calls: HashSet::default(), any: false };
        body.visit_with(&mut changes);
        changes.any || changes.fields.contains(name) || changes.calls.iter().any(|&of| self.functions[of].changes.as_ref().is_none_or(|fields| fields.contains(name)))
    }
}

/// The fields that code gives other values, and the functions that it calls.
struct Changes<'a, 'b> {
    program: &'a Program<'b>,
    module: usize,
    fields: HashSet<String>,
    calls: HashSet<usize>,
    /// It is not known what it changes.
    any: bool,
}

impl Changes<'_, '_> {
    fn given(&mut self, target: &ast::Expr) {
        if let ast::Expr::Member(member) = unwrapped(target) {
            self.fields.extend(member.prop.as_ident().map(|name| name.sym.to_string()));
        }
    }
}

impl Visit for Changes<'_, '_> {
    fn visit_assign_expr(&mut self, assign: &ast::AssignExpr) {
        match &assign.left {
            ast::AssignTarget::Simple(ast::SimpleAssignTarget::Ident(_)) => {}
            ast::AssignTarget::Simple(ast::SimpleAssignTarget::Member(member)) => self.fields.extend(member.prop.as_ident().map(|name| name.sym.to_string())),
            ast::AssignTarget::Simple(ast::SimpleAssignTarget::TsNonNull(inner)) => self.given(&inner.expr),
            ast::AssignTarget::Simple(ast::SimpleAssignTarget::Paren(inner)) => self.given(&inner.expr),
            _ => self.any = true,
        }
        assign.visit_children_with(self);
    }
    fn visit_update_expr(&mut self, update: &ast::UpdateExpr) {
        self.given(&update.arg);
        update.visit_children_with(self);
    }
    fn visit_call_expr(&mut self, call: &ast::CallExpr) {
        match call.callee.as_expr().map(|callee| &**callee) {
            _ if is_known(call) => {}
            Some(ast::Expr::Ident(name)) => match self.program.function_of(self.module, &name.sym) {
                Some(function) => {
                    self.calls.insert(function);
                }
                None => self.any |= !matches!(&*name.sym, "BigInt" | "Number"),
            },
            // Which class it is of is not looked at.
            Some(ast::Expr::Member(member)) if let Some(name) = member.prop.as_ident() => {
                let methods = self.program.methods(&name.sym);
                self.any |= methods.is_empty();
                self.calls.extend(methods);
            }
            _ => self.any = true,
        }
        call.visit_children_with(self);
    }
    fn visit_new_expr(&mut self, new: &ast::NewExpr) {
        self.calls.extend(self.program.methods("constructor"));
        new.visit_children_with(self);
    }
}
