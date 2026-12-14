//! What a CommonJS module's source says it exports, read as Node reads it before running
//! it: the names an ES module can import from it. Node's lexer (merve from Node 24.14 and
//! 25.6.1, `cjs-module-lexer` before) reads tokens, not syntax; its rules are spelled
//! here over the syntax tree, looking at the text where spacing changes its answer.

use std::collections::HashSet;
use swc_common::{BytePos, Span, Spanned};
use swc_ecma_ast as ast;
use swc_ecma_visit::{Visit, VisitWith};

/// What a CommonJS module's source says.
#[derive(Default, Clone)]
pub(crate) struct CommonJs {
    /// The specifiers of its `require("...")` calls, in order.
    pub requires: Vec<(String, Span)>,
    /// The names it exports (`exports.a = ...`, `module.exports = { a, b }`,
    /// `Object.defineProperty(exports, "a", ...)`), and once linked, those of the
    /// modules it re-exports.
    pub names: Vec<String>,
    /// Modules whose names it exports too: `module.exports = require("x")`,
    /// `{ ...require("x") }`, `__exportStar(require("x"), exports)`, and Babel's
    /// `Object.keys(_x).forEach(...)` over `var _x = require("x")`.
    pub reexports: Vec<String>,
}

impl CommonJs {
    /// Reads `body`, parsed from `text` (which starts at `start`). `merve`: as Node
    /// 24.14 and 25.6.1 on read it.
    pub(crate) fn read(
        body: &[ast::ModuleItem],
        text: &str,
        start: BytePos,
        merve: bool,
    ) -> CommonJs {
        let mut reader = Reader {
            text,
            start,
            merve,
            events: Vec::new(),
            requires: Vec::new(),
        };
        body.visit_with(&mut reader);
        for item in body {
            if let ast::ModuleItem::Stmt(statement) = item {
                reader.top_statement(statement);
            }
        }
        // The lexer's order: `module.exports = ...` forgets the re-exports before it.
        reader.events.sort_by_key(|(at, _)| *at);
        let mut info = CommonJs {
            requires: reader.requires,
            ..CommonJs::default()
        };
        let mut names = HashSet::new();
        let mut bindings: Vec<(String, String)> = Vec::new();
        for (_, event) in reader.events {
            match event {
                Event::Name(name) => {
                    if names.insert(name.clone()) {
                        info.names.push(name);
                    }
                }
                Event::Reexport(specifier) => info.reexports.push(specifier),
                Event::Clear => info.reexports.clear(),
                Event::Bind { id, specifier } => bindings.push((id, specifier)),
                Event::Star(id) => {
                    if let Some((_, specifier)) = bindings.iter().find(|(bound, _)| *bound == id) {
                        info.reexports.push(specifier.clone());
                    }
                }
            }
        }
        let mut seen = HashSet::new();
        info.reexports
            .retain(|specifier| seen.insert(specifier.clone()));
        info
    }
}

enum Event {
    Name(String),
    Reexport(String),
    /// `module.exports =`: the re-exports so far no longer count.
    Clear,
    /// `var id = require("specifier")` at the top level.
    Bind {
        id: String,
        specifier: String,
    },
    /// Babel's re-export of every key of `id`.
    Star(String),
}

struct Reader<'a> {
    text: &'a str,
    start: BytePos,
    merve: bool,
    events: Vec<(BytePos, Event)>,
    requires: Vec<(String, Span)>,
}

