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
            let params: Vec<_> = function
                .params
                .iter()
                .map(|parameter| &parameter.pat)
                .collect();
            self.module.functions.extend(compile_function(
                name,
                &context,
                None,
                &params,
                &|builder| builder.statements(&body.stmts),
            )?);
        }
        let init = format!("{id}:@init");
        self.module.functions.extend(compile_function(
            init.clone(),
            &context,
            None,
            &[],
            &|builder| builder.statements(statements.iter().copied()),
        )?);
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
    /// The IR type of `reg`, proven by the operation that produced it.
    ty: Type,
}

#[derive(Clone, Copy)]
struct Binding {
    slot: u32,
    mutable: bool,
    /// The TypeScript annotation, if any. Evidence only.
    annotation: Option<Type>,
    /// Typed copy only: the concrete type this initialized, uncaptured slot always holds.
    typed: Option<Type>,
}

type Scope = BTreeMap<String, Binding>;

/// A point in the generic copy, just before a local write, where the typed copy resumes
/// when that write fails its guard. The block's parameters are the statement's live values.
#[derive(Clone, Copy)]
struct Resume {
    block: BlockId,
    live: usize,
}

enum Mode {
    /// Generic JavaScript operations only. When `resumable`, every local write starts a
    /// new block so the typed copy can deoptimize into it.
    Generic { resumable: bool },
    /// Uses type evidence. A failed guard jumps into the generic copy, which shares the frame.
    Typed {
        entry: BlockId,
        resumes: Vec<Resume>,
        captured: HashSet<u32>,
    },
}

struct OpenBlock {
    id: BlockId,
    params: Vec<(Reg, Type)>,
    instructions: Vec<Instruction>,
}

struct Builder<'a> {
    name: String,
    context: &'a Context<'a>,
    mode: Mode,
    blocks: Vec<Block>,
    slots: Vec<TypeSlot>,
    current: OpenBlock,
    /// Values of the current statement, in evaluation order. Both copies push exactly one
    /// value per evaluated expression, so positions line up at every resume point.
    live: Vec<(Reg, Type)>,
    scopes: Vec<Scope>,
    reachable: bool,
    next_reg: u32,
    next_block: u32,
    locals: u32,
    captures: u32,
    children: Vec<Function>,
    next_closure: u32,
    completion: Option<Reg>,
    /// Local writes lowered so far; numbers the resume points.
    sites: usize,
    /// Generic copy: resume points by write site.
    resumes: Vec<Resume>,
    /// Generic copy: slots some closure captures. They live in cells and are never typed.
    captured: HashSet<u32>,
    /// Typed copy: how many slots it types. Zero means the copy is not worth emitting.
    typed_slots: usize,
    /// Typed copy: the copies diverged, so the typed copy is discarded.
    broken: bool,
    /// Closure bodies are compiled by the first pass over a function only.
    compile_children: bool,
}

type Body<'s, 'a> = &'s dyn Fn(&mut Builder<'a>) -> Result<()>;

/// Lowers one function. With type evidence the result holds two copies that share one frame:
/// the typed copy is the entry, and every guard it fails jumps into the generic copy at the
/// matching point, so wrong annotations still produce ordinary JavaScript results.
fn compile_function<'a>(
    name: String,
    context: &'a Context<'a>,
    inherited: Option<&[(String, Binding)]>,
    params: &[&ast::Pat],
    body: Body<'_, 'a>,
) -> Result<Vec<Function>> {
    let typed = context.options.use_type_evidence;
    let mut generic = Builder::new(
        name.clone(),
        context,
        Mode::Generic { resumable: typed },
        0,
        0,
    );
    generic.inherit(inherited);
    generic.parameters(params)?;
    body(&mut generic)?;
    generic.seal_end();
    if !typed {
        return Ok(generic.into_functions(Vec::new(), Vec::new()));
    }

    let resume_blocks: Vec<BlockId> = generic.resumes.iter().map(|resume| resume.block).collect();
    let mode = Mode::Typed {
        entry: BlockId(0),
        resumes: std::mem::take(&mut generic.resumes),
        captured: generic.captured.clone(),
    };
    let mut fast = Builder::new(
        name.clone(),
        context,
        mode,
        generic.next_reg,
        generic.next_block,
    );
    fast.compile_children = false;
    fast.inherit(inherited);
    fast.parameters(params)?;
    body(&mut fast)?;
    fast.seal_end();
    if fast.broken || fast.typed_slots == 0 {
        // Nothing to specialize: lower once more without the resume points.
        let mut plain = Builder::new(name, context, Mode::Generic { resumable: false }, 0, 0);
        plain.compile_children = false;
        plain.children = std::mem::take(&mut generic.children);
        plain.inherit(inherited);
        plain.parameters(params)?;
        body(&mut plain)?;
        plain.seal_end();
        return Ok(plain.into_functions(Vec::new(), Vec::new()));
    }
    debug_assert!(fast.children.is_empty());
    let targeted: HashSet<BlockId> = fast
        .blocks
        .iter()
        .flat_map(|block| edges(&block.terminator))
        .map(|target| target.block)
        .collect();
    for resume in resume_blocks {
        if !targeted.contains(&resume) {
            merge_into_predecessor(&mut generic.blocks, resume);
        }
    }
    Ok(generic.into_functions(fast.blocks, fast.slots))
}

