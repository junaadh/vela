//! SWC parsing and lowering for the Vela prototype.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;
use std::path::{Path, PathBuf};
use swc_common::{FileName, SourceMap, Span, Spanned};
use swc_ecma_ast as ast;
use swc_ecma_parser::{Syntax, parse_file_as_module};
use vela_ir::*;

pub const ENTRY: &str = "@entry";

#[derive(Clone, Copy, Debug, Default)]
pub struct Options {
    pub use_type_evidence: bool,
}

#[derive(Debug)]
pub struct CompileError {
    pub source: String,
    pub line: usize,
    pub column: usize,
    pub message: String,
}

impl fmt::Display for CompileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.line == 0 {
            write!(f, "{}: {}", self.source, self.message)
        } else {
            write!(
                f,
                "{}:{}:{}: {}",
                self.source, self.line, self.column, self.message
            )
        }
    }
}

impl std::error::Error for CompileError {}

type Result<T> = std::result::Result<T, CompileError>;

struct Source {
    name: String,
    map: SourceMap,
    body: Vec<ast::ModuleItem>,
}

impl Source {
    fn parse(path: &Path, content: String) -> Result<Self> {
        let mut source = Self {
            name: path.display().to_string(),
            map: SourceMap::default(),
            body: Vec::new(),
        };
        let syntax = match path.extension().and_then(|ext| ext.to_str()) {
            Some("ts") => Syntax::Typescript(Default::default()),
            Some("js") => Syntax::Es(Default::default()),
            _ => return Err(source.error(None, "expected a .js or .ts source file")),
        };
        let file = source
            .map
            .new_source_file(FileName::Real(path.to_owned()).into(), content);
        let mut errors = Vec::new();
        let parsed =
            parse_file_as_module(&file, syntax, ast::EsVersion::latest(), None, &mut errors)
                .map_err(|error| source.error(Some(error.span()), error.kind().msg()))?;
        if let Some(error) = errors.first() {
            return Err(source.error(Some(error.span()), error.kind().msg()));
        }
        source.body = parsed.body;
        Ok(source)
    }

    fn error(&self, span: Option<Span>, message: impl Into<String>) -> CompileError {
        let (line, column) = span.filter(|span| !span.is_dummy()).map_or((0, 0), |span| {
            let location = self.map.lookup_char_pos(span.lo);
            (location.line, location.col.0 + 1)
        });
        CompileError {
            source: self.name.clone(),
            line,
            column,
            message: message.into(),
        }
    }
}

#[derive(Clone)]
enum Callee {
    Local(String),
    Host { module: String, export: String },
}

type Exports = HashMap<String, String>;

#[derive(Default)]
struct Compiler {
    module: Module,
    loading: HashSet<PathBuf>,
    loaded: HashMap<PathBuf, Exports>,
    initializers: Vec<String>,
    next_module: usize,
    options: Options,
}

pub fn compile_source(path: &Path, content: &str, options: Options) -> Result<Module> {
    let mut compiler = Compiler {
        options,
        ..Default::default()
    };
    compiler.lower(Source::parse(path, content.into())?, None)?;
    Ok(compiler.finish())
}

pub fn compile_file(path: &Path, options: Options) -> Result<Module> {
    let mut compiler = Compiler {
        options,
        ..Default::default()
    };
    compiler.load(path)?;
    Ok(compiler.finish())
}

impl Compiler {
    fn load(&mut self, path: &Path) -> Result<Exports> {
        let io_error = |error: std::io::Error| CompileError {
            source: path.display().to_string(),
            line: 0,
            column: 0,
            message: error.to_string(),
        };
        let path = path.canonicalize().map_err(io_error)?;
        if let Some(exports) = self.loaded.get(&path) {
            return Ok(exports.clone());
        }
        if !self.loading.insert(path.clone()) {
            return Err(CompileError {
                source: path.display().to_string(),
                line: 0,
                column: 0,
                message: "cyclic source imports are outside the prototype".into(),
            });
        }
        let content = std::fs::read_to_string(&path).map_err(io_error)?;
        let exports = self.lower(Source::parse(&path, content)?, path.parent())?;
        self.loading.remove(&path);
        self.loaded.insert(path, exports.clone());
        Ok(exports)
    }