impl Reader<'_> {
    fn event(&mut self, at: BytePos, event: Event) {
        self.events.push((at, event));
    }

    fn byte(&self, at: BytePos) -> Option<u8> {
        let index = at.0.checked_sub(self.start.0)?;
        self.text.as_bytes().get(index as usize).copied()
    }

    /// Where the identifier the lexer reads at `at` ends, if one starts there.
    fn identifier_end(&self, at: BytePos) -> Option<BytePos> {
        if !self.byte(at).is_some_and(identifier_start) {
            return None;
        }
        let mut end = BytePos(at.0 + 1);
        while self.byte(end).is_some_and(identifier_char) {
            end = BytePos(end.0 + 1);
        }
        Some(end)
    }

    /// The first character after `at` that is not white space.
    fn next_character(&self, mut at: BytePos) -> Option<u8> {
        loop {
            match self.byte(at)? {
                b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r' => at = BytePos(at.0 + 1),
                other => return Some(other),
            }
        }
    }

    /// `require("x")` at the start of `expr`: `x` and where the call starts.
    fn leading_require(&self, expr: &ast::Expr) -> Option<(String, BytePos)> {
        match leftmost(expr) {
            ast::Expr::Call(call) if call.span.lo == expr.span().lo => {
                required(call).map(|specifier| (specifier, call.span.lo))
            }
            _ => None,
        }
    }

    /// `module.exports = { ... }`: each property the lexer reads before one it cannot.
    fn literal(&mut self, object: &ast::ObjectLit) {
        for property in &object.props {
            let at = property.span().lo;
            let go_on = match property {
                ast::PropOrSpread::Spread(spread) => {
                    let start = spread.expr.span().lo;
                    if start != spread.dot3_token.hi {
                        false
                    } else if let Some((specifier, call)) = self.leading_require(&spread.expr) {
                        self.event(call, Event::Reexport(specifier));
                        matches!(&*spread.expr, ast::Expr::Call(_))
                    } else {
                        self.identifier_end(start) == Some(spread.expr.span().hi)
                    }
                }
                ast::PropOrSpread::Prop(property) => match &**property {
                    ast::Prop::Shorthand(name) => {
                        let found = self.identifier_end(name.span.lo).is_some();
                        if found {
                            self.event(at, Event::Name(name.sym.to_string()));
                        }
                        found
                    }
                    ast::Prop::KeyValue(pair) => {
                        let key = match &pair.key {
                            ast::PropName::Ident(key)
                                if self.identifier_end(key.span.lo).is_some() =>
                            {
                                Some(Some(key.sym.to_string()))
                            }
                            ast::PropName::Str(key) => Some(key.value.as_str().map(str::to_string)),
                            _ => None,
                        };
                        match key.and_then(|key| {
                            self.property_value(&pair.value).map(|go_on| (key, go_on))
                        }) {
                            Some((key, go_on)) => {
                                if let Some(key) = key {
                                    self.event(at, Event::Name(key));
                                }
                                go_on
                            }
                            None => false,
                        }
                    }
                    // `g() {}` and `async g() {}`: the lexer takes the first word as the
                    // key and stops at what follows it.
                    ast::Prop::Method(_) => {
                        if let Some(end) = self.identifier_end(at) {
                            let word = &self.text
                                [(at.0 - self.start.0) as usize..(end.0 - self.start.0) as usize];
                            self.event(at, Event::Name(word.to_string()));
                        }
                        false
                    }
                    // merve stops at `get name(`; the older lexer takes `get` as the key.
                    ast::Prop::Getter(getter) => {
                        let named = matches!(&getter.key, ast::PropName::Ident(key) if self.identifier_end(key.span.lo).is_some());
                        if !(self.merve && named) {
                            self.event(at, Event::Name("get".into()));
                        }
                        false
                    }
                    ast::Prop::Setter(_) => {
                        self.event(at, Event::Name("set".into()));
                        false
                    }
                    ast::Prop::Assign(_) => false,
                },
            };
            if !go_on {
                break;
            }
        }
    }

    /// A property's value the lexer takes: an identifier, or with merve `require("x")`
    /// (which re-exports `x`). Whether it reads on: only when `,` or `}` follows
    /// right after.
    fn property_value(&mut self, value: &ast::Expr) -> Option<bool> {
        let at = value.span().lo;
        if self.merve
            && let Some((specifier, call)) = self.leading_require(value)
        {
            self.event(call, Event::Reexport(specifier));
            return Some(false);
        }
        let end = self.identifier_end(at)?;
        Some(matches!(self.byte(end), Some(b',' | b'}')))
    }

    /// `exports.name`, `exports["name"]`, `module.exports.name`: `name`.
    fn exported(member: &ast::MemberExpr) -> Option<String> {
        if !is_exports(&member.obj) {
            return None;
        }
        match &member.prop {
            ast::MemberProp::Ident(name) => Some(name.sym.to_string()),
            ast::MemberProp::Computed(key) => match &*key.expr {
                ast::Expr::Lit(ast::Lit::Str(name)) => name.value.as_str().map(str::to_string),
                _ => None,
            },
            ast::MemberProp::PrivateName(_) => None,
        }
    }

    /// `Object.defineProperty(exports, "name", { value: ... })`, or with a getter that
    /// returns a binding or one property of it: `name`.
    fn define_property(&self, call: &ast::CallExpr) -> Option<String> {
        if !is_member_call(call, "Object", "defineProperty")
            || call.args.len() < 3
            || call.args.iter().any(|arg| arg.spread.is_some())
        {
            return None;
        }
        if !is_exports(&call.args[0].expr) {
            return None;
        }
        let ast::Expr::Lit(ast::Lit::Str(name)) = &*call.args[1].expr else {
            return None;
        };
        let ast::Expr::Object(descriptor) = &*call.args[2].expr else {
            return None;
        };
        let mut properties = descriptor.props.iter().peekable();
        if let Some(ast::PropOrSpread::Prop(first)) = properties.peek()
            && let ast::Prop::KeyValue(pair) = &**first
            && matches!(&pair.key, ast::PropName::Ident(key) if key.sym == "enumerable")
        {
            if !matches!(
                &*pair.value,
                ast::Expr::Lit(ast::Lit::Bool(ast::Bool { value: true, .. }))
            ) {
                return None;
            }
            properties.next();
        }
        let ast::PropOrSpread::Prop(property) = properties.next()? else {
            return None;
        };
        let found = match &**property {
            ast::Prop::KeyValue(pair) if matches!(&pair.key, ast::PropName::Ident(key) if key.sym == "value") => {
                true
            }
            _ => {
                getter_body(property, |value| match value {
                    ast::Expr::Member(member) => {
                        is_simple(&member.obj)
                            && match &member.prop {
                                ast::MemberProp::Ident(_) => true,
                                ast::MemberProp::Computed(key) => {
                                    matches!(&*key.expr, ast::Expr::Lit(ast::Lit::Str(_)))
                                }
                                ast::MemberProp::PrivateName(_) => false,
                            }
                    }
                    value => is_simple(value),
                }) && properties.next().is_none()
                    && call.args.len() == 3
                    && self.next_character(descriptor.span.hi) == Some(b')')
            }
        };
        found
            .then(|| name.value.as_str().map(str::to_string))
            .flatten()
    }

    /// The statements at the top level, outside any brackets: where the lexer looks for
    /// `__exportStar(require("x"))`, Babel's re-exports and `var _x = require("x")`.
    fn top_statement(&mut self, statement: &ast::Stmt) {
        match statement {
            ast::Stmt::Expr(statement) => self.top_expression(&statement.expr),
            ast::Stmt::Decl(ast::Decl::Var(declaration)) => {
                self.bind(declaration);
                for declarator in &declaration.decls {
                    if let Some(init) = &declarator.init {
                        self.top_expression(init);
                    }
                }
            }
            ast::Stmt::If(statement) => {
                for branch in [Some(&*statement.cons), statement.alt.as_deref()]
                    .into_iter()
                    .flatten()
                {
                    if !matches!(branch, ast::Stmt::Block(_)) {
                        self.top_statement(branch);
                    }
                }
            }
            ast::Stmt::Labeled(statement) => self.top_statement(&statement.body),
            _ => {}
        }
    }

    fn top_expression(&mut self, expr: &ast::Expr) {
        match expr {
            ast::Expr::Call(call) => {
                if let Some(specifier) = self.export_star(call) {
                    self.event(call.span.lo, Event::Reexport(specifier));
                }
                if let Some(id) = self.babel_reexport(call) {
                    self.event(call.span.lo, Event::Star(id));
                }
                if let ast::Callee::Expr(callee) = &call.callee {
                    self.top_expression(callee);
                }
            }
            ast::Expr::Seq(sequence) => {
                for expr in &sequence.exprs {
                    self.top_expression(expr);
                }
            }
            ast::Expr::Bin(binary) => {
                self.top_expression(&binary.left);
                self.top_expression(&binary.right);
            }
            ast::Expr::Assign(assign) => self.top_expression(&assign.right),
            ast::Expr::Cond(conditional) => {
                self.top_expression(&conditional.test);
                self.top_expression(&conditional.cons);
                self.top_expression(&conditional.alt);
            }
            ast::Expr::Unary(unary) => self.top_expression(&unary.arg),
            ast::Expr::Member(member) => self.top_expression(&member.obj),
            _ => {}
        }
    }

    /// `var _x = require("x")` (or `_interopRequireWildcard(require("x"))`), spaced as
    /// the lexer reads back from `require`.
    fn bind(&mut self, declaration: &ast::VarDecl) {
        let Some(declarator) = declaration.decls.first() else {
            return;
        };
        let ast::Pat::Ident(id) = &declarator.name else {
            return;
        };
        let Some(init) = &declarator.init else { return };
        let ast::Expr::Call(call) = leftmost(init) else {
            return;
        };
        let (specifier, token) = match required(call) {
            Some(specifier) => (specifier, call.span.lo),
            None => {
                let ast::Callee::Expr(callee) = &call.callee else {
                    return;
                };
                if !matches!(&**callee, ast::Expr::Ident(name) if name.sym == "_interopRequireWildcard")
                    || self.byte(callee.span().hi) != Some(b'(')
                {
                    return;
                }
                let Some(argument) = call.args.first() else {
                    return;
                };
                match leftmost(&argument.expr) {
                    ast::Expr::Call(inner) if inner.span.lo.0 == callee.span().hi.0 + 1 => {
                        match required(inner) {
                            Some(specifier) => (specifier, callee.span().lo),
                            None => return,
                        }
                    }
                    _ => return,
                }
            }
        };
        // A declaration the compiler wrote (`import x = require("x")`) has no text.
        if !declaration.span.is_dummy() {
            let keyword = match declaration.kind {
                ast::VarDeclKind::Var => "var",
                ast::VarDeclKind::Let => "let",
                ast::VarDeclKind::Const => "const",
            };
            let (Some(from), Some(to)) = (
                declaration.span.lo.0.checked_sub(self.start.0),
                token.0.checked_sub(self.start.0),
            ) else {
                return;
            };
            let Some(prefix) = self.text.get(from as usize..to as usize) else {
                return;
            };
            let Some(rest) = prefix.strip_prefix(keyword) else {
                return;
            };
            let Some(rest) = rest.strip_prefix(' ') else {
                return;
            };
            let Some(rest) = rest.trim_start_matches(' ').strip_prefix(&*id.id.sym) else {
                return;
            };
            let Some(rest) = rest.trim_start_matches(' ').strip_prefix('=') else {
                return;
            };
            if !rest.bytes().all(|byte| byte == b' ') {
                return;
            }
        }
        self.event(
            token,
            Event::Bind {
                id: id.id.sym.to_string(),
                specifier,
            },
        );
    }

    /// `__exportStar(require("x"), exports)` or `__export(require("x"))`, also as a
    /// method (`tslib.__exportStar`), `require` right after the parenthesis.
    fn export_star(&self, call: &ast::CallExpr) -> Option<String> {
        let ast::Callee::Expr(callee) = &call.callee else {
            return None;
        };
        let name = match &**callee {
            ast::Expr::Ident(name) => &name.sym,
            ast::Expr::Member(member) => match &member.prop {
                ast::MemberProp::Ident(name) => &name.sym,
                _ => return None,
            },
            _ => return None,
        };
        if !matches!(&**name, "__export" | "__exportStar")
            || self.byte(callee.span().hi) != Some(b'(')
        {
            return None;
        }
        let argument = call.args.first()?;
        match leftmost(&argument.expr) {
            ast::Expr::Call(inner) if inner.span.lo.0 == callee.span().hi.0 + 1 => required(inner),
            _ => None,
        }
    }

    /// Babel's `export * from "x"`: `Object.keys(_x).forEach(function (key) { ... })`
    /// copying each key but `default` and `__esModule` to `exports`: `_x`.
    fn babel_reexport(&self, call: &ast::CallExpr) -> Option<String> {
        let ast::Callee::Expr(callee) = &call.callee else {
            return None;
        };
        let ast::Expr::Member(for_each) = &**callee else {
            return None;
        };
        if !matches!(&for_each.prop, ast::MemberProp::Ident(name) if name.sym == "forEach") {
            return None;
        }
        let ast::Expr::Call(keys) = &*for_each.obj else {
            return None;
        };
        if !is_member_call(keys, "Object", "keys")
            || keys.args.len() != 1
            || keys.args[0].spread.is_some()
        {
            return None;
        }
        let ast::Expr::Ident(id) = &*keys.args[0].expr else {
            return None;
        };
        let id = &*id.sym;
        if call.args.len() != 1 || call.args[0].spread.is_some() {
            return None;
        }
        let ast::Expr::Fn(function) = &*call.args[0].expr else {
            return None;
        };
        let function_span = function.function.span;
        let function = &function.function;
        if function.is_async || function.is_generator || function.params.len() != 1 {
            return None;
        }
        let ast::Pat::Ident(key) = &function.params[0].pat else {
            return None;
        };
        let key = &*key.id.sym;
        if self.next_character(function_span.hi) != Some(b')') {
            return None;
        }
        let statements = &function.body.as_ref()?.stmts;
        let mut statements = statements.iter();
        let ast::Stmt::If(first) = statements.next()? else {
            return None;
        };
        if first.alt.is_some() {
            return None;
        }
        if is_skip_default(&first.test, key) {
            if !matches!(
                &*first.cons,
                ast::Stmt::Return(ast::ReturnStmt { arg: None, .. })
            ) {
                return None;
            }
            let mut next = statements.next()?;
            if let ast::Stmt::If(check) = next {
                if check.alt.is_some()
                    || !matches!(
                        &*check.cons,
                        ast::Stmt::Return(ast::ReturnStmt { arg: None, .. })
                    )
                {
                    return None;
                }
                if has_own_property_call(&check.test, key) {
                    next = statements.next()?;
                    if let ast::Stmt::If(check) = next {
                        if check.alt.is_some()
                            || !matches!(
                                &*check.cons,
                                ast::Stmt::Return(ast::ReturnStmt { arg: None, .. })
                            )
                            || !is_already_exported(&check.test, key, id)
                        {
                            return None;
                        }
                        next = statements.next()?;
                    }
                } else if is_already_exported(&check.test, key, id) {
                    next = statements.next()?;
                } else {
                    return None;
                }
            }
            if !self.copies_key(next, key, id) {
                return None;
            }
        } else if is_unless_default(&first.test, key) {
            if !self.copies_key(&first.cons, key, id) {
                return None;
            }
        } else {
            return None;
        }
        statements.next().is_none().then(|| id.to_string())
    }

    /// `exports[key] = id[key]`, or `Object.defineProperty(exports, key, { enumerable:
    /// true, get: function () { return id[key]; } })`.
    fn copies_key(&self, statement: &ast::Stmt, key: &str, id: &str) -> bool {
        let ast::Stmt::Expr(statement) = statement else {
            return false;
        };
        match &*statement.expr {
            ast::Expr::Assign(assign) => {
                assign.op == ast::AssignOp::Assign
                    && matches!(&assign.left, ast::AssignTarget::Simple(ast::SimpleAssignTarget::Member(target)) if is_exports(&target.obj) && is_key(&target.prop, key))
                    && is_keyed(&assign.right, id, key)
            }
            ast::Expr::Call(call) => {
                if !is_member_call(call, "Object", "defineProperty")
                    || call.args.len() != 3
                    || call.args.iter().any(|arg| arg.spread.is_some())
                {
                    return false;
                }
                if !is_exports(&call.args[0].expr)
                    || !matches!(&*call.args[1].expr, ast::Expr::Ident(name) if name.sym == key)
                {
                    return false;
                }
                let ast::Expr::Object(descriptor) = &*call.args[2].expr else {
                    return false;
                };
                let [
                    ast::PropOrSpread::Prop(enumerable),
                    ast::PropOrSpread::Prop(getter),
                ] = &descriptor.props[..]
                else {
                    return false;
                };
                let ast::Prop::KeyValue(enumerable) = &**enumerable else {
                    return false;
                };
                matches!(&enumerable.key, ast::PropName::Ident(name) if name.sym == "enumerable")
                    && matches!(
                        &*enumerable.value,
                        ast::Expr::Lit(ast::Lit::Bool(ast::Bool { value: true, .. }))
                    )
                    && getter_body(getter, |value| is_keyed(value, id, key))
                    && self.next_character(descriptor.span.hi) == Some(b')')
            }
            _ => false,
        }
    }
}