fn edges(terminator: &Terminator) -> Vec<&Target> {
    match terminator {
        Terminator::Return(_) => vec![],
        Terminator::Jump(target) => vec![target],
        Terminator::Branch {
            on_true, on_false, ..
        }
        | Terminator::Guard {
            on_match: on_true,
            on_other: on_false,
            ..
        } => vec![on_true, on_false],
    }
}

/// Undoes the split at a resume point no guard jumps to. The split passes every live value
/// under its own register, so the joined block reads the same registers it did before.
fn merge_into_predecessor(blocks: &mut Vec<Block>, id: BlockId) {
    let Some(at) = blocks.iter().position(|block| block.id == id) else {
        return;
    };
    let mut predecessors = blocks
        .iter()
        .enumerate()
        .filter(|(_, block)| edges(&block.terminator).iter().any(|t| t.block == id));
    let (Some((before, _)), None) = (predecessors.next(), predecessors.next()) else {
        return;
    };
    let Terminator::Jump(jump) = &blocks[before].terminator else {
        return;
    };
    let same_registers = jump.args.len() == blocks[at].params.len()
        && jump
            .args
            .iter()
            .zip(&blocks[at].params)
            .all(|(arg, (param, _))| arg == param);
    if !same_registers {
        return;
    }
    let resumed = blocks.remove(at);
    let before = if before > at { before - 1 } else { before };
    blocks[before].instructions.extend(resumed.instructions);
    blocks[before].terminator = resumed.terminator;
}