    fn lower(&mut self, source: Source, base: Option<&Path>) -> Result<Exports> {
        let id = self.next_module;
        self.next_module += 1;
        let mut symbols = HashMap::new();
        let mut exports = HashMap::new();
        let mut functions = Vec::new();
        let mut statements = Vec::new();
        for item in &source.body {
            let (declaration, exported) = match item {
                ast::ModuleItem::Stmt(ast::Stmt::Decl(ast::Decl::Fn(declaration))) => {
                    (declaration, false)
                }
                ast::ModuleItem::ModuleDecl(ast::ModuleDecl::ExportDecl(ast::ExportDecl {
                    decl: ast::Decl::Fn(declaration),
                    ..
                })) => (declaration, true),
                ast::ModuleItem::ModuleDecl(ast::ModuleDecl::Import(import)) => {
                    if import.with.is_some() {
                        return Err(
                            source.error(Some(import.span), "import attributes are unsupported")
                        );
                    }
                    if import.type_only
                        || (!import.specifiers.is_empty()
                            && import
                                .specifiers
                                .iter()
                                .all(ast::ImportSpecifier::is_type_only))
                    {
                        continue;
                    }
                    let module = import.src.value.as_str().ok_or_else(|| {
                        source.error(Some(import.src.span), "module name must be valid UTF-8")
                    })?;
                    let dependency = if module.starts_with("./") || module.starts_with("../") {
                        let base = base.ok_or_else(|| {
                            source.error(Some(import.span), "relative imports require compile_file")
                        })?;
                        Some(self.load(&base.join(module))?)
                    } else {
                        if import.specifiers.is_empty() {
                            return Err(source
                                .error(Some(import.span), "host imports require named functions"));
                        }
                        None
                    };
                    for specifier in &import.specifiers {
                        let ast::ImportSpecifier::Named(named) = specifier else {
                            return Err(source.error(
                                Some(specifier.span()),
                                "only named imports are supported",
                            ));
                        };
                        if named.is_type_only {
                            continue;
                        }
                        let local = named.local.sym.to_string();
                        let export = match &named.imported {
                            Some(ast::ModuleExportName::Ident(name)) => name.sym.to_string(),
                            Some(ast::ModuleExportName::Str(name)) => name
                                .value
                                .as_str()
                                .ok_or_else(|| {
                                    source.error(Some(name.span), "export name must be valid UTF-8")
                                })?
                                .to_owned(),
                            None => local.clone(),
                        };
                        let callee = if let Some(exports) = &dependency {
                            Callee::Local(
                                exports
                                    .get(&export)
                                    .ok_or_else(|| {
                                        source.error(
                                            Some(named.span),
                                            format!("{module} has no function export {export}"),
                                        )
                                    })?
                                    .clone(),
                            )
                        } else {
                            Callee::Host {
                                module: module.into(),
                                export,
                            }
                        };
                        if symbols.insert(local, callee).is_some() {
                            return Err(source.error(Some(named.span), "duplicate module binding"));
                        }
                    }
                    continue;
                }
                ast::ModuleItem::Stmt(statement) => {
                    statements.push(statement);
                    continue;
                }
                _ => return Err(source.error(Some(item.span()), "unsupported module declaration")),
            };
            let local = declaration.ident.sym.to_string();
            let name = format!("{id}:{local}");
            if symbols
                .insert(local.clone(), Callee::Local(name.clone()))
                .is_some()
            {
                return Err(source.error(Some(declaration.ident.span), "duplicate module binding"));
            }
            if exported {
                exports.insert(local, name.clone());
            }
            functions.push((name, declaration));
        }

        let context = Context {
            source: &source,
            symbols: &symbols,
            options: self.options,
        };
        for (name, declaration) in functions {
            let function = &declaration.function;
            let body = function
                .body
                .as_ref()
                .ok_or_else(|| source.error(Some(function.span), "function requires a body"))?;
            if function.is_async || function.is_generator || declaration.declare {
                return Err(source.error(
                    Some(function.span),
                    "only ordinary synchronous functions are supported",
                ));
            }
            let mut builder = Builder::new(name, &context);
            builder.parameters(function.params.iter().map(|parameter| &parameter.pat))?;
            builder.statements(&body.stmts)?;
            self.module.functions.extend(builder.finish());
        }
        let init = format!("{id}:@init");
        let mut builder = Builder::new(init.clone(), &context);
        builder.statements(statements)?;
        self.module.functions.extend(builder.finish());
        self.initializers.push(init);
        Ok(exports)
    }