impl Visit for Reader<'_> {
    fn visit_assign_expr(&mut self, assign: &ast::AssignExpr) {
        if assign.op == ast::AssignOp::Assign
            && let ast::AssignTarget::Simple(ast::SimpleAssignTarget::Member(target)) = &assign.left
        {
            if let Some(name) = Self::exported(target) {
                self.event(target.span.lo, Event::Name(name));
            } else if is_module_exports(target) {
                self.event(target.span.lo, Event::Clear);
                match &*assign.right {
                    ast::Expr::Object(object) => self.literal(object),
                    right => {
                        if let Some((specifier, call)) = self.leading_require(right) {
                            self.event(call, Event::Reexport(specifier));
                        }
                    }
                }
            }
        }
        assign.visit_children_with(self);
    }

    /// The lexer takes `exports.a == x` as it takes `exports.a = x`.
    fn visit_bin_expr(&mut self, binary: &ast::BinExpr) {
        if matches!(binary.op, ast::BinaryOp::EqEq | ast::BinaryOp::EqEqEq)
            && let ast::Expr::Member(member) = &*binary.left
        {
            if let Some(name) = Self::exported(member) {
                self.event(member.span.lo, Event::Name(name));
            } else if is_module_exports(member) {
                self.event(member.span.lo, Event::Clear);
            }
        }
        binary.visit_children_with(self);
    }

    fn visit_call_expr(&mut self, call: &ast::CallExpr) {
        // `require("x")` and `require.resolve("x")`.
        if let ast::Callee::Expr(callee) = &call.callee
            && match &**callee {
                ast::Expr::Ident(name) => name.sym == "require",
                ast::Expr::Member(member) => {
                    matches!(&*member.obj, ast::Expr::Ident(name) if name.sym == "require")
                        && matches!(&member.prop, ast::MemberProp::Ident(prop) if prop.sym == "resolve")
                }
                _ => false,
            }
            && let Some(ast::Expr::Lit(ast::Lit::Str(specifier))) =
                call.args.first().map(|arg| &*arg.expr)
            && let Some(specifier) = specifier.value.as_str()
            && !self.requires.iter().any(|(known, _)| known == specifier)
        {
            self.requires.push((specifier.to_string(), call.span));
        }
        if let Some(name) = self.define_property(call) {
            self.event(call.span.lo, Event::Name(name));
        }
        call.visit_children_with(self);
    }
}