impl<'a> Builder<'a> {
    fn new(
        name: String,
        context: &'a Context<'a>,
        mode: Mode,
        next_reg: u32,
        first_block: u32,
    ) -> Self {
        Self {
            name,
            context,
            mode,
            blocks: vec![],
            slots: vec![],
            live: vec![],
            scopes: vec![Scope::new()],
            reachable: true,
            current: OpenBlock {
                id: BlockId(first_block),
                params: vec![],
                instructions: vec![],
            },
            next_reg,
            next_block: first_block + 1,
            completion: None,
            locals: 0,
            captures: 0,
            children: vec![],
            next_closure: 0,
            sites: 0,
            resumes: vec![],
            captured: HashSet::new(),
            typed_slots: 0,
            broken: false,
            compile_children: true,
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

    fn value(&mut self, op: Op, ty: Type) -> ExprValue {
        let reg = self.emit(op);
        self.live.push((reg, ty));
        ExprValue { reg, ty }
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

    /// Opens a block with no parameters at a statement boundary.
    fn open(&mut self, id: BlockId) {
        self.open_with(id, vec![]);
        self.live.clear();
    }

    /// Opens a block inside a statement. The caller keeps `live` consistent with `params`.
    fn open_with(&mut self, id: BlockId, params: Vec<(Reg, Type)>) {
        self.current = OpenBlock {
            id,
            params,
            instructions: vec![],
        };
        self.reachable = true;
    }

    fn seal_end(&mut self) {
        if self.reachable {
            let reg = self.completion.unwrap_or_else(|| self.emit(Op::Undefined));
            self.seal(Terminator::Return(reg));
        }
    }

    /// The generic copy's function, with the typed copy's blocks placed first as the entry.
    fn into_functions(mut self, mut fast: Vec<Block>, type_slots: Vec<TypeSlot>) -> Vec<Function> {
        fast.append(&mut self.blocks);
        self.children.push(Function {
            name: self.name,
            locals: self.locals,
            captures: self.captures,
            blocks: fast,
            type_slots,
        });
        self.children
    }

    /// Closure bodies see every enclosing binding as a captured slot.
    fn inherit(&mut self, inherited: Option<&[(String, Binding)]>) {
        let Some(inherited) = inherited else {
            return;
        };
        for (symbol, binding) in inherited {
            let captured = Binding {
                slot: self.locals,
                typed: None,
                ..*binding
            };
            self.scopes[0].insert(symbol.clone(), captured);
            self.locals += 1;
        }
        self.captures = self.locals;
        self.scopes.push(Scope::new());
    }

    fn declare(
        &mut self,
        name: &ast::Ident,
        annotation: Option<Type>,
        mutable: bool,
    ) -> Result<u32> {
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
                mutable,
                annotation,
                typed: None,
            },
        );
        self.emit(Op::LocalDeclare(slot));
        Ok(slot)
    }

    fn binding(&self, name: &str) -> Option<Binding> {
        self.scopes
            .iter()
            .rev()
            .find_map(|scope| scope.get(name))
            .copied()
    }

    fn binding_mut(&mut self, name: &str) -> &mut Binding {
        self.scopes
            .iter_mut()
            .rev()
            .find_map(|scope| scope.get_mut(name))
            .expect("binding exists")
    }

    fn parameters(&mut self, parameters: &[&ast::Pat]) -> Result<()> {
        let mut bindings = Vec::new();
        let mut regs = Vec::new();
        for parameter in parameters {
            let ast::Pat::Ident(binding) = parameter else {
                return Err(self.error(*parameter, "only simple parameters are supported"));
            };
            if binding.id.sym == "this" {
                return Err(self.error(binding, "TypeScript this parameters are unsupported"));
            }
            let reg = self.reg();
            self.current.params.push((reg, Type::Value));
            regs.push((reg, Type::Value));
            bindings.push(binding);
        }
        if let Mode::Typed {
            entry, captured, ..
        } = &self.mode
        {
            // Parameters are declared in order, so their slots are known before declaring.
            let entry = *entry;
            let wanted: Vec<_> = bindings
                .iter()
                .enumerate()
                .map(|(i, binding)| {
                    annotation(binding).filter(|_| !captured.contains(&(self.locals + i as u32)))
                })
                .collect();
            self.guard_parameters(entry, &wanted, &mut regs);
        }
        for (binding, (reg, ty)) in bindings.into_iter().zip(regs) {
            let slot = self.declare(&binding.id, annotation(binding), true)?;
            if ty == Type::Value {
                self.emit(Op::LocalInit(slot, reg));
            } else {
                self.emit(Op::TypedSet(slot, reg));
                self.binding_mut(binding.id.sym.as_str()).typed = Some(ty);
            }
        }
        Ok(())
    }

    /// Checks annotated parameters once, at entry. Any mismatch runs the generic copy instead.
    fn guard_parameters(
        &mut self,
        generic_entry: BlockId,
        wanted: &[Option<Type>],
        regs: &mut [(Reg, Type)],
    ) {
        for ty in [Type::Number, Type::String, Type::Boolean] {
            let (checked, rest): (Vec<usize>, Vec<usize>) =
                (0..regs.len()).partition(|&i| wanted[i] == Some(ty));
            if checked.is_empty() {
                continue;
            }
            let values: Vec<Reg> = checked.iter().map(|&i| regs[i].0).collect();
            let mut args = values.clone();
            args.extend(rest.iter().map(|&i| regs[i].0));
            let cont = self.block();
            self.seal(Terminator::Guard {
                ty,
                values,
                on_match: Target { block: cont, args },
                on_other: Target {
                    block: generic_entry,
                    args: regs.iter().map(|&(reg, _)| reg).collect(),
                },
            });
            let fresh: Vec<Reg> = checked.iter().map(|_| self.reg()).collect();
            let mut params: Vec<_> = fresh.iter().map(|&reg| (reg, ty)).collect();
            params.extend(rest.iter().map(|&i| regs[i]));
            self.open_with(cont, params);
            for (&i, &reg) in checked.iter().zip(&fresh) {
                regs[i] = (reg, ty);
                self.slots.push(TypeSlot {
                    block: cont,
                    reg,
                    proposed: ty,
                    evidence: Evidence::Annotation,
                });
            }
            self.typed_slots += checked.len();
        }
    }

    /// Numbers a local write. The generic copy starts a resume block here.
    fn write_site(&mut self) -> usize {
        let site = self.sites;
        self.sites += 1;
        if let Mode::Generic { resumable: true } = self.mode {
            let block = self.block();
            let args = self.live.iter().map(|&(reg, _)| reg).collect();
            self.seal(Terminator::Jump(Target { block, args }));
            // The typed copy may arrive with more precise types; all are values here.
            for entry in &mut self.live {
                entry.1 = Type::Value;
            }
            self.open_with(block, self.live.clone());
            self.resumes.push(Resume {
                block,
                live: self.live.len(),
            });
        }
        site
    }

    /// Writes `value` (the last live value) to a local and returns it as an expression result.
    fn store(&mut self, symbol: &str, value: ExprValue, init: bool) -> ExprValue {
        let site = self.write_site();
        let value = match self.mode {
            Mode::Generic { resumable: true } => ExprValue {
                reg: value.reg,
                ty: Type::Value,
            },
            _ => value,
        };
        let binding = self.binding(symbol).expect("caller resolved the binding");
        let slot = binding.slot;
        let generic = if init {
            Op::LocalInit(slot, value.reg)
        } else {
            Op::LocalSet(slot, value.reg)
        };
        let Mode::Typed {
            resumes, captured, ..
        } = &self.mode
        else {
            self.emit(generic);
            return value;
        };
        let target = if !init {
            binding.typed
        } else if captured.contains(&slot) {
            None
        } else {
            match (binding.annotation, value.ty) {
                (Some(declared), Type::Value) => Some(declared),
                (Some(declared), actual) if declared == actual => Some(declared),
                // A statically wrong annotation would always deoptimize; keep it generic.
                (Some(_), _) | (None, Type::Value) => None,
                (None, actual) => Some(actual),
            }
        };
        let resume = resumes.get(site).copied();
        if init {
            self.binding_mut(symbol).typed = target;
            self.typed_slots += usize::from(target.is_some());
        }
        let Some(ty) = target else {
            self.emit(generic);
            return value;
        };
        if value.ty == ty {
            self.emit(Op::TypedSet(slot, value.reg));
            return value;
        }
        let Some(resume) = resume.filter(|resume| resume.live == self.live.len()) else {
            self.broken = true;
            self.emit(generic);
            return value;
        };
        let live: Vec<Reg> = self.live.iter().map(|&(reg, _)| reg).collect();
        let cont = self.block();
        let mut args = vec![value.reg];
        args.extend(&live);
        self.seal(Terminator::Guard {
            ty,
            values: vec![value.reg],
            on_match: Target { block: cont, args },
            on_other: Target {
                block: resume.block,
                args: live,
            },
        });
        let checked = self.reg();
        let mut params = vec![(checked, ty)];
        params.extend(self.live.iter().copied());
        self.open_with(cont, params);
        self.slots.push(TypeSlot {
            block: cont,
            reg: checked,
            proposed: ty,
            evidence: if binding.annotation.is_some() {
                Evidence::Annotation
            } else {
                Evidence::LocalInference
            },
        });
        self.emit(Op::TypedSet(slot, checked));
        value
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
                self.open(id);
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
        let params: Vec<_> = function
            .params
            .iter()
            .map(|parameter| &parameter.pat)
            .collect();
        let mentions = Mentions::of(|names| names.function(function));
        self.closure(&params, mentions, &|child| child.statements(&body.stmts))
    }

    /// A closure captures the enclosing bindings its body mentions, or all of them when
    /// `mentions` is None.
    fn closure(
        &mut self,
        params: &[&ast::Pat],
        mentions: Option<HashSet<String>>,
        body: Body<'_, 'a>,
    ) -> Result<ExprValue> {
        let index = self.next_closure;
        self.next_closure += 1;
        let name = format!("{}:@closure{index}", self.name);
        let mut inherited = Vec::new();
        let mut captures = Vec::new();
        for scope in &self.scopes {
            for (symbol, binding) in scope {
                if mentions.as_ref().is_none_or(|names| names.contains(symbol)) {
                    inherited.push((symbol.clone(), *binding));
                    captures.push(binding.slot);
                }
            }
        }
        // The body is compiled once, by the first generic pass; later passes reuse its name.
        if let Mode::Generic { .. } = self.mode
            && self.compile_children
        {
            self.captured.extend(&captures);
            let functions =
                compile_function(name.clone(), self.context, Some(&inherited), params, body)?;
            self.children.extend(functions);
        }
        Ok(self.value(
            Op::Closure {
                function: name,
                captures,
            },
            Type::Value,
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
                            self.value(Op::Undefined, Type::Value)
                        }
                        None => return Err(self.error(item, "const requires an initializer")),
                    };
                    self.store(binding.id.sym.as_str(), value, true);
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

    /// A boolean register for a branch. Comparisons already produce one.
    fn condition(&mut self, test: &ast::Expr) -> Result<Reg> {
        let test = self.expr(test)?;
        Ok(if test.ty == Type::Boolean {
            test.reg
        } else {
            self.emit(Op::Truthy(test.reg))
        })
    }

    fn if_statement(&mut self, statement: &ast::IfStmt) -> Result<()> {
        let condition = self.condition(&statement.test)?;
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
        self.open(yes);
        self.scoped(&statement.cons)?;
        let yes_reaches_join = self.jump_if_reachable(join);
        self.open(no);
        if let Some(alternate) = &statement.alt {
            self.scoped(alternate)?;
        }
        let no_reaches_join = self.jump_if_reachable(join);
        self.completion = None;
        if yes_reaches_join || no_reaches_join {
            self.open(join);
        }
        Ok(())
    }

    fn while_statement(&mut self, statement: &ast::WhileStmt) -> Result<()> {
        let header = self.block();
        let body = self.block();
        let exit = self.block();
        self.jump_if_reachable(header);
        self.open(header);
        let condition = self.condition(&statement.test)?;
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
        self.open(body);
        self.scoped(&statement.body)?;
        self.jump_if_reachable(header);
        self.completion = None;
        self.open(exit);
        Ok(())
    }

    fn expr(&mut self, expression: &ast::Expr) -> Result<ExprValue> {
        let (op, ty) = match expression {
            ast::Expr::Ident(ident) => {
                if let Some(binding) = self.binding(ident.sym.as_str()) {
                    match binding.typed {
                        Some(ty) => (Op::TypedGet(binding.slot, ty), ty),
                        None => (Op::LocalGet(binding.slot), Type::Value),
                    }
                } else if let Some(Callee::Local(function)) =
                    self.context.symbols.get(ident.sym.as_str())
                {
                    (
                        Op::Closure {
                            function: function.clone(),
                            captures: vec![],
                        },
                        Type::Value,
                    )
                } else if ident.sym == "undefined"
                    && !self.context.symbols.contains_key("undefined")
                {
                    (Op::Undefined, Type::Value)
                } else {
                    return Err(self.error(
                        ident,
                        format!("unsupported value or unknown binding {}", ident.sym),
                    ));
                }
            }
            ast::Expr::Lit(ast::Lit::Num(value)) => (Op::ConstNumber(value.value), Type::Number),
            ast::Expr::Lit(ast::Lit::Str(value)) => (
                Op::ConstString(value.value.as_wtf8().to_ill_formed_utf16().collect()),
                Type::String,
            ),
            ast::Expr::Lit(ast::Lit::Bool(value)) => (Op::ConstBoolean(value.value), Type::Boolean),
            ast::Expr::Lit(ast::Lit::Null(_)) => (Op::Null, Type::Value),
            ast::Expr::Paren(value) => return self.expr(&value.expr),
            ast::Expr::TsAs(value) => return self.expr(&value.expr),
            ast::Expr::TsNonNull(value) => return self.expr(&value.expr),
            ast::Expr::Unary(unary) if unary.op == ast::UnaryOp::Minus => {
                let value = self.expr(&unary.arg)?;
                if value.ty == Type::Number {
                    (Op::NumberNeg(value.reg), Type::Number)
                } else {
                    (Op::JsNeg(value.reg), Type::Number)
                }
            }
            ast::Expr::Arrow(arrow) if !arrow.is_async && !arrow.is_generator => {
                let params: Vec<_> = arrow.params.iter().collect();
                let mentions = Mentions::of(|names| match &*arrow.body {
                    ast::ArrowFunctionBody::FunctionBody(block) => names.stmts(&block.stmts),
                    ast::ArrowFunctionBody::Expr(expression) => names.expr(expression),
                });
                return self.closure(&params, mentions, &|child| {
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
                let both = |ty| left.ty == ty && right.ty == ty;
                let numeric = both(Type::Number);
                match binary.op {
                    Add if numeric => (Op::NumberAdd(a, b), Type::Number),
                    Add if both(Type::String) => (Op::StringAdd(a, b), Type::String),
                    Add if left.ty == Type::String || right.ty == Type::String => {
                        (Op::JsAdd(a, b), Type::String)
                    }
                    Add => (Op::JsAdd(a, b), Type::Value),
                    Sub if numeric => (Op::NumberSub(a, b), Type::Number),
                    Sub => (Op::JsSub(a, b), Type::Number),
                    Mul if numeric => (Op::NumberMul(a, b), Type::Number),
                    Mul => (Op::JsMul(a, b), Type::Number),
                    Div if numeric => (Op::NumberDiv(a, b), Type::Number),
                    Div => (Op::JsDiv(a, b), Type::Number),
                    Lt if numeric => (Op::NumberLess(a, b), Type::Boolean),
                    Lt => (Op::JsLess(a, b), Type::Boolean),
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
                return Ok(self.store(name.id.sym.as_str(), value, false));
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
                (op, Type::Value)
            }
            _ => return Err(self.error(expression, "unsupported expression")),
        };
        Ok(self.value(op, ty))
    }
}

/// Names a closure body mentions. Shadowing is rejected, so a mentioned name that is bound
/// outside the closure refers to that outer binding. Each method returns None when it meets
/// syntax this scan does not cover; the closure then captures everything.
#[derive(Default)]
struct Mentions(HashSet<String>);

impl Mentions {
    fn of(body: impl FnOnce(&mut Self) -> Option<()>) -> Option<HashSet<String>> {
        let mut mentions = Self::default();
        body(&mut mentions).map(|()| mentions.0)
    }

    fn expr(&mut self, expression: &ast::Expr) -> Option<()> {
        match expression {
            ast::Expr::Ident(ident) => {
                self.0.insert(ident.sym.to_string());
            }
            ast::Expr::Lit(_) => {}
            ast::Expr::Paren(value) => self.expr(&value.expr)?,
            ast::Expr::TsAs(value) => self.expr(&value.expr)?,
            ast::Expr::TsNonNull(value) => self.expr(&value.expr)?,
            ast::Expr::Unary(unary) => self.expr(&unary.arg)?,
            ast::Expr::Bin(binary) => {
                self.expr(&binary.left)?;
                self.expr(&binary.right)?;
            }
            ast::Expr::Assign(assignment) => {
                let ast::AssignTarget::Simple(ast::SimpleAssignTarget::Ident(name)) =
                    &assignment.left
                else {
                    return None;
                };
                self.0.insert(name.id.sym.to_string());
                self.expr(&assignment.right)?;
            }
            ast::Expr::Call(call) => {
                let ast::Callee::Expr(callee) = &call.callee else {
                    return None;
                };
                self.expr(callee)?;
                for arg in &call.args {
                    self.expr(&arg.expr)?;
                }
            }
            ast::Expr::Arrow(arrow) => match &*arrow.body {
                ast::ArrowFunctionBody::FunctionBody(block) => self.stmts(&block.stmts)?,
                ast::ArrowFunctionBody::Expr(expression) => self.expr(expression)?,
            },
            ast::Expr::Fn(function) => self.function(&function.function)?,
            _ => return None,
        }
        Some(())
    }

    fn function(&mut self, function: &ast::Function) -> Option<()> {
        self.stmts(&function.body.as_ref()?.stmts)
    }

    fn stmts(&mut self, statements: &[ast::Stmt]) -> Option<()> {
        statements
            .iter()
            .try_for_each(|statement| self.stmt(statement))
    }

    fn stmt(&mut self, statement: &ast::Stmt) -> Option<()> {
        match statement {
            ast::Stmt::Empty(_) => {}
            ast::Stmt::Block(block) => self.stmts(&block.stmts)?,
            ast::Stmt::Decl(ast::Decl::Var(declaration)) => {
                for item in &declaration.decls {
                    if let Some(init) = &item.init {
                        self.expr(init)?;
                    }
                }
            }
            ast::Stmt::Decl(ast::Decl::Fn(declaration)) => self.function(&declaration.function)?,
            ast::Stmt::Expr(expression) => self.expr(&expression.expr)?,
            ast::Stmt::Return(statement) => {
                if let Some(arg) = &statement.arg {
                    self.expr(arg)?;
                }
            }
            ast::Stmt::If(statement) => {
                self.expr(&statement.test)?;
                self.stmt(&statement.cons)?;
                if let Some(alternate) = &statement.alt {
                    self.stmt(alternate)?;
                }
            }
            ast::Stmt::While(statement) => {
                self.expr(&statement.test)?;
                self.stmt(&statement.body)?;
            }
            _ => return None,
        }
        Some(())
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