    fn finish(mut self) -> Module {
        let instructions: Vec<_> = self
            .initializers
            .into_iter()
            .enumerate()
            .map(|(index, function)| Instruction {
                dst: Reg(index as u32),
                op: Op::Call {
                    function,
                    args: vec![],
                },
            })
            .collect();
        let result = instructions
            .last()
            .expect("source graph always has an initializer")
            .dst;
        self.module.functions.push(Function {
            name: ENTRY.into(),
            locals: 0,
            captures: 0,
            blocks: vec![Block {
                id: BlockId(0),
                params: vec![],
                instructions,
                terminator: Terminator::Return(result),
            }],
            type_slots: vec![],
        });
        self.module
    }
}

struct Context<'a> {
    source: &'a Source,
    symbols: &'a HashMap<String, Callee>,
    options: Options,
}

#[derive(Clone, Copy)]
struct ExprValue {
    reg: Reg,
    hint: Option<Type>,
}

#[derive(Clone, Copy)]
struct Binding {
    slot: u32,
    hint: Option<Type>,
    mutable: bool,
}

type Scope = BTreeMap<String, Binding>;

struct OpenBlock {
    id: BlockId,
    params: Vec<(Reg, Type)>,
    instructions: Vec<Instruction>,
}

struct Builder<'a> {
    name: String,
    context: &'a Context<'a>,
    blocks: Vec<Block>,
    slots: Vec<TypeSlot>,
    current: OpenBlock,
    live: Vec<Reg>,
    scopes: Vec<Scope>,
    reachable: bool,
    next_reg: u32,
    next_block: u32,
    locals: u32,
    captures: u32,
    children: Vec<Function>,
    next_closure: u32,
    completion: Option<Reg>,
}

impl<'a> Builder<'a> {
    fn new(name: String, context: &'a Context<'a>) -> Self {
        Self {
            name,
            context,
            blocks: vec![],
            slots: vec![],
            live: vec![],
            scopes: vec![Scope::new()],
            reachable: true,
            current: OpenBlock {
                id: BlockId(0),
                params: vec![],
                instructions: vec![],
            },
            next_reg: 0,
            next_block: 1,
            completion: None,
            locals: 0,
            captures: 0,
            children: vec![],
            next_closure: 0,
        }
    }

    fn error(&self, node: &impl Spanned, message: impl Into<String>) -> CompileError {
        self.context.source.error(Some(node.span()), message)
    }

    fn reg(&mut self) -> Reg {
        let reg = Reg(self.next_reg);
        self.next_reg += 1;
        reg
    }

    fn block(&mut self) -> BlockId {
        let id = BlockId(self.next_block);
        self.next_block += 1;
        id
    }

    fn emit(&mut self, op: Op) -> Reg {
        let dst = self.reg();
        self.current.instructions.push(Instruction { dst, op });
        dst
    }

    fn value(&mut self, op: Op, hint: Option<Type>) -> ExprValue {
        let reg = self.emit(op);
        self.live.push(reg);
        ExprValue { reg, hint }
    }

    fn seal(&mut self, terminator: Terminator) {
        self.blocks.push(Block {
            id: self.current.id,
            params: std::mem::take(&mut self.current.params),
            instructions: std::mem::take(&mut self.current.instructions),
            terminator,
        });
        self.reachable = false;
    }

    fn open(&mut self, id: BlockId, values: Vec<Reg>, typed: &[(Reg, Type)]) {
        let params = typed
            .iter()
            .copied()
            .chain(values.iter().map(|&reg| (reg, Type::Value)))
            .collect();
        self.current = OpenBlock {
            id,
            params,
            instructions: vec![],
        };
        self.live = values;
        self.reachable = true;
    }

    fn finish(mut self) -> Vec<Function> {
        if self.reachable {
            let reg = self.completion.unwrap_or_else(|| self.emit(Op::Undefined));
            self.seal(Terminator::Return(reg));
        }
        self.children.push(Function {
            name: self.name,
            locals: self.locals,
            captures: self.captures,
            blocks: self.blocks,
            type_slots: self.slots,
        });
        self.children
    }