fn identifier_start(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_' || byte == b'$' || byte >= 0x80
}

fn identifier_char(byte: u8) -> bool {
    identifier_start(byte) || byte.is_ascii_digit()
}

/// `require("x")` as the lexer reads it: one string argument: `x`.
fn required(call: &ast::CallExpr) -> Option<String> {
    let ast::Callee::Expr(callee) = &call.callee else {
        return None;
    };
    if !matches!(&**callee, ast::Expr::Ident(name) if name.sym == "require")
        || call.args.len() != 1
        || call.args[0].spread.is_some()
    {
        return None;
    }
    match &*call.args[0].expr {
        ast::Expr::Lit(ast::Lit::Str(text)) => text.value.as_str().map(str::to_string),
        _ => None,
    }
}

/// The expression `expr`'s text starts with: `a` in `a.b(c) + d`, a call of a name
/// whole (`f(x)` in `f(x).y`).
fn leftmost(expr: &ast::Expr) -> &ast::Expr {
    match expr {
        ast::Expr::Member(member) => leftmost(&member.obj),
        ast::Expr::Call(call) => match &call.callee {
            ast::Callee::Expr(callee) if !matches!(&**callee, ast::Expr::Ident(_)) => {
                leftmost(callee)
            }
            _ => expr,
        },
        ast::Expr::Bin(binary) => leftmost(&binary.left),
        ast::Expr::Cond(conditional) => leftmost(&conditional.test),
        ast::Expr::Seq(sequence) => sequence.exprs.first().map_or(expr, |first| leftmost(first)),
        ast::Expr::TaggedTpl(tagged) => leftmost(&tagged.tag),
        ast::Expr::Update(update) if !update.prefix => leftmost(&update.arg),
        ast::Expr::TsAs(cast) => leftmost(&cast.expr),
        ast::Expr::TsNonNull(cast) => leftmost(&cast.expr),
        ast::Expr::TsSatisfies(cast) => leftmost(&cast.expr),
        _ => expr,
    }
}