    fn declare(&mut self, name: &ast::Ident, hint: Option<Type>, mutable: bool) -> Result<u32> {
        let symbol = name.sym.as_str();
        if symbol == "undefined"
            || self.scopes.iter().any(|scope| scope.contains_key(symbol))
            || self.context.symbols.contains_key(symbol)
        {
            return Err(self.error(
                name,
                "shadowing and duplicate bindings are outside the prototype",
            ));
        }
        let slot = self.locals;
        self.locals += 1;
        self.scopes.last_mut().unwrap().insert(
            symbol.into(),
            Binding {
                slot,
                hint,
                mutable,
            },
        );
        self.emit(Op::LocalDeclare(slot));
        Ok(slot)
    }

    fn parameters<'b>(&mut self, parameters: impl IntoIterator<Item = &'b ast::Pat>) -> Result<()> {
        for parameter in parameters {
            let ast::Pat::Ident(binding) = parameter else {
                return Err(self.error(parameter, "only simple parameters are supported"));
            };
            if binding.id.sym == "this" {
                return Err(self.error(binding, "TypeScript this parameters are unsupported"));
            }
            let hint = annotation(binding);
            let reg = self.reg();
            self.current.params.push((reg, Type::Value));
            self.live.push(reg);
            let slot = self.declare(&binding.id, hint, true)?;
            self.emit(Op::LocalInit(slot, reg));
            if let Some(proposed) = hint {
                self.slots.push(TypeSlot {
                    block: self.current.id,
                    reg,
                    proposed,
                    evidence: Evidence::Annotation,
                });
            }
        }
        Ok(())
    }

    fn binding(&self, name: &str) -> Option<Binding> {
        self.scopes
            .iter()
            .rev()
            .find_map(|scope| scope.get(name))
            .copied()
    }

    fn statements<'b>(
        &mut self,
        statements: impl IntoIterator<Item = &'b ast::Stmt>,
    ) -> Result<()> {
        let statements: Vec<_> = statements.into_iter().collect();
        for statement in &statements {
            match statement {
                ast::Stmt::Decl(ast::Decl::Var(declaration))
                    if declaration.kind != ast::VarDeclKind::Var && !declaration.declare =>
                {
                    for item in &declaration.decls {
                        let ast::Pat::Ident(binding) = &item.name else {
                            return Err(self.error(item, "destructuring is unsupported"));
                        };
                        self.declare(
                            &binding.id,
                            annotation(binding),
                            declaration.kind == ast::VarDeclKind::Let,
                        )?;
                    }
                }
                ast::Stmt::Decl(ast::Decl::Fn(declaration)) => {
                    self.declare(&declaration.ident, None, true)?;
                }
                _ => {}
            }
        }
        for statement in &statements {
            if let ast::Stmt::Decl(ast::Decl::Fn(declaration)) = statement {
                let closure = self.function_expr(&declaration.function)?;
                let binding = self.binding(declaration.ident.sym.as_str()).unwrap();
                self.emit(Op::LocalInit(binding.slot, closure.reg));
            }
        }
        let mut detached = false;
        for statement in statements {
            self.live.clear();
            if self.scopes.len() == 1 {
                self.completion = None;
            }
            if !self.reachable {
                let id = self.block();
                self.open(id, vec![], &[]);
                detached = true;
            }
            self.statement(statement)?;
        }
        if detached && self.reachable {
            let undefined = self.emit(Op::Undefined);
            self.seal(Terminator::Return(undefined));
        }
        Ok(())
    }

    fn function_expr(&mut self, function: &ast::Function) -> Result<ExprValue> {
        let body = function
            .body
            .as_ref()
            .ok_or_else(|| self.error(function, "function requires a body"))?;
        if function.is_async || function.is_generator {
            return Err(self.error(
                function,
                "only ordinary synchronous functions are supported",
            ));
        }
        self.closure(
            function.params.iter().map(|parameter| &parameter.pat),
            |child| child.statements(&body.stmts),
        )
    }

    fn closure<'b>(
        &mut self,
        parameters: impl IntoIterator<Item = &'b ast::Pat>,
        body: impl FnOnce(&mut Builder<'a>) -> Result<()>,
    ) -> Result<ExprValue> {
        let index = self.next_closure;
        self.next_closure += 1;
        let name = format!("{}:@closure{index}", self.name);
        let mut child = Builder::new(name.clone(), self.context);
        let mut captures = Vec::new();
        for scope in &self.scopes {
            for (symbol, binding) in scope {
                let mut captured = *binding;
                captured.slot = child.locals;
                child.scopes[0].insert(symbol.clone(), captured);
                child.locals += 1;
                captures.push(binding.slot);
            }
        }
        child.captures = child.locals;
        child.scopes.push(Scope::new());
        child.parameters(parameters)?;
        body(&mut child)?;
        self.children.extend(child.finish());
        Ok(self.value(
            Op::Closure {
                function: name,
                captures,
            },
            None,
        ))
    }

    fn scoped(&mut self, statement: &ast::Stmt) -> Result<()> {
        self.scopes.push(Scope::new());
        let result = self.statements([statement]);
        self.scopes.pop();
        result
    }

    fn statement(&mut self, statement: &ast::Stmt) -> Result<()> {
        match statement {
            ast::Stmt::Empty(_) => {}
            ast::Stmt::Block(block) => {
                self.scopes.push(Scope::new());
                self.statements(&block.stmts)?;
                self.scopes.pop();
            }
            ast::Stmt::Decl(ast::Decl::Var(declaration))
                if declaration.kind != ast::VarDeclKind::Var && !declaration.declare =>
            {
                for item in &declaration.decls {
                    let ast::Pat::Ident(binding) = &item.name else {
                        return Err(self.error(item, "destructuring is unsupported"));
                    };
                    let value = match &item.init {
                        Some(expression) => self.expr(expression)?,
                        None if declaration.kind == ast::VarDeclKind::Let => {
                            self.value(Op::Undefined, None)
                        }
                        None => return Err(self.error(item, "const requires an initializer")),
                    };
                    let proposed = annotation(binding);
                    let local = self
                        .scopes
                        .last_mut()
                        .unwrap()
                        .get_mut(binding.id.sym.as_str())
                        .unwrap();
                    local.hint = proposed.or(value.hint);
                    let slot = local.slot;
                    let reg = self.emit(Op::LocalInit(slot, value.reg));
                    if let Some(proposed) = proposed {
                        self.slots.push(TypeSlot {
                            block: self.current.id,
                            reg,
                            proposed,
                            evidence: Evidence::Annotation,
                        });
                    }
                }
            }
            ast::Stmt::Decl(ast::Decl::Fn(_)) => {}
            ast::Stmt::Expr(expression) => {
                let value = self.expr(&expression.expr)?;
                // Only top-level, straight-line expression statements define the CLI result.
                if self.name.ends_with(":@init") && self.scopes.len() == 1 {
                    self.completion = Some(value.reg);
                }
            }
            ast::Stmt::Return(statement) => {
                let reg = match &statement.arg {
                    Some(expression) => self.expr(expression)?.reg,
                    None => self.emit(Op::Undefined),
                };
                self.seal(Terminator::Return(reg));
            }
            ast::Stmt::If(statement) => self.if_statement(statement)?,
            ast::Stmt::While(statement) => self.while_statement(statement)?,
            _ => return Err(self.error(statement, "unsupported statement")),
        }
        Ok(())
    }

    fn jump_if_reachable(&mut self, block: BlockId) -> bool {
        if !self.reachable {
            return false;
        }
        self.seal(Terminator::Jump(Target {
            block,
            args: vec![],
        }));
        true
    }

    fn if_statement(&mut self, statement: &ast::IfStmt) -> Result<()> {
        let test = self.expr(&statement.test)?;
        let condition = self.emit(Op::Truthy(test.reg));
        let yes = self.block();
        let no = self.block();
        let join = self.block();
        self.seal(Terminator::Branch {
            condition,
            on_true: Target {
                block: yes,
                args: vec![],
            },
            on_false: Target {
                block: no,
                args: vec![],
            },
        });
        self.open(yes, vec![], &[]);
        self.scoped(&statement.cons)?;
        let yes_reaches_join = self.jump_if_reachable(join);
        self.open(no, vec![], &[]);
        if let Some(alternate) = &statement.alt {
            self.scoped(alternate)?;
        }
        let no_reaches_join = self.jump_if_reachable(join);
        self.completion = None;
        if yes_reaches_join || no_reaches_join {
            self.open(join, vec![], &[]);
        }
        Ok(())
    }

    fn while_statement(&mut self, statement: &ast::WhileStmt) -> Result<()> {
        let header = self.block();
        let body = self.block();
        let exit = self.block();
        self.jump_if_reachable(header);
        self.open(header, vec![], &[]);
        let test = self.expr(&statement.test)?;
        let condition = self.emit(Op::Truthy(test.reg));
        self.seal(Terminator::Branch {
            condition,
            on_true: Target {
                block: body,
                args: vec![],
            },
            on_false: Target {
                block: exit,
                args: vec![],
            },
        });
        self.open(body, vec![], &[]);
        self.scoped(&statement.body)?;
        self.jump_if_reachable(header);
        self.completion = None;
        self.open(exit, vec![], &[]);
        Ok(())
    }

    fn expr(&mut self, expression: &ast::Expr) -> Result<ExprValue> {
        let (op, hint) = match expression {
            ast::Expr::Ident(ident) => {
                if let Some(binding) = self.binding(ident.sym.as_str()) {
                    (Op::LocalGet(binding.slot), binding.hint)
                } else if let Some(Callee::Local(function)) =
                    self.context.symbols.get(ident.sym.as_str())
                {
                    (
                        Op::Closure {
                            function: function.clone(),
                            captures: vec![],
                        },
                        None,
                    )
                } else if ident.sym == "undefined"
                    && !self.context.symbols.contains_key("undefined")
                {
                    (Op::Undefined, None)
                } else {
                    return Err(self.error(
                        ident,
                        format!("unsupported value or unknown binding {}", ident.sym),
                    ));
                }
            }
            ast::Expr::Lit(ast::Lit::Num(value)) => {
                return Ok(self.literal(Op::ConstNumber(value.value), Type::Number));
            }
            ast::Expr::Lit(ast::Lit::Str(value)) => {
                return Ok(self.literal(
                    Op::ConstString(value.value.as_wtf8().to_ill_formed_utf16().collect()),
                    Type::String,
                ));
            }
            ast::Expr::Lit(ast::Lit::Bool(value)) => {
                return Ok(self.literal(Op::ConstBoolean(value.value), Type::Boolean));
            }
            ast::Expr::Lit(ast::Lit::Null(_)) => (Op::Null, None),
            ast::Expr::Paren(value) => return self.expr(&value.expr),
            ast::Expr::TsAs(value) => return self.expr(&value.expr),
            ast::Expr::TsNonNull(value) => return self.expr(&value.expr),
            ast::Expr::Unary(unary) if unary.op == ast::UnaryOp::Minus => {
                let value = self.expr(&unary.arg)?;
                (Op::JsNeg(value.reg), Some(Type::Number))
            }
            ast::Expr::Arrow(arrow) if !arrow.is_async && !arrow.is_generator => {
                return self.closure(&arrow.params, |child| {
                    match &*arrow.body {
                        ast::ArrowFunctionBody::FunctionBody(block) => {
                            child.statements(&block.stmts)?
                        }
                        ast::ArrowFunctionBody::Expr(expression) => {
                            let result = child.expr(expression)?;
                            child.seal(Terminator::Return(result.reg));
                        }
                    }
                    Ok(())
                });
            }
            ast::Expr::Fn(function) if function.ident.is_none() => {
                return self.function_expr(&function.function);
            }
            ast::Expr::Bin(binary) => {
                let left = self.expr(&binary.left)?;
                let right = self.expr(&binary.right)?;
                use ast::BinaryOp::*;
                let (a, b) = (left.reg, right.reg);
                match binary.op {
                    Add => {
                        if self.context.options.use_type_evidence
                            && left.hint == right.hint
                            && let Some(ty @ (Type::Number | Type::String)) = left.hint
                        {
                            return Ok(self.special_add(ty, a, b));
                        }
                        (Op::JsAdd(a, b), None)
                    }
                    Sub => (Op::JsSub(a, b), Some(Type::Number)),
                    Mul => (Op::JsMul(a, b), Some(Type::Number)),
                    Div => (Op::JsDiv(a, b), Some(Type::Number)),
                    Lt => (Op::JsLess(a, b), Some(Type::Boolean)),
                    _ => return Err(self.error(binary, "unsupported binary operator")),
                }
            }
            ast::Expr::Assign(assignment) if assignment.op == ast::AssignOp::Assign => {
                let ast::AssignTarget::Simple(ast::SimpleAssignTarget::Ident(name)) =
                    &assignment.left
                else {
                    return Err(
                        self.error(assignment, "only simple local assignments are supported")
                    );
                };
                let Some(binding) = self.binding(name.id.sym.as_str()) else {
                    return Err(self.error(name, "assignment to unknown binding"));
                };
                if !binding.mutable {
                    return Err(self.error(name, "assignment to const is unsupported"));
                }
                let value = self.expr(&assignment.right)?;
                self.emit(Op::LocalSet(binding.slot, value.reg));
                return Ok(value);
            }
            ast::Expr::Call(call) => {
                let ast::Callee::Expr(callee) = &call.callee else {
                    return Err(self.error(call, "unsupported call target"));
                };
                let direct = match &**callee {
                    ast::Expr::Ident(ident) => self.context.symbols.get(ident.sym.as_str()),
                    _ => None,
                };
                let dynamic = if direct.is_none() {
                    Some(self.expr(callee)?.reg)
                } else {
                    None
                };
                let mut args = Vec::new();
                for arg in &call.args {
                    if arg.spread.is_some() {
                        return Err(self.error(arg, "spread arguments are unsupported"));
                    }
                    args.push(self.expr(&arg.expr)?.reg);
                }
                let op = match direct {
                    Some(Callee::Local(function)) => Op::Call {
                        function: function.clone(),
                        args,
                    },
                    Some(Callee::Host { module, export }) => Op::HostCall {
                        module: module.clone(),
                        export: export.clone(),
                        args,
                    },
                    None => Op::CallValue {
                        callee: dynamic.expect("dynamic callee"),
                        args,
                    },
                };
                (op, None)
            }
            _ => return Err(self.error(expression, "unsupported expression")),
        };
        Ok(self.value(op, hint))
    }

    fn literal(&mut self, op: Op, ty: Type) -> ExprValue {
        let reg = self.emit(op);
        let boxed = self.value(Op::ToValue(reg), Some(ty));
        self.slots.push(TypeSlot {
            block: self.current.id,
            reg: boxed.reg,
            proposed: ty,
            evidence: Evidence::LocalInference,
        });
        boxed
    }

    fn special_add(&mut self, ty: Type, left: Reg, right: Reg) -> ExprValue {
        let fast = self.block();
        let fallback = self.block();
        let join = self.block();
        let live = self.live.clone();
        let mut checked = vec![left, right];
        checked.extend(&live);
        self.seal(Terminator::Guard {
            ty,
            values: vec![left, right],
            on_match: Target {
                block: fast,
                args: checked,
            },
            on_other: Target {
                block: fallback,
                args: live.clone(),
            },
        });

        let a = self.reg();
        let b = self.reg();
        self.open(fast, live.clone(), &[(a, ty), (b, ty)]);
        let specialized = self.emit(match ty {
            Type::Number => Op::NumberAdd(a, b),
            Type::String => Op::StringAdd(a, b),
            _ => unreachable!(),
        });
        let boxed = self.emit(Op::ToValue(specialized));
        let mut args = live.clone();
        args.push(boxed);
        self.seal(Terminator::Jump(Target { block: join, args }));

        self.open(fallback, live.clone(), &[]);
        let generic = self.emit(Op::JsAdd(left, right));
        let mut args = live.clone();
        args.push(generic);
        self.seal(Terminator::Jump(Target { block: join, args }));

        let reg = self.reg();
        let mut params = live;
        params.push(reg);
        self.open(join, params, &[]);
        ExprValue {
            reg,
            hint: Some(ty),
        }
    }
}

fn annotation(binding: &ast::BindingIdent) -> Option<Type> {
    let ast::TsType::TsKeywordType(ty) = &*binding.type_ann.as_ref()?.type_ann else {
        return None;
    };
    match ty.kind {
        ast::TsKeywordTypeKind::TsNumberKeyword => Some(Type::Number),
        ast::TsKeywordTypeKind::TsStringKeyword => Some(Type::String),
        ast::TsKeywordTypeKind::TsBooleanKeyword => Some(Type::Boolean),
        _ => None,
    }
}