/// `exports` or `module.exports`.
fn is_exports(expr: &ast::Expr) -> bool {
    match expr {
        ast::Expr::Ident(name) => name.sym == "exports",
        ast::Expr::Member(member) => is_module_exports(member),
        _ => false,
    }
}

fn is_module_exports(member: &ast::MemberExpr) -> bool {
    matches!(&*member.obj, ast::Expr::Ident(name) if name.sym == "module")
        && matches!(&member.prop, ast::MemberProp::Ident(name) if name.sym == "exports")
}

/// `object.method(...)` with `object` a name.
fn is_member_call(call: &ast::CallExpr, object: &str, method: &str) -> bool {
    let ast::Callee::Expr(callee) = &call.callee else {
        return false;
    };
    let ast::Expr::Member(member) = &**callee else {
        return false;
    };
    matches!(&*member.obj, ast::Expr::Ident(name) if name.sym == object)
        && matches!(&member.prop, ast::MemberProp::Ident(name) if name.sym == method)
}

/// One word the lexer reads as an identifier.
fn is_simple(expr: &ast::Expr) -> bool {
    matches!(
        expr,
        ast::Expr::Ident(_)
            | ast::Expr::This(_)
            | ast::Expr::Lit(ast::Lit::Bool(_) | ast::Lit::Null(_))
    )
}

/// `get: function [name]() { return value; }` or `get() { return value; }`, `value`
/// passing `check`.
fn getter_body(property: &ast::Prop, check: impl Fn(&ast::Expr) -> bool) -> bool {
    let function = match property {
        ast::Prop::KeyValue(pair) if matches!(&pair.key, ast::PropName::Ident(key) if key.sym == "get") => {
            match &*pair.value {
                ast::Expr::Fn(function) => &function.function,
                _ => return false,
            }
        }
        ast::Prop::Method(method) if matches!(&method.key, ast::PropName::Ident(key) if key.sym == "get") => {
            &method.function
        }
        _ => return false,
    };
    if function.is_async || function.is_generator || !function.params.is_empty() {
        return false;
    }
    match function.body.as_ref().map(|body| &body.stmts[..]) {
        Some(
            [
                ast::Stmt::Return(ast::ReturnStmt {
                    arg: Some(value), ..
                }),
            ],
        ) => check(value),
        _ => false,
    }
}

fn is_name(expr: &ast::Expr, name: &str) -> bool {
    matches!(expr, ast::Expr::Ident(ident) if ident.sym == name)
}

fn is_string(expr: &ast::Expr, value: &str) -> bool {
    matches!(expr, ast::Expr::Lit(ast::Lit::Str(text)) if text.value.as_str() == Some(value))
}

/// `[key]` as a member's property.
fn is_key(prop: &ast::MemberProp, key: &str) -> bool {
    matches!(prop, ast::MemberProp::Computed(computed) if is_name(&computed.expr, key))
}

/// `id[key]`.
fn is_keyed(expr: &ast::Expr, id: &str, key: &str) -> bool {
    matches!(expr, ast::Expr::Member(member) if is_name(&member.obj, id) && is_key(&member.prop, key))
}

fn binary(expr: &ast::Expr, op: ast::BinaryOp) -> Option<(&ast::Expr, &ast::Expr)> {
    match expr {
        ast::Expr::Bin(binary) if binary.op == op => Some((&binary.left, &binary.right)),
        _ => None,
    }
}

/// `key === "default" || key === "__esModule"`.
fn is_skip_default(test: &ast::Expr, key: &str) -> bool {
    let Some((left, right)) = binary(test, ast::BinaryOp::LogicalOr) else {
        return false;
    };
    let is = |expr: &ast::Expr, value: &str| {
        binary(expr, ast::BinaryOp::EqEqEq)
            .is_some_and(|(a, b)| is_name(a, key) && is_string(b, value))
    };
    is(left, "default") && is(right, "__esModule")
}

/// `key !== "default"`, alone or `&& !Object.prototype.hasOwnProperty.call(names, key)`
/// (or `&& !names.hasOwnProperty(key)`).
fn is_unless_default(test: &ast::Expr, key: &str) -> bool {
    let not_default = |expr: &ast::Expr| {
        binary(expr, ast::BinaryOp::NotEqEq)
            .is_some_and(|(a, b)| is_name(a, key) && is_string(b, "default"))
    };
    if not_default(test) {
        return true;
    }
    let Some((left, right)) = binary(test, ast::BinaryOp::LogicalAnd) else {
        return false;
    };
    let ast::Expr::Unary(ast::UnaryExpr {
        op: ast::UnaryOp::Bang,
        arg,
        ..
    }) = right
    else {
        return false;
    };
    let own = has_own_property_call(arg, key)
        || matches!(&**arg, ast::Expr::Call(call) if matches!(&call.callee, ast::Callee::Expr(callee) if matches!(&**callee, ast::Expr::Member(member) if matches!(&*member.obj, ast::Expr::Ident(_)) && matches!(&member.prop, ast::MemberProp::Ident(name) if name.sym == "hasOwnProperty"))) && call.args.len() == 1 && is_name(&call.args[0].expr, key));
    not_default(left) && own
}

/// `Object.prototype.hasOwnProperty.call(names, key)` (`.prototype` optional).
fn has_own_property_call(expr: &ast::Expr, key: &str) -> bool {
    let ast::Expr::Call(call) = expr else {
        return false;
    };
    let ast::Callee::Expr(callee) = &call.callee else {
        return false;
    };
    let ast::Expr::Member(member) = &**callee else {
        return false;
    };
    if !matches!(&member.prop, ast::MemberProp::Ident(name) if name.sym == "call") {
        return false;
    }
    let ast::Expr::Member(has_own) = &*member.obj else {
        return false;
    };
    if !matches!(&has_own.prop, ast::MemberProp::Ident(name) if name.sym == "hasOwnProperty") {
        return false;
    }
    let owner_ok = match &*has_own.obj {
        ast::Expr::Ident(name) => name.sym == "Object",
        ast::Expr::Member(prototype) => {
            is_name(&prototype.obj, "Object")
                && matches!(&prototype.prop, ast::MemberProp::Ident(name) if name.sym == "prototype")
        }
        _ => false,
    };
    owner_ok
        && call.args.len() == 2
        && matches!(&*call.args[0].expr, ast::Expr::Ident(_))
        && is_name(&call.args[1].expr, key)
}

/// `key in exports && exports[key] === id[key]`.
fn is_already_exported(test: &ast::Expr, key: &str, id: &str) -> bool {
    let Some((left, right)) = binary(test, ast::BinaryOp::LogicalAnd) else {
        return false;
    };
    let Some((name, object)) = binary(left, ast::BinaryOp::In) else {
        return false;
    };
    let Some((exported, source)) = binary(right, ast::BinaryOp::EqEqEq) else {
        return false;
    };
    is_name(name, key)
        && is_exports(object)
        && matches!(exported, ast::Expr::Member(member) if is_exports(&member.obj) && is_key(&member.prop, key))
        && is_keyed(source, id, key)
}

/// The loader every CommonJS module of a program shares, compiled as an ES module: see
/// `Compiler::commonjs_runtime`.
pub(crate) const RUNTIME: &str = r#"// Node's CommonJS loader (`Module`), shared by a program's CommonJS modules: its
// cache, the `module` objects, `require` functions and their errors.
const hasOwnProperty = Object.prototype.hasOwnProperty;
export const cache = Object.create(null);
let mainModule = undefined;
const parents = new WeakMap();
const loaders = new WeakMap();

function Module(id, path, parent) {
  this.id = id;
  this.path = path;
  this.exports = {};
  parents.set(this, parent);
  updateChildren(parent, this, false);
  this.filename = null;
  this.loaded = false;
  this.children = [];
}
Module.prototype.require = function require(id) {
  validateString(id, "id");
  if (id === "") {
    const error = new TypeError("The argument 'id' must be a non-empty string. Received ''");
    error.code = "ERR_INVALID_ARG_VALUE";
    throw error;
  }
  return loaders.get(this)(id, this);
};
Object.defineProperty(Module.prototype, "parent", {
  get() {
    return parents.get(this);
  },
  set(value) {
    parents.set(this, value);
  },
});

function unsupported() {
  throw new Error("require.extensions is not supported");
}
const extensions = Object.create(null);
extensions[".js"] = unsupported;
extensions[".json"] = unsupported;
extensions[".node"] = unsupported;

function updateChildren(parent, child, scan) {
  const children = parent === undefined || parent === null ? undefined : parent.children;
  if (children && !(scan && children.includes(child))) {
    children.push(child);
  }
}

function quoted(text) {
  let out = '"';
  for (let i = 0; i < text.length; i++) {
    const c = text[i];
    if (c === '"' || c === "\\") out += "\\" + c;
    else if (c === "\n") out += "\\n";
    else if (c === "\r") out += "\\r";
    else if (c === "\t") out += "\\t";
    else out += c;
  }
  return out + '"';
}

function received(value) {
  if (value === null) return "null";
  if (value === undefined) return "undefined";
  switch (typeof value) {
    case "bigint":
      return "type bigint (" + value + "n)";
    case "number":
      if (value === 0) return 1 / value === -Infinity ? "type number (-0)" : "type number (0)";
      return "type number (" + value + ")";
    case "boolean":
      return "type boolean (" + value + ")";
    case "symbol":
      return "type symbol (" + String(value) + ")";
    case "function":
      return "function " + value.name;
    case "object":
      if (value.constructor && "name" in value.constructor) return "an instance of " + value.constructor.name;
      return Object.keys(value).length === 0 ? "[Object: null prototype] {}" : "[Object: null prototype]";
    default: {
      const text = value.length > 28 ? value.slice(0, 25) + "..." : value;
      return text.indexOf("'") === -1 ? "type string ('" + text + "')" : "type string (" + quoted(text) + ")";
    }
  }
}

function validateString(value, name) {
  if (typeof value !== "string") {
    const error = new TypeError('The "' + name + '" argument must be of type string. Received ' + received(value));
    error.code = "ERR_INVALID_ARG_TYPE";
    throw error;
  }
}

function makeRequire(module, resolveRequest) {
  const require = function require(path) {
    return module.require(path);
  };
  const resolve = function resolve(request, options) {
    validateString(request, "request");
    return resolveRequest(request, module);
  };
  resolve.paths = function paths(request) {
    validateString(request, "request");
    if (request === "." || request === ".." || request.startsWith("./") || request.startsWith("../")) {
      return [module.path];
    }
    return module.paths.slice();
  };
  require.resolve = resolve;
  require.main = mainModule;
  require.extensions = extensions;
  require.cache = cache;
  return require;
}

// Node's `Module._nodeModulePaths` on POSIX: each directory from `from` up, with
// `node_modules` appended, skipping directories that are themselves `node_modules`.
function nodeModulePaths(from) {
  if (from === "/") return ["/node_modules"];
  const paths = [];
  const parts = from.split("/");
  for (let i = parts.length; i > 1; i--) {
    if (parts[i - 1] === "node_modules") continue;
    paths.push(parts.slice(0, i).join("/") + "/node_modules");
  }
  paths.push("/node_modules");
  return paths;
}

const createRequireError = "must be a file URL object, file URL string, or absolute path string";

function invalidFilename(filename) {
  const error = new TypeError("The argument 'filename' " + createRequireError + ". Received " + inspectArgument(filename));
  error.code = "ERR_INVALID_ARG_VALUE";
  Object.defineProperty(error, "toString", {
    value: function () {
      return this.name + " [ERR_INVALID_ARG_VALUE]: " + this.message;
    },
    writable: true,
    configurable: true,
  });
  throw error;
}

// How Node's ERR_INVALID_ARG_VALUE shows the value (`util.inspect`), for what
// `createRequire` is given.
function inspectArgument(value) {
  if (typeof value === "string") return value.indexOf("'") === -1 ? "'" + value + "'" : quoted(value);
  if (typeof value === "bigint") return value + "n";
  if (typeof value === "symbol") return String(value);
  if (typeof value === "function") return "[Function: " + value.name + "]";
  if (value === null || typeof value !== "object") return String(value);
  return Object.prototype.toString.call(value);
}

// Node's `fileURLToPath` on POSIX, for a `file:` URL (a string or a URL object).
function fileURLToPath(url) {
  const href = typeof url === "string" ? url : url.href;
  if (!href.startsWith("file:")) {
    const error = new TypeError("The URL must be of scheme file");
    error.code = "ERR_INVALID_URL_SCHEME";
    throw error;
  }
  let rest = href.slice(5);
  if (rest.startsWith("//")) {
    rest = rest.slice(2);
    const slash = rest.indexOf("/");
    const host = slash === -1 ? rest : rest.slice(0, slash);
    if (host !== "" && host !== "localhost") {
      const error = new TypeError('File URL host must be "localhost" or empty on darwin');
      error.code = "ERR_INVALID_FILE_URL_HOST";
      throw error;
    }
    rest = slash === -1 ? "/" : rest.slice(slash);
  }
  const end = rest.search(/[?#]/);
  const pathname = end === -1 ? rest : rest.slice(0, end);
  if (/%2f/i.test(pathname)) {
    const error = new TypeError("File URL path must not include encoded / characters");
    error.code = "ERR_INVALID_FILE_URL_PATH";
    throw error;
  }
  return decodeURIComponent(pathname);
}

// Node's `Module.createRequire(filename)`: a `require` as a module at `filename` would
// have; `dispatch` and `resolveRequest` are what the compiler saw it asked for.
export function createRequire(filename, dispatch, resolveRequest) {
  let filepath;
  const isURL = filename !== null && typeof filename === "object" && typeof filename.href === "string" && typeof filename.protocol === "string";
  if (isURL || (typeof filename === "string" && !filename.startsWith("/"))) {
    try {
      filepath = fileURLToPath(filename);
    } catch {
      invalidFilename(filename);
    }
  } else if (typeof filename !== "string") {
    invalidFilename(filename);
  } else {
    filepath = filename;
  }
  const proxyPath = filepath.endsWith("/") ? filepath + "noop.js" : filepath;
  const slash = proxyPath.lastIndexOf("/");
  const dirname = slash <= 0 ? "/" : proxyPath.slice(0, slash);
  const module = new Module(proxyPath, dirname, undefined);
  module.filename = proxyPath;
  module.paths = nodeModulePaths(dirname);
  loaders.set(module, dispatch);
  return makeRequire(module, resolveRequest);
}

// A module that threw while loading is forgotten: the next `require` tries again.
function forget(filename, module, parent) {
  delete cache[filename];
  const children = parent === undefined || parent === null ? undefined : parent.children;
  if (children) {
    const index = children.indexOf(module);
    if (index !== -1) children.splice(index, 1);
  }
}

// Loads (once) the CommonJS module `filename`: `run(module, require)` runs its code.
export function load(filename, dirname, paths, parent, isMain, dispatch, resolveRequest, run) {
  const cached = cache[filename];
  if (cached !== undefined) {
    updateChildren(parent, cached, true);
    return cached.exports;
  }
  const module = new Module(filename, dirname, parent);
  if (isMain) {
    mainModule = module;
    module.id = ".";
  }
  cache[filename] = module;
  let threw = true;
  try {
    module.filename = filename;
    module.paths = paths;
    loaders.set(module, dispatch);
    run(module, makeRequire(module, resolveRequest));
    module.loaded = true;
    threw = false;
  } finally {
    if (threw) forget(filename, module, parent);
  }
  return module.exports;
}

// `require` of an ES module: `evaluate()` runs it and gives what `require` returns.
export function loadModule(filename, dirname, paths, parent, evaluate) {
  const cached = cache[filename];
  if (cached !== undefined) {
    updateChildren(parent, cached, true);
    return cached.exports;
  }
  const module = new Module(filename, dirname, parent);
  cache[filename] = module;
  let threw = true;
  try {
    module.filename = filename;
    module.paths = paths;
    module.exports = evaluate();
    module.loaded = true;
    threw = false;
  } finally {
    if (threw) forget(filename, module, parent);
  }
  return module.exports;
}

export function notFound(request, parent, resolveOnly) {
  if (typeof globalThis.__velaDynamicRequire === "function") {
    const resolved = globalThis.__velaDynamicRequire(request, parent, cache, Boolean(resolveOnly));
    if (resolved !== undefined) return resolved.value;
  }
  const stack = [];
  for (let cursor = parent; cursor; cursor = parents.get(cursor)) {
    stack.push(cursor.filename || cursor.id);
  }
  let message = "Cannot find module '" + request + "'";
  if (stack.length > 0) message += "\nRequire stack:\n- " + stack.join("\n- ");
  const error = new Error(message);
  error.code = "MODULE_NOT_FOUND";
  error.requireStack = stack;
  throw error;
}

// A resolution error, as Node's internal errors are made: `code` an own property,
// `toString` giving "Error [CODE]: message".
export function failed(code, message, typeError) {
  const error = typeError ? new TypeError(message) : new Error(message);
  if (code !== "MODULE_NOT_FOUND") {
    Object.defineProperty(error, "toString", {
      value: function () {
        return this.name + " [" + code + "]: " + this.message;
      },
      writable: true,
      configurable: true,
    });
  }
  error.code = code;
  throw error;
}

// `require` of an ES module that awaits at its top level (or imports one that does).
export function requireAsyncModule(filename, parent) {
  const stack = [];
  for (let cursor = parent; cursor; cursor = parents.get(cursor)) {
    stack.push(cursor.filename || cursor.id);
  }
  let message =
    "require() cannot be used on an ESM graph with top-level await. Use import() instead. To see where the top-level await comes from, use --experimental-print-required-tla.\nRequired module: " +
    filename;
  if (stack.length > 0) message += "\nRequire stack:\n- " + stack.join("\n- ");
  failed("ERR_REQUIRE_ASYNC_MODULE", message, false);
}

// Before Node 22.12, `require` of an ES module throws.
export function requireModuleError(filename, parent) {
  const error = new Error(
    "require() of ES Module " + filename + " from " + parent.filename + " not supported.\nInstead change the require of " + filename + " to a dynamic import() which is available in all CommonJS modules.",
  );
  error.code = "ERR_REQUIRE_ESM";
  throw error;
}

// An export an ES module imports from a CommonJS one: an own property of its
// `module.exports` when it loaded; a getter that throws gives `undefined`.
export function value(exports, name) {
  if (!hasOwnProperty.call(exports, name)) return undefined;
  try {
    return exports[name];
  } catch {
    return undefined;
  }
}
"#;

/// Its specifier, which no program can write (`%`).
pub(crate) const RUNTIME_SPECIFIER: &str = "%commonjs";

/// Node's `Module._nodeModulePaths(dir)`: each `node_modules` folder from `dir` up.
pub(crate) fn node_module_paths(dir: &std::path::Path) -> Vec<String> {
    let mut paths = Vec::new();
    for here in dir.ancestors() {
        if here.file_name().is_some_and(|name| name == "node_modules") {
            continue;
        }
        paths.push(here.join("node_modules").display().to_string());
    }
    paths
}
