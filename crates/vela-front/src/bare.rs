//! Programs without a runtime (see docs/bare.md): a strict part of TypeScript, made into C.
//!
//! There is no collector, no library and no interpreter in what this makes, so what would need one is
//! refused with its place. The C compiler does the optimizing. What a function gives is what it gives
//! when Vela or Node runs the same file: numbers are `f64`s, except where the code shows that one is a
//! whole number in a range (an `i32`, a loop's counter, a length), which then is kept as an integer.

use crate::packages::Files;
use crate::{CompileError, LoaderConfig, resolve_import};
use rustc_hash::{FxHashMap as HashMap, FxHashSet as HashSet};
use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use swc_common::{BytePos, EqIgnoreSpan, FileName, SourceMap, Span, Spanned};
use swc_ecma_ast as ast;
use swc_ecma_parser::{Syntax, TsSyntax, parse_file_as_module};
use swc_ecma_visit::{Visit, VisitMutWith, VisitWith};

mod longer;
mod small;

/// The C of a program, and the header of what it exports.
pub struct Made {
    pub code: String,
    pub header: String,
    /// The functions in the header.
    pub functions: Vec<Exported>,
    /// It has a `main`, where a program starts.
    pub starts: bool,
    /// The functions as C has them, for `vela:ffi`: a `.d.ts`.
    pub declarations: String,
    /// The files it was made of.
    pub files: Vec<PathBuf>,
    /// Where fractions come from: what is a `number` and nothing more, for a program that is to have none.
    pub fractions: Vec<CompileError>,
}

/// A function that the program exports.
pub struct Exported {
    pub name: String,
    /// For each parameter, whether it is an array, which C is given with its length.
    pub arrays: Vec<bool>,
    /// It is given objects, which are a program's own.
    pub objects: bool,
}

/// The largest whole number below which all are `f64`s.
const SAFE: i64 = (1 << 53) - 1;
/// As many elements as an array has in Node at most.
const LONGEST: i64 = 1 << 33;
/// The bytes that the arrays a function makes can have: they are on the stack.
const STACK: i64 = 64 << 10;

/// The type of an integer.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Whole {
    I8,
    U8,
    I16,
    U16,
    I32,
    U32,
    Usize,
    /// The two that are `bigint`s.
    I64,
    U64,
}

impl Whole {
    fn range(self) -> (i128, i128) {
        match self {
            Whole::I8 => (i8::MIN.into(), i8::MAX.into()),
            Whole::U8 => (0, u8::MAX.into()),
            Whole::I16 => (i16::MIN.into(), i16::MAX.into()),
            Whole::U16 => (0, u16::MAX.into()),
            Whole::I32 => (i32::MIN.into(), i32::MAX.into()),
            Whole::U32 => (0, u32::MAX.into()),
            Whole::Usize => (0, SAFE.into()),
            Whole::I64 => (i64::MIN.into(), i64::MAX.into()),
            Whole::U64 => (0, u64::MAX.into()),
        }
    }

    fn is_big(self) -> bool {
        matches!(self, Whole::I64 | Whole::U64)
    }

    /// What a value of this type is.
    fn kind(self) -> Kind {
        let (low, high) = self.range();
        if self.is_big() { Kind::Big(low, high) } else { Kind::Int(low as i64, high as i64) }
    }

    fn c(self) -> &'static str {
        match self {
            Whole::I8 => "int8_t",
            Whole::U8 => "uint8_t",
            Whole::I16 => "int16_t",
            Whole::U16 => "uint16_t",
            Whole::I32 => "int32_t",
            Whole::U32 => "uint32_t",
            Whole::Usize => "size_t",
            Whole::I64 => "int64_t",
            Whole::U64 => "uint64_t",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Whole::I8 => "i8",
            Whole::U8 => "u8",
            Whole::I16 => "i16",
            Whole::U16 => "u16",
            Whole::I32 => "i32",
            Whole::U32 => "u32",
            Whole::Usize => "usize",
            Whole::I64 => "i64",
            Whole::U64 => "u64",
        }
    }
}

/// The type of a number that `vela:ffi` has by this name.
fn number_type(name: &str) -> Option<Type> {
    Some(match name {
        "f64" => Type::F64,
        "f32" => Type::F32,
        _ => {
            let all = [Whole::I8, Whole::U8, Whole::I16, Whole::U16, Whole::I32, Whole::U32, Whole::Usize, Whole::I64, Whole::U64];
            Type::Whole(all.into_iter().find(|whole| whole.name() == name)?)
        }
    })
}

/// A class: its number, and its name in C.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Of {
    class: usize,
    c: &'static str,
}

/// What an array has.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Element {
    F64,
    F32,
    Whole(Whole),
    Clamped,
    /// Objects, one after another, and always the same ones.
    Object(Of),
}

impl Element {
    fn of(name: &str) -> Option<Self> {
        Some(match name {
            "Float64Array" => Element::F64,
            "Float32Array" => Element::F32,
            "Int8Array" => Element::Whole(Whole::I8),
            "Uint8Array" => Element::Whole(Whole::U8),
            "Int16Array" => Element::Whole(Whole::I16),
            "Uint16Array" => Element::Whole(Whole::U16),
            "Int32Array" => Element::Whole(Whole::I32),
            "Uint32Array" => Element::Whole(Whole::U32),
            "BigInt64Array" => Element::Whole(Whole::I64),
            "BigUint64Array" => Element::Whole(Whole::U64),
            "Uint8ClampedArray" => Element::Clamped,
            _ => return None,
        })
    }

    fn name(self) -> &'static str {
        match self {
            Element::F64 => "Float64Array",
            Element::F32 => "Float32Array",
            Element::Whole(Whole::I8) => "Int8Array",
            Element::Whole(Whole::U8) => "Uint8Array",
            Element::Whole(Whole::I16) => "Int16Array",
            Element::Whole(Whole::U16) => "Uint16Array",
            Element::Whole(Whole::I32) => "Int32Array",
            Element::Whole(Whole::U32 | Whole::Usize) => "Uint32Array",
            Element::Whole(Whole::I64) => "BigInt64Array",
            Element::Whole(Whole::U64) => "BigUint64Array",
            Element::Clamped => "Uint8ClampedArray",
            Element::Object(_) => "object[]",
        }
    }

    fn c(self) -> &'static str {
        match self {
            Element::F64 => "double",
            Element::F32 => "float",
            Element::Whole(whole) => whole.c(),
            Element::Clamped => "uint8_t",
            Element::Object(of) => of.c,
        }
    }

    fn size(self) -> i64 {
        match self {
            Element::F64 | Element::Whole(Whole::I64 | Whole::U64) => 8,
            Element::F32 | Element::Whole(Whole::I32 | Whole::U32) => 4,
            Element::Whole(Whole::I16 | Whole::U16) => 2,
            // Only for what a field can have.
            _ => 1,
        }
    }

    /// The type of its elements, when they are whole numbers.
    fn whole(self) -> Option<Whole> {
        match self {
            Element::F64 | Element::F32 | Element::Object(_) => None,
            Element::Whole(whole) => Some(whole),
            Element::Clamped => Some(Whole::U8),
        }
    }
}

/// A type that the code names.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Type {
    F64,
    F32,
    Whole(Whole),
    Bool,
    Array(Element),
    /// In C the address of it.
    Object(Of),
    Void,
}

impl Type {
    /// It in a `.d.ts` of C functions.
    fn name(self) -> &'static str {
        match self {
            Type::F64 => "f64",
            Type::F32 => "f32",
            Type::Whole(whole) => whole.name(),
            Type::Bool => "boolean",
            Type::Array(element) => element.name(),
            Type::Object(_) => "object",
            Type::Void => "void",
        }
    }

    fn c(self) -> String {
        match self {
            Type::F64 => "double".into(),
            Type::F32 => "float".into(),
            Type::Whole(whole) => whole.c().into(),
            Type::Bool => "bool".into(),
            Type::Array(element) => element.c().into(),
            Type::Object(of) => format!("{} *", of.c),
            Type::Void => "void".into(),
        }
    }
}

/// What an expression is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    F64,
    /// A whole number from the first to the second, and not -0: its C is an `int64_t`.
    Int(i64, i64),
    /// A `bigint` from the first to the second. Its C is a `uint64_t` that has its last 64 bits, also when it
    /// may have more of them.
    Big(i128, i128),
    Bool,
    Array(Element),
    /// A register of the hardware: its C is the address.
    Register(Whole),
    /// Its C is the address of it.
    Object(Of),
    Void,
    /// What was refused already.
    Wrong,
}

/// An expression in C. It does nothing but give a value: calls are made in statements before it.
#[derive(Clone, Debug)]
struct Value {
    code: String,
    kind: Kind,
    /// It as an `int32_t`, as `| 0` makes it one, where that is less to do.
    word: Option<String>,
    /// It is a `float`'s value.
    single: bool,
    /// Its whole part, when that is known without making it.
    whole: Option<Box<Value>>,
    /// A `bigint` that is `add`, `sub` or `mul` of two that 64 bits hold: these in C, of their types.
    made: Option<(&'static str, String, String)>,
}

impl Value {
    fn new(code: impl Into<String>, kind: Kind) -> Self {
        Value { code: code.into(), kind, word: None, single: false, whole: None, made: None }
    }

    /// A `bigint`, by its range: `None` when that is not known.
    fn big(code: String, range: Option<(i128, i128)>) -> Self {
        let (low, high) = range.unwrap_or((i128::MIN, i128::MAX));
        let code = if low == high { format!("UINT64_C({:#x})", low as u64) } else { code };
        Value::new(code, Kind::Big(low, high))
    }

    /// Done still when its value is known, unless it always `ends`: dividing by 0 does not.
    fn unless_fixed(self, code: &str, ends: bool) -> Self {
        if ends { self } else { Value { code: code.to_owned(), ..self } }
    }

    /// The type of 64 bits that holds this `bigint`.
    fn held_by(&self) -> Option<Whole> {
        let Kind::Big(low, high) = self.kind else { return None };
        [Whole::U64, Whole::I64].into_iter().find(|whole| low >= whole.range().0 && high <= whole.range().1)
    }

    fn float(&self) -> String {
        match self.kind {
            Kind::Int(low, high) if low == high => format!("{low}.0"),
            Kind::Int(..) => format!("(double)({})", self.code),
            _ => self.code.clone(),
        }
    }

    /// It as JavaScript's ToInt32 makes it.
    fn word(&self) -> String {
        if let Some(word) = &self.word {
            return word.clone();
        }
        match self.kind {
            Kind::Int(low, high) if low >= i32::MIN.into() && high <= i32::MAX.into() => format!("(int32_t)({})", self.code),
            Kind::Int(..) => format!("(int32_t)(uint32_t)(uint64_t)({})", self.code),
            _ => format!("v_word({})", self.code),
        }
    }

    fn is_number(&self) -> bool {
        matches!(self.kind, Kind::F64 | Kind::Int(..))
    }

    fn is_big(&self) -> bool {
        matches!(self.kind, Kind::Big(..))
    }
}

/// It was refused, with its place.
struct Refused;
type Result<T> = std::result::Result<T, Refused>;

#[derive(Clone)]
struct Local {
    c: String,
    kind: Kind,
    /// What it was said to be, when that is narrower than its kind.
    of: Option<Type>,
    constant: bool,
    /// A loop's counter, in the body: below the lengths of these arrays.
    below: Vec<String>,
}

/// A class: fields of types that are known, and functions for its objects.
struct Class {
    of: Of,
    fields: Vec<Field>,
    /// By name, their numbers among the functions; `constructor` too.
    methods: HashMap<String, usize>,
    /// All of it was read: before that there are no objects of it.
    ready: bool,
    size: i64,
}

#[derive(Clone)]
struct Field {
    name: String,
    of: Type,
    /// How many elements an array has.
    length: i64,
    /// What it is at first, in C.
    first: String,
}

struct Function {
    module: usize,
    c: String,
    parameters: Vec<(String, Type, Span)>,
    result: Type,
    body: Body,
    /// The parameters whose arrays it writes to, or gives to a function that does.
    writes: HashSet<usize>,
    /// The names of the fields that it can give other values, and `None` when that is not known.
    changes: Option<HashSet<String>>,
}

/// Whose a function is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kept {
    Module,
    /// The module's, and others can have it.
    Exported,
    /// A class's, which has it for its objects.
    Method(Of),
}

impl Kept {
    fn of(exported: bool) -> Self {
        if exported { Kept::Exported } else { Kept::Module }
    }
}

#[derive(Clone)]
enum Body {
    Block(Vec<ast::Stmt>, Span),
    Expression(Box<ast::Expr>),
    /// It is C's or assembly's, which is linked with the program: `declare function`.
    Elsewhere,
}

#[derive(Default)]
struct Module {
    path: PathBuf,
    shown: String,
    text: Arc<str>,
    start: BytePos,
    functions: HashMap<String, usize>,
    constants: HashMap<String, Value>,
    /// By the name here: the module and the name there, which is `*` for all of it.
    imports: HashMap<String, (usize, String)>,
    /// By the name for others: the module, and the name there.
    exports: Vec<(String, usize, String)>,
    /// All that these modules export.
    stars: Vec<usize>,
    types: HashMap<String, Type>,
    /// The names of types that are of `vela:ffi` here.
    native: HashMap<String, String>,
}

struct Program<'a> {
    map: Arc<SourceMap>,
    loader: &'a LoaderConfig,
    files: Files,
    modules: Vec<Module>,
    functions: Vec<Function>,
    classes: Vec<Class>,
    /// Their numbers, each after those of the objects in it.
    read: Vec<usize>,
    /// The C of what there is outside functions: arrays and objects that are there from the start.
    tables: String,
    /// How many elements an array has that is made here, by its name in C.
    sizes: HashMap<String, i64>,
    fractions: Vec<CompileError>,
    problems: Vec<CompileError>,
}

/// Makes C of the program whose main file is `main`: the functions that it exports.
pub fn compile(main: &Path, loader: &LoaderConfig) -> std::result::Result<Made, Vec<CompileError>> {
    let mut program =
        Program { map: Arc::default(), loader, files: Files::of(loader), modules: Vec::new(), functions: Vec::new(), classes: Vec::new(), read: Vec::new(), tables: String::new(), sizes: HashMap::default(), fractions: Vec::new(), problems: Vec::new() };
    let _ = program.module(main, None);
    if !program.problems.is_empty() {
        return Err(program.problems);
    }
    program.writes();
    program.changes();
    let made = program.made(main);
    if !program.problems.is_empty() {
        return Err(program.problems);
    }
    // What is wrong was told of the program as it is written, and it is one that can be made.
    if program.put_small() {
        program.changes();
        let code = program.made(main).code;
        if program.problems.is_empty() {
            return Ok(Made { code, ..made });
        }
    }
    Ok(made)
}

impl Program<'_> {
    fn refuse<T>(&mut self, module: usize, span: Span, message: impl Into<String>, help: Option<String>) -> Result<T> {
        let at = self.map.lookup_char_pos(span.lo);
        let of = &self.modules[module];
        let range = (span.lo.0 - of.start.0) as usize..(span.hi.0 - of.start.0) as usize;
        self.problems.push(CompileError {
            source: of.shown.clone(),
            line: at.line,
            column: at.col.0 + 1,
            message: message.into(),
            span: Some(range),
            text: Some(of.text.clone()),
            help,
            ..CompileError::default()
        });
        Err(Refused)
    }

    /// Keeps that `span` is a fraction, and how it would be none.
    fn fraction(&mut self, module: usize, span: Span, message: String, help: &str) {
        let _ = self.refuse::<()>(module, span, message, Some(help.to_owned()));
        self.fractions.extend(self.problems.pop());
    }

    /// Reads the module at `path`, which the import at `from` asks for, and those it imports: its number.
    fn module(&mut self, path: &Path, from: Option<(usize, Span)>) -> Result<usize> {
        if let Some(at) = self.modules.iter().position(|module| module.path == path) {
            return Ok(at);
        }
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) => {
                let message = format!("cannot read {}: {error}", path.display());
                return match from {
                    Some((module, span)) => self.refuse(module, span, message, None),
                    None => {
                        self.problems.push(CompileError { source: path.display().to_string(), message, ..CompileError::default() });
                        Err(Refused)
                    }
                };
            }
        };
        let file = self.map.new_source_file(FileName::Real(path.to_owned()).into(), text.clone());
        let at = self.modules.len();
        self.modules.push(Module { path: path.to_owned(), shown: path.display().to_string(), text: text.into(), start: file.start_pos, ..Module::default() });
        let mut errors = Vec::new();
        let parsed = parse_file_as_module(&file, Syntax::Typescript(TsSyntax::default()), ast::EsVersion::latest(), None, &mut errors);
        let mut module = match parsed {
            Ok(module) => module,
            Err(error) => {
                errors.push(error);
                ast::Module::default()
            }
        };
        for error in errors {
            let _ = self.refuse::<()>(at, error.span(), error.kind().msg(), None);
        }
        module.visit_mut_with(&mut longer::Longer::default());
        for item in &module.body {
            let class = match item {
                ast::ModuleItem::Stmt(ast::Stmt::Decl(ast::Decl::Class(class))) => class,
                ast::ModuleItem::ModuleDecl(ast::ModuleDecl::ExportDecl(export)) if export.decl.is_class() => export.decl.as_class().expect("it is one"),
                _ => continue,
            };
            let name = &*class.ident.sym;
            // The name is for C too, where there is one of each.
            let taken = self.classes.iter().any(|one| one.of.c == name) || !is_free(name);
            let c: &'static str = Box::leak(if taken { format!("v{at}_{}", plain(name)) } else { name.to_owned() }.into_boxed_str());
            let of = Of { class: self.classes.len(), c };
            self.classes.push(Class { of, fields: Vec::new(), methods: HashMap::default(), ready: false, size: 0 });
            self.modules[at].types.insert(name.to_owned(), Type::Object(of));
        }
        for item in &module.body {
            let _ = self.item(at, item);
        }
        Ok(at)
    }

    fn item(&mut self, at: usize, item: &ast::ModuleItem) -> Result<()> {
        match item {
            ast::ModuleItem::Stmt(ast::Stmt::Decl(declaration)) => self.declaration(at, declaration, false),
            ast::ModuleItem::Stmt(ast::Stmt::Empty(_)) => Ok(()),
            ast::ModuleItem::Stmt(ast::Stmt::Expr(statement)) if matches!(&*statement.expr, ast::Expr::Lit(ast::Lit::Str(_))) => Ok(()),
            ast::ModuleItem::ModuleDecl(ast::ModuleDecl::Import(import)) => self.import(at, import),
            ast::ModuleItem::ModuleDecl(ast::ModuleDecl::ExportDecl(export)) => self.declaration(at, &export.decl, true),
            ast::ModuleItem::ModuleDecl(ast::ModuleDecl::ExportNamed(export)) => {
                if export.type_only {
                    return Ok(());
                }
                let from = match &export.src {
                    Some(source) => self.resolved(at, source)?,
                    None => at,
                };
                for specifier in &export.specifiers {
                    let ast::ExportSpecifier::Named(named) = specifier else {
                        return self.refuse(at, specifier.span(), "a namespace is an object, which needs a runtime", None);
                    };
                    if named.is_type_only {
                        continue;
                    }
                    let (ast::ModuleExportName::Ident(original), exported) = (&named.orig, named.exported.as_ref().unwrap_or(&named.orig)) else {
                        return self.refuse(at, named.span, "a function for C has a name that C can use", None);
                    };
                    let ast::ModuleExportName::Ident(exported) = exported else {
                        return self.refuse(at, named.span, "a function for C has a name that C can use", None);
                    };
                    self.modules[at].exports.push((exported.sym.to_string(), from, original.sym.to_string()));
                }
                Ok(())
            }
            ast::ModuleItem::ModuleDecl(ast::ModuleDecl::ExportAll(all)) => {
                if !all.type_only {
                    let from = self.resolved(at, &all.src)?;
                    self.modules[at].stars.push(from);
                }
                Ok(())
            }
            ast::ModuleItem::ModuleDecl(ast::ModuleDecl::ExportDefaultDecl(_) | ast::ModuleDecl::ExportDefaultExpr(_)) => {
                self.refuse(at, item.span(), "a default export has no name for C", Some("give the function a name, and export that".into()))
            }
            _ => self.refuse(
                at,
                item.span(),
                "code outside functions runs when a program starts, and here nothing starts",
                Some("put it in a function that is exported".into()),
            ),
        }
    }

    fn resolved(&mut self, at: usize, source: &ast::Str) -> Result<usize> {
        let specifier = source.value.to_string_lossy().into_owned();
        let from = self.modules[at].path.display().to_string();
        match resolve_import(self.loader, &self.files, &specifier, &from, None, None) {
            Ok(url) if url.starts_with("file:") => {
                let path = crate::hooked::key(&url).0;
                self.module(&path, Some((at, source.span)))
            }
            Ok(_) => self.refuse(at, source.span, format!("'{specifier}' is a part of Vela's runtime, and there is none here"), None),
            Err(problem) => self.refuse(at, source.span, problem.message, None),
        }
    }

    fn import(&mut self, at: usize, import: &ast::ImportDecl) -> Result<()> {
        if import.src.value.as_str() == Some("vela:ffi") {
            for specifier in &import.specifiers {
                let ast::ImportSpecifier::Named(named) = specifier else {
                    return self.refuse(at, specifier.span(), "the types of 'vela:ffi' are imported by their names, in braces", None);
                };
                let name = match &named.imported {
                    Some(ast::ModuleExportName::Ident(name)) => name.sym.to_string(),
                    _ => named.local.sym.to_string(),
                };
                self.modules[at].native.insert(named.local.sym.to_string(), name);
            }
            return Ok(());
        }
        // A type of another module is an alias, which is read where it is.
        let from = self.resolved(at, &import.src)?;
        for specifier in &import.specifiers {
            let (local, name) = match specifier {
                ast::ImportSpecifier::Named(named) => match &named.imported {
                    Some(ast::ModuleExportName::Ident(name)) => (&named.local, name.sym.to_string()),
                    Some(name) => return self.refuse(at, name.span(), "a function for C has a name that C can use", None),
                    None => (&named.local, named.local.sym.to_string()),
                },
                _ => {
                    return self.refuse(at, specifier.span(), "a namespace is an object, which needs a runtime", Some("import the functions by their names, in braces".into()));
                }
            };
            if let Some(&of) = self.modules[from].types.get(&name) {
                self.modules[at].types.insert(local.sym.to_string(), of);
            }
            self.modules[at].imports.insert(local.sym.to_string(), (from, name));
        }
        Ok(())
    }

    fn declaration(&mut self, at: usize, declaration: &ast::Decl, exported: bool) -> Result<()> {
        match declaration {
            ast::Decl::Fn(function) => {
                let Some(body) = &function.function.body else {
                    if !function.declare {
                        // One more way to call a function that is further down.
                        return Ok(());
                    }
                    let name = &function.ident;
                    if !is_free(&name.sym) {
                        return self.refuse(at, name.span, format!("C cannot have a function named {}", name.sym), None);
                    }
                    let parameters: Vec<_> = function.function.params.iter().map(|parameter| &parameter.pat).collect();
                    return self.function(at, name, &parameters, function.function.return_type.as_deref(), Body::Elsewhere, Kept::Module);
                };
                if function.function.is_async || function.function.is_generator {
                    return self.refuse(at, function.ident.span, "a function that waits needs a runtime", None);
                }
                let parameters: Vec<_> = function.function.params.iter().map(|parameter| &parameter.pat).collect();
                let body = Body::Block(body.stmts.clone(), body.span);
                self.function(at, &function.ident, &parameters, function.function.return_type.as_deref(), body, Kept::of(exported))
            }
            ast::Decl::Var(declaration) => {
                for one in &declaration.decls {
                    let ast::Pat::Ident(name) = &one.name else {
                        return self.refuse(at, one.name.span(), "taking an object apart needs a runtime", None);
                    };
                    if let Some(ast::Expr::Arrow(arrow)) = one.init.as_deref() {
                        if arrow.is_async {
                            return self.refuse(at, arrow.span, "a function that waits needs a runtime", None);
                        }
                        let parameters: Vec<_> = arrow.params.iter().collect();
                        let body = match &*arrow.body {
                            ast::ArrowFunctionBody::FunctionBody(block) => Body::Block(block.stmts.clone(), block.span),
                            ast::ArrowFunctionBody::Expr(expression) => Body::Expression(expression.clone()),
                        };
                        self.function(at, &name.id, &parameters, arrow.return_type.as_deref(), body, Kept::of(exported))?;
                        continue;
                    }
                    let (ast::VarDeclKind::Const, Some(init)) = (declaration.kind, &one.init) else {
                        let help = "make it a const, or a parameter of the functions that use it";
                        return self.refuse(at, one.span, "a variable outside functions is state that is kept somewhere, and nothing keeps it here", Some(help.into()));
                    };
                    let of = match &name.type_ann {
                        Some(of) => Some(self.type_of(at, &of.type_ann)?),
                        None => None,
                    };
                    let mut lower = Lower::new(self, at, Type::Void);
                    let c = format!("v{at}_{}", plain(&name.id.sym));
                    lower.outside = true;
                    if let Some(local) = lower.made_here(init, &c)? {
                        let code = std::mem::take(&mut lower.out);
                        self.tables.push_str(&code);
                        self.modules[at].constants.insert(name.id.sym.to_string(), Value::new(local.c, local.kind));
                        if exported {
                            self.modules[at].exports.push((name.id.sym.to_string(), at, name.id.sym.to_string()));
                        }
                        continue;
                    }
                    let value = lower.expression(init)?;
                    if !lower.out.is_empty() || !(value.is_number() || matches!(value.kind, Kind::Bool | Kind::Big(..) | Kind::Register(_))) {
                        return self.refuse(at, init.span(), "a const outside functions is a number here, true or false, or a register", None);
                    }
                    let value = match of {
                        Some(of) => {
                            let code = lower.converted(&value, of, init.span())?;
                            lower.read(of, code)
                        }
                        None => value,
                    };
                    let value = Value { code: format!("({})", value.code), ..value };
                    let name = name.id.sym.to_string();
                    if exported {
                        self.modules[at].exports.push((name.clone(), at, name.clone()));
                    }
                    self.modules[at].constants.insert(name, value);
                }
                Ok(())
            }
            ast::Decl::TsTypeAlias(alias) => {
                if let Ok(of) = self.type_of(at, &alias.type_ann) {
                    self.modules[at].types.insert(alias.id.sym.to_string(), of);
                }
                Ok(())
            }
            ast::Decl::TsInterface(_) => Ok(()),
            ast::Decl::Class(class) => self.class(at, class),
            _ => self.refuse(at, declaration.span(), "this needs a runtime", None),
        }
    }

    fn class(&mut self, at: usize, declared: &ast::ClassDecl) -> Result<()> {
        let Some(&Type::Object(of)) = self.modules[at].types.get(&*declared.ident.sym) else { return Err(Refused) };
        let class = &declared.class;
        if let Some(above) = &class.super_class {
            return self.refuse(at, above.span(), "a class that extends another needs a runtime, which knows what an object is", None);
        }
        if let Some(parameters) = &class.type_params {
            return self.refuse(at, parameters.span, "a class here has fields of types that are known", None);
        }
        for member in &class.body {
            let _ = self.member(at, of, member);
        }
        // As C lays it out, or a little more.
        let sizes = self.classes[of.class].fields.iter().map(|field| match field.of {
            Type::Array(element) => (element.size() * field.length + 7) & !7,
            Type::Object(inner) => self.classes[inner.class].size,
            _ => 8,
        });
        let size = sizes.sum::<i64>();
        let class = &mut self.classes[of.class];
        (class.size, class.ready) = (size, true);
        self.read.push(of.class);
        let class = &self.classes[of.class];
        if class.fields.is_empty() {
            return self.refuse(at, declared.ident.span, format!("{} has no fields", declared.ident.sym), None);
        }
        Ok(())
    }

    fn member(&mut self, at: usize, of: Of, member: &ast::ClassMember) -> Result<()> {
        let named = |key: &ast::PropName| key.as_ident().map(|name| name.sym.to_string());
        match member {
            ast::ClassMember::ClassProp(field) => {
                let Some(name) = named(&field.key).filter(|name| crate::ffi::c_identifier(name)) else {
                    return self.refuse(at, field.key.span(), "a field here has a name that C can use", None);
                };
                if field.is_static || field.is_optional || field.declare || !field.decorators.is_empty() {
                    return self.refuse(at, field.span, "a field here is one that every object has", None);
                }
                let Some(value) = &field.value else {
                    return self.refuse(at, field.span, format!("{name} has no value at first: it is undefined, which is no number"), Some(format!("{name} = 0, for example")));
                };
                let said = match &field.type_ann {
                    Some(of) => Some(self.type_of(at, &of.type_ann)?),
                    None => None,
                };
                let mut lower = Lower::new(self, at, Type::Void);
                lower.outside = true;
                let made = if let ast::Expr::New(new) = &**value {
                    lower.part(new, &name)?
                } else {
                    let first = lower.expression(value)?;
                    let of = match (said, first.kind) {
                        (Some(of), _) => of,
                        (None, Kind::Bool) => Type::Bool,
                        (None, Kind::Big(..)) => return self.refuse(at, field.key.span(), format!("the type of {name} is not said"), Some(format!("{name}: u64"))),
                        _ => Type::F64,
                    };
                    let code = lower.converted(&first, of, value.span())?;
                    if !lower.out.is_empty() {
                        return self.refuse(at, value.span(), "what a field is at first is known when it is built", None);
                    }
                    Field { name, of, length: 0, first: code }
                };
                if said.is_some_and(|said| said != made.of) {
                    return self.refuse(at, value.span(), "this is not of the type that the field has", None);
                }
                if let Type::F64 | Type::F32 = made.of {
                    self.fraction(at, field.key.span(), format!("{} is a number, so it can be a fraction", made.name), "say its type, such as u32");
                }
                self.classes[of.class].fields.push(made);
                Ok(())
            }
            ast::ClassMember::Method(method) => {
                let Some(name) = named(&method.key) else { return self.refuse(at, method.key.span(), "a method here has a name", None) };
                let (true, Some(body)) = (method.kind == ast::MethodKind::Method && !method.is_static, &method.function.body) else {
                    return self.refuse(at, method.span, "a getter, a setter or a static method is not there yet without a runtime", None);
                };
                if method.function.is_async || method.function.is_generator {
                    return self.refuse(at, method.key.span(), "a function that waits needs a runtime", None);
                }
                let parameters: Vec<_> = method.function.params.iter().map(|parameter| &parameter.pat).collect();
                let ident = ast::Ident { sym: name.clone().into(), span: method.key.span(), ..Default::default() };
                let index = self.functions.len();
                self.function(at, &ident, &parameters, method.function.return_type.as_deref(), Body::Block(body.stmts.clone(), body.span), Kept::Method(of))?;
                self.classes[of.class].methods.insert(name, index);
                Ok(())
            }
            ast::ClassMember::Constructor(made) => {
                let Some(body) = &made.body else { return Ok(()) };
                let mut parameters = Vec::with_capacity(made.params.len());
                for parameter in &made.params {
                    match parameter {
                        ast::ParamOrTsParamProp::Param(parameter) => parameters.push(&parameter.pat),
                        ast::ParamOrTsParamProp::TsParamProp(field) => {
                            return self.refuse(at, field.span, "a field is said among the fields here", None);
                        }
                    }
                }
                let void = ast::TsTypeAnn { span: made.span, type_ann: Box::new(ast::TsType::TsKeywordType(ast::TsKeywordType { span: made.span, kind: ast::TsKeywordTypeKind::TsVoidKeyword })) };
                let ident = ast::Ident { sym: "constructor".into(), span: made.span, ..Default::default() };
                let index = self.functions.len();
                self.function(at, &ident, &parameters, Some(&void), Body::Block(body.stmts.clone(), body.span), Kept::Method(of))?;
                self.classes[of.class].methods.insert("constructor".into(), index);
                Ok(())
            }
            ast::ClassMember::Empty(_) => Ok(()),
            _ => self.refuse(at, member.span(), "a class here has fields, a constructor and methods", None),
        }
    }

    fn function(&mut self, at: usize, name: &ast::Ident, parameters: &[&ast::Pat], result: Option<&ast::TsTypeAnn>, body: Body, kept: Kept) -> Result<()> {
        let mut read = Vec::with_capacity(parameters.len() + 1);
        if let Kept::Method(of) = kept {
            read.push(("this".to_owned(), Type::Object(of), name.span));
        }
        for parameter in parameters {
            let ast::Pat::Ident(ident) = parameter else {
                return self.refuse(at, parameter.span(), "a parameter here is a name and its type", None);
            };
            if ident.id.optional {
                return self.refuse(at, ident.id.span, "every argument is given here: a parameter is not optional", None);
            }
            let Some(of) = &ident.type_ann else {
                return self.refuse(at, ident.id.span, format!("the type of {} is not said", ident.id.sym), Some(format!("for example {}: number", ident.id.sym)));
            };
            let type_of = self.type_of(at, &of.type_ann)?;
            if let Type::F64 | Type::F32 = type_of {
                self.fraction(at, ident.id.span, format!("{} is a number, so it can be a fraction", ident.id.sym), "take an i32, a u32 or a usize");
            }
            read.push((ident.id.sym.to_string(), type_of, ident.id.span));
        }
        let Some(result) = result else {
            return self.refuse(at, name.span, format!("what {} returns is not said", name.sym), Some("for example ): number".into()));
        };
        let span = result.type_ann.span();
        let result = self.type_of(at, &result.type_ann)?;
        if let Type::Object(_) = result {
            return self.refuse(at, span, "an object that is returned has to be kept somewhere, and nothing keeps it here", Some("fill one that the caller gives".into()));
        }
        if let Type::Array(_) = result {
            return self.refuse(at, span, "an array that is returned has to be kept somewhere, and nothing keeps it here", Some("write into an array that the caller gives".into()));
        }
        let name = name.sym.to_string();
        let index = self.functions.len();
        let elsewhere = matches!(body, Body::Elsewhere);
        let c = match kept {
            // One name, one function: another file can declare it too.
            _ if elsewhere => name.clone(),
            Kept::Method(of) => format!("v{at}_{}_{}", of.c, plain(&name)),
            _ => format!("v{at}_{}", plain(&name)),
        };
        // What is not seen can write to all it is given.
        let writes = if elsewhere { (0..read.len()).collect() } else { HashSet::default() };
        self.functions.push(Function { module: at, c, parameters: read, result, body, writes, changes: None });
        if let Kept::Method(_) = kept {
            return Ok(());
        }
        self.modules[at].functions.insert(name.clone(), index);
        if kept == Kept::Exported {
            self.modules[at].exports.push((name.clone(), at, name));
        }
        Ok(())
    }

    fn type_of(&mut self, at: usize, of: &ast::TsType) -> Result<Type> {
        let array = Some("take a typed array, such as Float64Array".to_string());
        let message = match of {
            ast::TsType::TsParenthesizedType(inner) => return self.type_of(at, &inner.type_ann),
            ast::TsType::TsKeywordType(keyword) => match keyword.kind {
                ast::TsKeywordTypeKind::TsNumberKeyword => return Ok(Type::F64),
                ast::TsKeywordTypeKind::TsBooleanKeyword => return Ok(Type::Bool),
                // A function that never returns is for C one that returns nothing.
                ast::TsKeywordTypeKind::TsVoidKeyword | ast::TsKeywordTypeKind::TsNeverKeyword => return Ok(Type::Void),
                ast::TsKeywordTypeKind::TsAnyKeyword | ast::TsKeywordTypeKind::TsUnknownKeyword => "a value of any type needs a runtime, which knows what it is",
                ast::TsKeywordTypeKind::TsStringKeyword => {
                    return self.refuse(at, keyword.span, "a string needs a runtime", Some("take a Uint8Array, and give it bytes('a text')".into()));
                }
                ast::TsKeywordTypeKind::TsBigIntKeyword => {
                    return self.refuse(at, keyword.span, "a bigint of any size needs a runtime", Some("take a u64 or an i64: import type { u64 } from 'vela:ffi'".into()));
                }
                _ => "this type needs a runtime",
            },
            // One of objects is a table of them, whose places always have the same.
            ast::TsType::TsTypeOperator(of) if of.op == ast::TsTypeOperatorOp::ReadOnly => return self.type_of(at, &of.type_ann),
            ast::TsType::TsArrayType(array_type) => {
                if let ast::TsType::TsTypeRef(of) = &*array_type.elem_type
                    && let Some(name) = of.type_name.as_ident()
                    && let Some(&Type::Object(of)) = self.modules[at].types.get(&*name.sym)
                {
                    return Ok(Type::Array(Element::Object(of)));
                }
                return self.refuse(at, array_type.span, "an array that grows needs a runtime", array);
            }
            ast::TsType::TsTypeRef(reference) => {
                let ast::TsEntityName::Ident(name) = &reference.type_name else {
                    return self.refuse(at, reference.span, "this type needs a runtime", None);
                };
                let name = &*name.sym;
                // One that was made here, and not written.
                if let Some(made) = name.strip_prefix('#') {
                    return number_type(made).ok_or(Refused);
                }
                if let Some(&of) = self.modules[at].types.get(name) {
                    return Ok(of);
                }
                if let Some(native) = self.modules[at].native.get(name) {
                    let native = native.clone();
                    return match number_type(&native) {
                        Some(of) => Ok(of),
                        None => self.refuse(at, reference.span, format!("{native} is not a type of programs without a runtime yet"), None),
                    };
                }
                if let Some(element) = Element::of(name) {
                    return Ok(Type::Array(element));
                }
                if name == "Array" || name == "ReadonlyArray" {
                    return self.refuse(at, reference.span, "an array that grows needs a runtime", array);
                }
                let help = matches!(name, "i8" | "u8" | "i16" | "u16" | "i32" | "u32" | "i64" | "u64" | "usize" | "f32" | "f64").then(|| format!("import type {{ {name} }} from 'vela:ffi'"));
                return self.refuse(at, reference.span, format!("{name} is no type that can be without a runtime"), help);
            }
            _ => "this type needs a runtime",
        };
        self.refuse(at, of.span(), message, None)
    }

    /// The module and name that `name` of `module` is for others.
    fn exported(&self, module: usize, name: &str, depth: usize) -> Option<(usize, String)> {
        let of = &self.modules[module];
        if let Some((_, from, original)) = of.exports.iter().find(|(exported, ..)| exported == name) {
            return if *from == module { self.named(module, original, depth) } else { self.exported(*from, original, depth + 1) };
        }
        of.stars.iter().filter(|_| depth < 64).find_map(|&star| self.exported(star, name, depth + 1))
    }

    /// The module and name of what `name` is in `module`, a function or a constant.
    fn named(&self, module: usize, name: &str, depth: usize) -> Option<(usize, String)> {
        let of = &self.modules[module];
        if of.functions.contains_key(name) || of.constants.contains_key(name) {
            return Some((module, name.to_owned()));
        }
        let (from, original) = of.imports.get(name)?;
        if depth < 64 { self.exported(*from, original, depth + 1) } else { None }
    }

    /// The names that `module` has for others.
    fn all_exported(&self, module: usize, names: &mut Vec<String>, seen: &mut HashSet<usize>) {
        if seen.insert(module) {
            for (name, ..) in &self.modules[module].exports {
                if !names.contains(name) {
                    names.push(name.clone());
                }
            }
            for &star in &self.modules[module].stars {
                self.all_exported(star, names, seen);
            }
        }
    }

    /// Finds [Function::writes].
    fn writes(&mut self) {
        /// The names that are written to as `name[...] = `, and the calls with a name as an argument.
        #[derive(Default)]
        struct Uses {
            written: HashSet<String>,
            given: Vec<(String, usize, String)>,
            /// Other names of an array, or of a part of it.
            others: Vec<(String, String)>,
        }
        /// The name of the array that this is, or is a part of.
        fn whose(expression: &ast::Expr) -> Option<String> {
            match unwrapped(expression) {
                ast::Expr::Ident(name) => Some(name.sym.to_string()),
                ast::Expr::Call(call) => whose(part_of(call)?),
                _ => None,
            }
        }
        impl Uses {
            /// What a method does with them is not looked at.
            fn kept(&mut self, arguments: &[ast::ExprOrSpread]) {
                self.written.extend(arguments.iter().filter_map(|argument| whose(&argument.expr)));
            }
            fn target(&mut self, member: &ast::MemberExpr) {
                self.written.extend(whose(&member.obj));
            }
        }
        impl Visit for Uses {
            fn visit_var_declarator(&mut self, one: &ast::VarDeclarator) {
                if let (Some(name), Some(of)) = (one.name.as_ident(), one.init.as_deref().and_then(whose)) {
                    self.others.push((name.id.sym.to_string(), of));
                }
                one.visit_children_with(self);
            }
            fn visit_assign_expr(&mut self, assign: &ast::AssignExpr) {
                match &assign.left {
                    ast::AssignTarget::Simple(ast::SimpleAssignTarget::Member(member)) => self.target(member),
                    ast::AssignTarget::Simple(ast::SimpleAssignTarget::TsNonNull(inner)) => {
                        if let ast::Expr::Member(member) = unwrapped(&inner.expr) {
                            self.target(member);
                        }
                    }
                    _ => {}
                }
                assign.visit_children_with(self);
            }
            fn visit_update_expr(&mut self, update: &ast::UpdateExpr) {
                if let ast::Expr::Member(member) = unwrapped(&update.arg) {
                    self.target(member);
                }
                update.visit_children_with(self);
            }
            fn visit_call_expr(&mut self, call: &ast::CallExpr) {
                if let ast::Callee::Expr(callee) = &call.callee
                    && let ast::Expr::Ident(callee) = &**callee
                {
                    for (at, argument) in call.args.iter().enumerate() {
                        if let Some(name) = whose(&argument.expr) {
                            self.given.push((callee.sym.to_string(), at, name));
                        }
                    }
                }
                if let ast::Callee::Expr(callee) = &call.callee
                    && callee.is_member()
                {
                    self.kept(&call.args);
                }
                call.visit_children_with(self);
            }
            fn visit_new_expr(&mut self, new: &ast::NewExpr) {
                self.kept(new.args.as_deref().unwrap_or_default());
                new.visit_children_with(self);
            }
        }
        let uses: Vec<Uses> = self
            .functions
            .iter()
            .map(|function| {
                let mut uses = Uses::default();
                match &function.body {
                    Body::Block(statements, _) => statements.visit_with(&mut uses),
                    Body::Expression(expression) => expression.visit_with(&mut uses),
                    Body::Elsewhere => {}
                }
                uses
            })
            .collect();
        loop {
            let mut more = false;
            for (index, uses) in uses.iter().enumerate() {
                let module = self.functions[index].module;
                let mut written = uses.written.clone();
                for (callee, at, name) in &uses.given {
                    let of = self.named(module, callee, 0).and_then(|(module, name)| self.modules[module].functions.get(&name).copied());
                    if of.is_some_and(|of| self.functions[of].writes.contains(at)) {
                        written.insert(name.clone());
                    }
                }
                while let Some((_, of)) = uses.others.iter().find(|(name, of)| written.contains(name) && !written.contains(of)) {
                    written.insert(of.clone());
                }
                let function = &mut self.functions[index];
                for (at, (name, ..)) in function.parameters.iter().enumerate() {
                    more |= written.contains(name) && function.writes.insert(at);
                }
            }
            if !more {
                return;
            }
        }
    }

    /// The parameters of a function in C.
    fn parameters(&self, function: &Function, names: impl Fn(usize, &str) -> String) -> String {
        let list = function.parameters.iter().enumerate().map(|(at, (name, of, _))| {
            let name = names(at, name);
            match of {
                Type::Array(element) => {
                    let constant = if function.writes.contains(&at) || matches!(element, Element::Object(_)) { "" } else { "const " };
                    format!("{constant}{} *{name}, size_t {name}_length", element.c())
                }
                of => format!("{} {name}", of.c()),
            }
        });
        let list: Vec<String> = list.collect();
        if list.is_empty() { "void".into() } else { list.join(", ") }
    }

    /// `of`, and the classes of the objects in it.
    fn within(&self, of: Of, all: &mut HashSet<usize>) {
        if all.insert(of.class) {
            for field in &self.classes[of.class].fields {
                if let Type::Object(of) = field.of {
                    self.within(of, all);
                }
            }
        }
    }

    /// The classes that `which` picks, in C.
    fn structures(&self, which: impl Fn(usize) -> bool) -> String {
        let mut code = String::new();
        for class in self.read.iter().filter(|&&at| which(at)).map(|&at| &self.classes[at]) {
            let _ = writeln!(code, "typedef struct {} {{", class.of.c);
            for field in &class.fields {
                let _ = match field.of {
                    Type::Array(element) => writeln!(code, "  {} {}[{}];", element.c(), field.name, field.length),
                    Type::Object(of) => writeln!(code, "  {} {};", of.c, field.name),
                    of => writeln!(code, "  {} {};", of.c(), field.name),
                };
            }
            let _ = writeln!(code, "}} {};\n", class.of.c);
        }
        code
    }

    /// Whether all that an object of `of` has is 0 at first.
    fn zeros(&self, of: Of) -> bool {
        self.classes[of.class].fields.iter().all(|field| match field.of {
            Type::Object(of) => self.zeros(of),
            Type::Array(_) => field.first == "{0}",
            _ => ["0.0", "false"].contains(&&*field.first) || field.first.ends_with("(INT64_C(0))") || field.first.ends_with("(UINT64_C(0x0))") || field.first == "(float)(0.0)",
        })
    }

    /// The C of what an object of `of` is at first.
    fn first(&self, of: Of) -> String {
        let fields: Vec<String> = self.classes[of.class].fields.iter().map(|field| format!(".{} = {}", field.name, field.first)).collect();
        format!("{{{}}}", fields.join(", "))
    }

    fn made(&mut self, main: &Path) -> Made {
        let local = |at: usize, name: &str| format!("{}_{at}", plain(name));
        let mut code = self.structures(|_| true);
        code.push_str(&self.tables);
        for function in &self.functions {
            let kept = if let Body::Elsewhere = function.body { "extern" } else { "static" };
            let _ = writeln!(code, "{kept} {} {}({});", function.result.c(), function.c, self.parameters(function, local));
        }
        for index in 0..self.functions.len() {
            let function = &self.functions[index];
            let (module, result, body) = (function.module, function.result, function.body.clone());
            if let Body::Elsewhere = body {
                continue;
            }
            let head = format!("\nstatic {} {}({}) {{\n", result.c(), function.c, self.parameters(function, local));
            let mut scope = HashMap::default();
            for (at, (name, of, _)) in function.parameters.iter().enumerate() {
                scope.insert(name.clone(), Lower::local(local(at, name), *of, false));
            }
            let mut lower = Lower::new(self, module, result);
            // Names are of one function: what another had by one is not what this has.
            lower.numbers += index * 100_000;
            lower.scopes.push(scope);
            match &body {
                Body::Block(statements, span) => {
                    lower.block(statements);
                    if result != Type::Void && !ends(statements) {
                        let end = Span::new(span.hi - BytePos(1), span.hi);
                        let _ = lower.refuse::<()>(end, "a way through the function ends without a return", None);
                    } else if result != Type::Void && matches!(statements.last(), Some(ast::Stmt::Switch(_))) {
                        // The C compiler does not see that one of the cases is always taken.
                        lower.out.push_str("__builtin_unreachable();\n");
                    }
                }
                Body::Expression(expression) => {
                    let _ = lower.returns(Some(expression), expression.span());
                }
                Body::Elsewhere => unreachable!("it is left out above"),
            }
            let out = std::mem::take(&mut lower.out);
            code.push_str(&head);
            code.push_str(&out);
            code.push_str("}\n");
        }

        let mut names = Vec::new();
        self.all_exported(0, &mut names, &mut HashSet::default());
        let mut header = format!("/* Made by `vela build` from {}. */\n#pragma once\n\n#include <stdbool.h>\n#include <stddef.h>\n#include <stdint.h>\n\n#ifdef __cplusplus\nextern \"C\" {{\n#endif\n\n", main.file_name().unwrap_or_default().to_string_lossy());
        let mut declarations = String::from("import type { i8, u8, i16, u16, i32, u32, i64, u64, usize, f32, f64 } from 'vela:ffi';\n");
        let mut functions = Vec::new();
        let mut starts = false;
        let (mut shared, mut declared_all) = (HashSet::default(), String::new());
        for name in names {
            let Some((module, original)) = self.exported(0, &name, 0) else {
                // A type, which C has no use for.
                continue;
            };
            let Some(&index) = self.modules[module].functions.get(&original) else { continue };
            let function = &self.functions[index];
            if name == "main" {
                if !function.parameters.is_empty() || !matches!(function.result, Type::Void | Type::Whole(Whole::I32)) {
                    let span = function.parameters.first().map_or(Span::new(self.modules[module].start, self.modules[module].start), |(.., span)| *span);
                    let _ = self.refuse::<()>(module, span, "main is where a program starts: it takes nothing, and returns an i32 or nothing", Some("export function main(): i32".into()));
                    continue;
                }
                let _ = match function.result {
                    Type::Void => write!(code, "\nint main(void) {{\n  {}();\n  return 0;\n}}\n", function.c),
                    _ => write!(code, "\nint main(void) {{\n  return {}();\n}}\n", function.c),
                };
                starts = true;
                continue;
            }
            if !is_free(&name) {
                let span = function.parameters.first().map_or(Span::new(self.modules[module].start, self.modules[module].start), |(.., span)| *span);
                let _ = self.refuse::<()>(module, span, format!("C cannot have a function named {name}"), Some("export it by another name: export { it as another }".into()));
                continue;
            }
            let shown = |at: usize, name: &str| if crate::ffi::c_identifier(name) { name.to_owned() } else { format!("{}_{at}", plain(name)) };
            let declared = format!("{} {name}({})", function.result.c(), self.parameters(function, shown));
            let _ = writeln!(declared_all, "{declared};");
            for (_, of, _) in &function.parameters {
                if let Type::Object(of) | Type::Array(Element::Object(of)) = of {
                    self.within(*of, &mut shared);
                }
            }
            let given: Vec<String> = function
                .parameters
                .iter()
                .enumerate()
                .map(|(at, (name, of, _))| {
                    let name = shown(at, name);
                    if let Type::Array(_) = of { format!("{name}, {name}_length") } else { name }
                })
                .collect();
            let gives = if function.result == Type::Void { "" } else { "return " };
            let _ = write!(code, "\nV_EXPORT {declared} {{\n  {gives}{}({});\n}}\n", function.c, given.join(", "));
            let typed: Vec<String> = function
                .parameters
                .iter()
                .enumerate()
                .map(|(at, (_, of, _))| {
                    let length = if let Type::Array(_) = of { format!(", a{at}_length: usize") } else { String::new() };
                    format!("a{at}: {}{length}", of.name())
                })
                .collect();
            let _ = writeln!(declarations, "export function {name}({}): {};", typed.join(", "), function.result.name());
            functions.push(Exported { name, arrays: function.parameters.iter().map(|(_, of, _)| matches!(of, Type::Array(_))).collect(), objects: function.parameters.iter().any(|(_, of, _)| matches!(of, Type::Object(_) | Type::Array(Element::Object(_)))) });
        }
        header.push_str(&self.structures(|class| shared.contains(&class)));
        header.push_str(&declared_all);
        code = [HEAD, ALONE, &helpers(&code), "\n", &code].concat();
        header.push_str("\n#ifdef __cplusplus\n}\n#endif\n");
        if functions.is_empty() && !starts && self.problems.is_empty() {
            self.problems.push(CompileError { source: main.display().to_string(), message: "it exports no function".into(), ..CompileError::default() });
        }
        Made { code, header, functions, starts, declarations, files: self.modules.iter().map(|module| module.path.clone()).collect(), fractions: std::mem::take(&mut self.fractions) }
    }
}

/// The array that `call` is a part of, if it is `array.subarray(...)`.
fn part_of(call: &ast::CallExpr) -> Option<&ast::Expr> {
    let member = call.callee.as_expr()?.as_member()?;
    member.prop.as_ident().is_some_and(|name| &*name.sym == "subarray").then_some(&*member.obj)
}

/// Whether the C `code` is a value that is known when it is built: it has numbers, types and the names of fields.
fn is_fixed(code: &str) -> bool {
    let part = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let known = |name: &str| matches!(name, "INT64_C" | "UINT64_C" | "double" | "float" | "bool" | "true" | "false" | "v_nan" | "v_infinity" | "size_t") || name.ends_with("_t") && (name.starts_with("int") || name.starts_with("uint"));
    let mut rest = code;
    while let Some(at) = rest.find(part) {
        let length = rest[at..].find(|c| !part(c)).unwrap_or(rest.len() - at);
        let name = &rest[at..at + length];
        if !(name.starts_with(|c: char| c.is_ascii_digit()) || known(name) || rest[..at].ends_with('.')) {
            return false;
        }
        rest = &rest[at + length..];
    }
    true
}

/// A name with what C does not have in names left out: a number after it tells it from others.
fn plain(name: &str) -> String {
    name.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect()
}

/// Whether no way leads past these statements.
fn ends(statements: &[ast::Stmt]) -> bool {
    statements.iter().any(|statement| match statement {
        ast::Stmt::Return(_) => true,
        ast::Stmt::Block(block) => ends(&block.stmts),
        ast::Stmt::While(of) => matches!(&*of.test, ast::Expr::Lit(ast::Lit::Bool(known)) if known.value) && !leaves(&of.body),
        // One case goes on in the next, so it is the last that counts.
        ast::Stmt::Switch(choice) => {
            choice.cases.iter().any(|case| case.test.is_none()) && choice.cases.last().is_some_and(|case| ends(&case.cons)) && !choice.cases.iter().any(|case| case.cons.iter().any(leaves))
        }
        ast::Stmt::If(branch) => {
            let ends = |one: &ast::Stmt| ends(std::slice::from_ref(one));
            ends(&branch.cons) && branch.alt.as_ref().is_some_and(|other| ends(other))
        }
        _ => false,
    })
}

/// Whether `body` has a `break`, of whatever loop.
fn leaves(body: &ast::Stmt) -> bool {
    struct Breaks(bool);
    impl Visit for Breaks {
        fn visit_break_stmt(&mut self, _: &ast::BreakStmt) {
            self.0 = true;
        }
    }
    let mut breaks = Breaks(false);
    body.visit_with(&mut breaks);
    breaks.0
}

/// Whether a variable of this name is given a value in what is visited: also one of the same name
/// inside, which only makes the first a number that is less well known.
struct Assigned<'a> {
    name: &'a str,
    found: bool,
}

impl Visit for Assigned<'_> {
    fn visit_assign_expr(&mut self, assign: &ast::AssignExpr) {
        if let ast::AssignTarget::Simple(ast::SimpleAssignTarget::Ident(name)) = &assign.left {
            self.found |= &*name.id.sym == self.name;
        }
        assign.visit_children_with(self);
    }
    fn visit_update_expr(&mut self, update: &ast::UpdateExpr) {
        if let ast::Expr::Ident(name) = unwrapped(&update.arg) {
            self.found |= &*name.sym == self.name;
        }
        update.visit_children_with(self);
    }
}

fn assigns<'a>(name: &str, statements: impl IntoIterator<Item = &'a ast::Stmt>) -> bool {
    let mut assigned = Assigned { name, found: false };
    for statement in statements {
        statement.visit_with(&mut assigned);
    }
    assigned.found
}

/// `expression` without what says nothing of its value: `(...)`, and `!` after it.
fn unwrapped(expression: &ast::Expr) -> &ast::Expr {
    match expression {
        ast::Expr::Paren(inner) => unwrapped(&inner.expr),
        ast::Expr::TsNonNull(inner) => unwrapped(&inner.expr),
        other => other,
    }
}

/// Whether `expression` has this name in it.
fn mentions(name: &str, expression: &ast::Expr) -> bool {
    struct Mentions<'a>(&'a str, bool);
    impl Visit for Mentions<'_> {
        fn visit_ident(&mut self, ident: &ast::Ident) {
            self.1 |= &*ident.sym == self.0;
        }
    }
    let mut mentions = Mentions(name, false);
    expression.visit_with(&mut mentions);
    mentions.1
}

/// The name that `expression` begins with, when it is that of a variable, or of a field of what has one.
fn root(expression: &ast::Expr) -> Option<&str> {
    match unwrapped(expression) {
        ast::Expr::Ident(name) => Some(&name.sym),
        ast::Expr::This(_) => Some("this"),
        ast::Expr::Member(member) if member.prop.is_ident() => root(&member.obj),
        _ => None,
    }
}

/// The elements of arrays that `body` has, where `index` is a loop's counter.
fn indexed(index: &str, body: &ast::Stmt) -> Indexed {
    struct Finds<'a>(&'a str, Indexed);
    impl Visit for Finds<'_> {
        fn visit_member_expr(&mut self, member: &ast::MemberExpr) {
            if let (Some(_), ast::MemberProp::Computed(at)) = (root(&member.obj), &member.prop) {
                match &*member.obj {
                    ast::Expr::Ident(array) if matches!(unwrapped(&at.expr), ast::Expr::Ident(name) if &*name.sym == self.0) => {
                        if !self.1.arrays.iter().any(|known| known.sym == array.sym) {
                            self.1.arrays.push(array.clone());
                        }
                    }
                    array => {
                        if !self.1.places.iter().any(|(known, place)| known.eq_ignore_span(array) && place.eq_ignore_span(&at.expr)) {
                            self.1.places.push((array.clone(), (*at.expr).clone()));
                        }
                    }
                }
            }
            member.visit_children_with(self);
        }
        fn visit_var_decl(&mut self, declaration: &ast::VarDecl) {
            for one in &declaration.decls {
                if let Some(name) = one.name.as_ident() {
                    // One that is there twice is of two blocks, and which of them is not looked at.
                    let value = one.init.as_deref().filter(|_| declaration.kind == ast::VarDeclKind::Const).cloned();
                    let twice = self.1.names.contains_key(&*name.sym);
                    self.1.names.insert(name.sym.to_string(), value.filter(|_| !twice));
                }
            }
            declaration.visit_children_with(self);
        }
        fn visit_for_stmt(&mut self, _: &ast::ForStmt) {
            self.1.loops = true;
        }
        fn visit_while_stmt(&mut self, _: &ast::WhileStmt) {
            self.1.loops = true;
        }
        fn visit_do_while_stmt(&mut self, _: &ast::DoWhileStmt) {
            self.1.loops = true;
        }
    }
    let mut finds = Finds(index, Indexed::default());
    body.visit_with(&mut finds);
    finds.1
}

/// The whole number that is written here.
fn written(expression: &ast::Expr) -> Option<i64> {
    match unwrapped(expression) {
        ast::Expr::Lit(ast::Lit::Num(number)) => match literal(number.value).kind {
            Kind::Int(known, _) => Some(known),
            _ => None,
        },
        _ => None,
    }
}

/// What a loop's body has to do with arrays.
#[derive(Default)]
struct Indexed {
    /// Those that have the loop's counter for an index.
    arrays: Vec<ast::Ident>,
    /// Other indexes, and of which array.
    places: Vec<(ast::Expr, ast::Expr)>,
    /// The names that it declares, and what each always is when that is known.
    names: HashMap<String, Option<ast::Expr>>,
    /// It has loops in it.
    loops: bool,
}

/// An element of an array that a loop is known to have.
struct Within {
    array: ast::Expr,
    /// It in C.
    local: Local,
    place: ast::Expr,
    line: Line,
}

/// A whole number that goes up or down evenly with a loop's counter: in C what it is in the first round and in the
/// last, and in any.
struct Line {
    first: String,
    last: String,
    any: String,
    /// How much in a round, when that is written in the code.
    by: Option<i64>,
}

impl Line {
    fn still(code: String) -> Self {
        Line { first: code.clone(), last: code.clone(), any: code, by: Some(0) }
    }
}

/// The functions of C that the made code calls.
const CALLED: &[&str] = &["copysign", "fma", "pow", "fabs", "floor", "ceil", "trunc", "sqrt", "fmod", "round", "main", "memcpy", "memmove", "memset"];

/// Whether an exported function can have this name in C.
fn is_free(name: &str) -> bool {
    crate::ffi::c_identifier(name) && !CALLED.contains(&name) && !name.starts_with("v_")
}

/// A loop that the code is in.
struct Loop {
    number: usize,
    label: Option<String>,
    /// `continue` goes to a label in front of what the loop does between two rounds.
    steps: bool,
    continued: bool,
    broken: bool,
    /// What it does goes on in another loop of C, which a `break` leaves too.
    split: bool,
    /// It is a `switch`, which a `break` leaves and a `continue` does not mean.
    choice: bool,
}

/// The counter of `for (let i = first; i < last; i++)`.
struct Counter {
    name: String,
    /// The least and the most it is in the body, and at all.
    body: (i64, i64),
    all: (i64, i64),
    /// The array whose length is the last.
    below: Option<String>,
    /// It goes up by so much to the last, which stays what it is, and is the last itself if `reaches`.
    settled: Option<i64>,
    reaches: bool,
}

/// Makes the C of a function.
struct Lower<'p, 'a> {
    program: &'p mut Program<'a>,
    module: usize,
    result: Type,
    scopes: Vec<HashMap<String, Local>>,
    /// The names that the blocks around declare further down.
    pending: Vec<HashSet<String>>,
    out: String,
    numbers: usize,
    loops: Vec<Loop>,
    within: Vec<Within>,
    /// The bytes of the arrays made.
    made: i64,
    /// It is outside functions: what is made there is there from the start, and for good.
    outside: bool,
    /// What is made has no name, and nothing writes to it.
    fixed: bool,
}

impl<'p, 'a> Lower<'p, 'a> {
    fn new(program: &'p mut Program<'a>, module: usize, result: Type) -> Self {
        Lower { program, module, result, scopes: Vec::new(), pending: Vec::new(), out: String::new(), numbers: 1000, loops: Vec::new(), within: Vec::new(), made: 0, outside: false, fixed: false }
    }

    fn refuse<T>(&mut self, span: Span, message: impl Into<String>, help: Option<&str>) -> Result<T> {
        self.program.refuse(self.module, span, message, help.map(str::to_owned))
    }

    fn number(&mut self) -> usize {
        self.numbers += 1;
        self.numbers
    }

    fn local(c: String, of: Type, constant: bool) -> Local {
        let kind = match of {
            Type::F64 | Type::F32 => Kind::F64,
            Type::Whole(whole) => whole.kind(),
            Type::Bool => Kind::Bool,
            Type::Array(element) => Kind::Array(element),
            Type::Object(of) => Kind::Object(of),
            Type::Void => Kind::Void,
        };
        Local { c, kind, of: Some(of), constant, below: Vec::new() }
    }

    fn find(&mut self, name: &ast::Ident) -> Result<Option<Local>> {
        for at in (0..self.scopes.len()).rev() {
            if let Some(local) = self.scopes[at].get(&*name.sym) {
                return if local.kind == Kind::Wrong { Err(Refused) } else { Ok(Some(local.clone())) };
            }
            // The scope of the parameters is before that of the first block.
            if at > 0 && self.pending.get(at - 1).is_some_and(|names| names.contains(&*name.sym)) {
                return self.refuse(name.span, format!("{} is used before its declaration", name.sym), None);
            }
        }
        Ok(None)
    }

    /// What is named so, here or outside functions, when that is an array, an object or a register.
    fn held(&mut self, name: &ast::Ident) -> Result<Option<Local>> {
        if let Some(local) = self.find(name)? {
            return Ok(Some(local));
        }
        let Some((module, name)) = self.program.named(self.module, &name.sym, 0) else { return Ok(None) };
        let held = self.program.modules[module].constants.get(&name).filter(|value| matches!(value.kind, Kind::Array(_) | Kind::Object(_) | Kind::Register(_)));
        Ok(held.map(|value| Local { c: value.code.clone(), kind: value.kind, of: None, constant: true, below: Vec::new() }))
    }

    /// The object that `expression` is, `None` when it is none.
    fn objectish(&mut self, expression: &ast::Expr) -> Result<Option<Value>> {
        match expression {
            ast::Expr::Paren(inner) => self.objectish(&inner.expr),
            ast::Expr::TsNonNull(inner) => self.objectish(&inner.expr),
            ast::Expr::This(this) => {
                let this = ast::Ident { sym: "this".into(), span: this.span, ..Default::default() };
                match self.find(&this)? {
                    Some(local) => Ok(Some(Value::new(local.c, local.kind))),
                    None => self.refuse(this.span, "there is no object that this is", None),
                }
            }
            ast::Expr::Ident(name) => Ok(self.held(name)?.filter(|local| matches!(local.kind, Kind::Object(_))).map(|local| Value::new(local.c, local.kind))),
            ast::Expr::Member(member) => {
                if member.prop.is_computed() {
                    if !self.of_objects(&member.obj)? {
                        return Ok(None);
                    }
                    let (array, element, index, known) = self.place(member)?;
                    return Ok(Some(Self::element(&array, element, &index, known)));
                }
                Ok(match self.field(member)? {
                    Some((code, Field { of: Type::Object(of), .. })) => Some(Value::new(format!("(&{code})"), Kind::Object(of))),
                    _ => None,
                })
            }
            _ => Ok(None),
        }
    }

    /// Whether `expression` is a table of objects.
    fn of_objects(&mut self, expression: &ast::Expr) -> Result<bool> {
        Ok(match expression {
            ast::Expr::Paren(inner) => self.of_objects(&inner.expr)?,
            ast::Expr::Ident(name) => self.held(name)?.is_some_and(|local| matches!(local.kind, Kind::Array(Element::Object(_)))),
            _ => false,
        })
    }

    /// The field that `member` is of an object, and its C. `None`: what it is of is no object.
    fn field(&mut self, member: &ast::MemberExpr) -> Result<Option<(String, Field)>> {
        let Some(object) = self.objectish(&member.obj)? else { return Ok(None) };
        self.field_of(&object, member).map(Some)
    }

    /// The field that `member` is of `object`, and its C.
    fn field_of(&mut self, object: &Value, member: &ast::MemberExpr) -> Result<(String, Field)> {
        let Kind::Object(of) = object.kind else { return Err(Refused) };
        let Some(name) = member.prop.as_ident() else {
            return self.refuse(member.prop.span(), "a field is read by its name here", None);
        };
        let Some(field) = self.program.classes[of.class].fields.iter().find(|field| field.name == *name.sym).cloned() else {
            return self.refuse(name.span, format!("{} has no field {}", of.c, name.sym), None);
        };
        Ok((format!("{}->{}", object.code, field.name), field))
    }

    fn declare(&mut self, name: &str, local: Local) {
        if let Some(names) = self.pending.last_mut() {
            names.remove(name);
        }
        self.scopes.last_mut().expect("a function has a scope").insert(name.to_owned(), local);
    }

    /// The value of a variable of type `of` whose C is `code`.
    fn read(&self, of: Type, code: String) -> Value {
        match of {
            Type::F64 => Value::new(code, Kind::F64),
            Type::F32 => Value { single: true, ..Value::new(format!("(double)({code})"), Kind::F64) },
            Type::Whole(whole) => Value::new(format!("({})({code})", if whole.is_big() { "uint64_t" } else { "int64_t" }), whole.kind()),
            Type::Bool => Value::new(code, Kind::Bool),
            Type::Array(element) => Value::new(code, Kind::Array(element)),
            Type::Object(of) => Value::new(code, Kind::Object(of)),
            Type::Void => Value::new(code, Kind::Void),
        }
    }

    /// The C of `value` for a variable of type `of`.
    fn converted(&mut self, value: &Value, of: Type, span: Span) -> Result<String> {
        match (of, value.kind) {
            (Type::F64, Kind::F64 | Kind::Int(..)) => Ok(value.float()),
            (Type::F32, Kind::F64 | Kind::Int(..)) => {
                let exact = matches!(value.kind, Kind::Int(low, high) if low >= -(1 << 24) && high <= 1 << 24);
                if value.single || exact {
                    return Ok(format!("(float)({})", value.float()));
                }
                self.refuse(span, "this number may not be an f32", Some("say that it is made one: Math.fround(...)"))
            }
            (Type::Whole(whole), Kind::Big(low, high)) if whole.is_big() => {
                let (least, most) = whole.range();
                if low >= least && high <= most {
                    return Ok(format!("({})({})", whole.c(), value.code));
                }
                if let Some((operation, left, right)) = &value.made {
                    // JavaScript goes on with more bits, and here the program stops.
                    return Ok(format!("v_sure_{operation}({left}, {right}, {})", whole.c()));
                }
                let help = if whole == Whole::U64 { "say how it is made one: BigInt.asUintN(64, ...)" } else { "say how it is made one: BigInt.asIntN(64, ...)" };
                self.refuse(span, format!("this bigint may not be {} {}", if whole == Whole::I64 { "an" } else { "a" }, whole.name()), Some(help))
            }
            (Type::Whole(whole), Kind::F64 | Kind::Int(..)) if whole.is_big() => self.refuse(span, "this is a number, and not a bigint", Some("say that it is made one: BigInt(...), or 0n for 0")),
            (Type::F64 | Type::F32 | Type::Whole(_), Kind::Big(..)) => self.refuse(span, "this is a bigint, and not a number", Some("say that it is made one: Number(...)")),
            (Type::Whole(whole), Kind::F64 | Kind::Int(..)) => {
                let (least, most) = whole.range();
                if let Kind::Int(low, high) = value.kind
                    && i128::from(low) >= least
                    && i128::from(high) <= most
                {
                    return Ok(format!("({})({})", whole.c(), value.code));
                }
                let help = match whole {
                    Whole::I32 => "say how it is made one: (...) | 0",
                    Whole::U32 => "say how it is made one: (...) >>> 0",
                    Whole::U8 => "say how it is made one: (...) & 255",
                    Whole::U16 => "say how it is made one: (...) & 65535",
                    Whole::I8 => "say how it is made one: (...) << 24 >> 24",
                    Whole::I16 => "say how it is made one: (...) << 16 >> 16",
                    Whole::Usize | Whole::I64 | Whole::U64 => "say how it is made one, such as (...) >>> 0, or make the variable a number",
                };
                self.refuse(span, format!("this number may not be {} {}", if matches!(whole, Whole::I8 | Whole::I16 | Whole::I32) { "an" } else { "a" }, whole.name()), Some(help))
            }
            (Type::Bool, Kind::Bool) => Ok(value.code.clone()),
            (Type::Object(of), Kind::Object(has)) if of == has => Ok(value.code.clone()),
            (Type::Object(_), _) => self.refuse(span, "this is not an object of that class", None),
            (_, Kind::Void) => self.refuse(span, "this has no value", None),
            (Type::Bool, _) => self.refuse(span, "this is not true or false", Some("compare it: ... !== 0")),
            (Type::Array(_), _) => self.refuse(span, "this is not an array of that type", None),
            _ => self.refuse(span, "this is not a number", None),
        }
    }

    fn block(&mut self, statements: &[ast::Stmt]) {
        let mut names = HashSet::default();
        for statement in statements {
            if let ast::Stmt::Decl(ast::Decl::Var(declaration)) = statement {
                names.extend(declaration.decls.iter().filter_map(|one| one.name.as_ident()).map(|name| name.id.sym.to_string()));
            }
        }
        self.scopes.push(HashMap::default());
        self.pending.push(names);
        for (at, statement) in statements.iter().enumerate() {
            let _ = self.statement(statement, &statements[at + 1..]);
        }
        self.pending.pop();
        self.scopes.pop();
    }

    /// What `code` adds to the C, apart.
    fn apart<T>(&mut self, code: impl FnOnce(&mut Self) -> T) -> (T, String) {
        let before = std::mem::take(&mut self.out);
        let made = code(self);
        (made, std::mem::replace(&mut self.out, before))
    }

    /// Keeps `value` in a variable, at `at` of the C: what is done after that does not change it.
    fn kept(&mut self, value: Value, at: usize) -> Value {
        let of = match value.kind {
            Kind::F64 => "double".to_owned(),
            Kind::Int(low, high) if low != high => "int64_t".into(),
            Kind::Big(low, high) if low != high => "uint64_t".into(),
            Kind::Bool => "bool".into(),
            Kind::Object(of) => {
                let name = format!("t{}", self.number());
                let said = format!("{} *const {name} = {};\n", of.c, value.code);
                self.out.insert_str(at, &said);
                return Value { code: name, ..value };
            }
            _ => return value,
        };
        let name = format!("t{}", self.number());
        let said = format!("const {of} {name} = {};\n", value.code);
        self.out.insert_str(at, &said);
        Value { code: name, word: None, whole: None, made: None, ..value }
    }

    /// Two expressions, of which the first is done first.
    fn both(&mut self, left: &ast::Expr, right: &ast::Expr) -> Result<(Value, Value)> {
        let left = self.expression(left)?;
        let at = self.out.len();
        let right = self.expression(right)?;
        let left = if self.out.len() > at { self.kept(left, at) } else { left };
        Ok((left, right))
    }

    fn statement(&mut self, statement: &ast::Stmt, rest: &[ast::Stmt]) -> Result<()> {
        match statement {
            ast::Stmt::Empty(_) => Ok(()),
            ast::Stmt::Block(block) => {
                self.out.push_str("{\n");
                self.block(&block.stmts);
                self.out.push_str("}\n");
                Ok(())
            }
            ast::Stmt::Expr(statement) => self.effect(&statement.expr),
            ast::Stmt::Decl(ast::Decl::Var(declaration)) => {
                if declaration.kind == ast::VarDeclKind::Var {
                    return self.refuse(declaration.span, "a var is of the whole function, also before it", Some("use let or const"));
                }
                for one in &declaration.decls {
                    self.variable(one, declaration.kind == ast::VarDeclKind::Const, rest)?;
                }
                Ok(())
            }
            ast::Stmt::Return(back) => self.returns(back.arg.as_deref(), back.span),
            ast::Stmt::If(branch) => {
                let test = self.test(&branch.test)?;
                let _ = writeln!(self.out, "if ({test}) {{");
                self.block(std::slice::from_ref(&branch.cons));
                if let Some(other) = &branch.alt {
                    self.out.push_str("} else {\n");
                    self.block(std::slice::from_ref(other));
                }
                self.out.push_str("}\n");
                Ok(())
            }
            ast::Stmt::For(_) | ast::Stmt::While(_) | ast::Stmt::DoWhile(_) => self.around(statement, None),
            ast::Stmt::Labeled(labeled) if matches!(&*labeled.body, ast::Stmt::For(_) | ast::Stmt::While(_) | ast::Stmt::DoWhile(_)) => {
                self.around(&labeled.body, Some(labeled.label.sym.to_string()))
            }
            ast::Stmt::Break(out) => {
                let Some(at) = self.of_label(out.label.as_ref(), true) else { return self.refuse(out.span, "this leaves what is no loop", None) };
                if at + 1 == self.loops.len() && !self.loops[at].split {
                    self.out.push_str("break;\n");
                } else {
                    self.loops[at].broken = true;
                    let _ = writeln!(self.out, "goto end_{};", self.loops[at].number);
                }
                Ok(())
            }
            ast::Stmt::Continue(on) => {
                let Some(at) = self.of_label(on.label.as_ref(), false) else { return self.refuse(on.span, "this goes on in what is no loop", None) };
                // C's own is of the loop around too, also in a `switch`.
                if self.loops[at + 1..].iter().all(|one| one.choice) && !self.loops[at].steps {
                    self.out.push_str("continue;\n");
                } else {
                    self.loops[at].continued = true;
                    let _ = writeln!(self.out, "goto next_{};", self.loops[at].number);
                }
                Ok(())
            }
            ast::Stmt::Throw(_) | ast::Stmt::Try(_) => self.refuse(statement.span(), "errors need a runtime", Some("return a number that says what is wrong")),
            ast::Stmt::ForOf(_) | ast::Stmt::ForIn(_) => self.refuse(statement.span(), "this kind of loop needs a runtime", Some("count: for (let i = 0; i < values.length; i++)")),
            ast::Stmt::Switch(choice) => self.choice(choice),
            ast::Stmt::Decl(ast::Decl::Fn(_)) => self.refuse(statement.span(), "a function in a function can outlive it, which needs a runtime", Some("put it beside this one")),
            _ => self.refuse(statement.span(), "this needs a runtime", None),
        }
    }

    /// What a `break`, or a `continue`, is of.
    fn of_label(&self, label: Option<&ast::Ident>, leaves: bool) -> Option<usize> {
        match label {
            None => self.loops.iter().rposition(|one| leaves || !one.choice),
            Some(label) => self.loops.iter().position(|one| one.label.as_deref() == Some(&*label.sym)),
        }
    }

    /// `switch`: which case it is, as JavaScript finds it, and then C's own over that.
    fn choice(&mut self, choice: &ast::SwitchStmt) -> Result<()> {
        let value = self.expression(&choice.discriminant)?;
        if !value.is_number() && !value.is_big() {
            return self.refuse(choice.discriminant.span(), "a switch here is over a number", None);
        }
        self.out.push_str("{\n");
        let at = self.out.len();
        let value = self.kept(value, at);
        let mut which = String::new();
        for (at, case) in choice.cases.iter().enumerate() {
            let Some(test) = &case.test else { continue };
            let (test, before) = self.apart(|lower| lower.expression(test));
            let test = test?;
            if !before.is_empty() || !(test.is_number() || test.is_big()) {
                return self.refuse(case.span, "a case here is a number that is known without doing anything", None);
            }
            let same = self.operated(ast::BinaryOp::EqEqEq, value.clone(), test, case.span)?;
            let _ = write!(which, "{} ? {at} : ", same.code);
        }
        let other = choice.cases.iter().position(|case| case.test.is_none()).map_or(-1, |at| at as i64);
        let _ = writeln!(self.out, "switch ({which}{other}) {{");
        let number = self.number();
        self.loops.push(Loop { number, label: None, steps: false, continued: false, broken: false, split: false, choice: true });
        for (at, case) in choice.cases.iter().enumerate() {
            let _ = writeln!(self.out, "case {at}: {{");
            self.block(&case.cons);
            self.out.push_str("}\n");
        }
        self.loops.pop();
        self.out.push_str("}\n}\n");
        Ok(())
    }

    fn returns(&mut self, value: Option<&ast::Expr>, span: Span) -> Result<()> {
        match (value, self.result) {
            (None, Type::Void) => self.out.push_str("return;\n"),
            (None, _) => return self.refuse(span, "this returns nothing, and the function says that it returns something", None),
            (Some(value), Type::Void) => {
                self.effect(value)?;
                self.out.push_str("return;\n");
            }
            (Some(value), result) => {
                let made = self.valued(value, result)?;
                let code = self.converted(&made, result, value.span())?;
                let _ = writeln!(self.out, "return {code};");
            }
        }
        Ok(())
    }

    fn variable(&mut self, one: &ast::VarDeclarator, constant: bool, rest: &[ast::Stmt]) -> Result<()> {
        let ast::Pat::Ident(ident) = &one.name else {
            return self.refuse(one.name.span(), "taking an object apart needs a runtime", None);
        };
        let name = ident.id.sym.to_string();
        let made = self.initialized(one, ident, constant || !assigns(&name, rest));
        match made {
            Ok(local) => {
                self.declare(&name, Local { constant, ..local });
                Ok(())
            }
            Err(refused) => {
                // What uses it is not wrong for that.
                self.declare(&name, Local { c: String::new(), kind: Kind::Wrong, of: None, constant, below: Vec::new() });
                Err(refused)
            }
        }
    }

    /// The variable that `one` makes; `stays`: it is given no other value.
    fn initialized(&mut self, one: &ast::VarDeclarator, ident: &ast::BindingIdent, stays: bool) -> Result<Local> {
        let c = format!("{}_{}", plain(&ident.id.sym), self.number());
        let of = match &ident.type_ann {
            Some(of) => Some(self.program.type_of(self.module, &of.type_ann)?),
            None => None,
        };
        let Some(init) = &one.init else {
            return self.refuse(one.span, format!("{} has no value yet: it is undefined, which is no number", ident.id.sym), Some("give it one, such as 0"));
        };
        if let Some(local) = self.made_here(init, &c)? {
            return match of {
                Some(of) if Some(of) != local.of => self.refuse(init.span(), "this is not of the type that is said", None),
                _ => Ok(local),
            };
        }
        let value = match of {
            Some(of) => self.valued(init, of)?,
            None => self.expression(init)?,
        };
        if let Some(of) = of {
            let code = self.converted(&value, of, init.span())?;
            let _ = writeln!(self.out, "{} {c} = {code};", of.c());
            return Ok(Self::local(c, of, false));
        }
        match value.kind {
            Kind::Int(low, high) if stays => {
                let _ = writeln!(self.out, "const int64_t {c} = {};", value.code);
                Ok(Local { c, kind: Kind::Int(low, high), of: None, constant: false, below: Vec::new() })
            }
            Kind::Big(..) if stays => {
                let _ = writeln!(self.out, "const uint64_t {c} = {};", value.code);
                Ok(Local { c, kind: value.kind, of: None, constant: false, below: Vec::new() })
            }
            Kind::Big(..) => self.refuse(ident.id.span, format!("the type of {} is not said", ident.id.sym), Some(&format!("let {}: u64", ident.id.sym))),
            Kind::F64 | Kind::Int(..) => {
                let name = &ident.id.sym;
                let help = if value.kind == Kind::F64 { "say how it is a whole number: (...) | 0 or >>> 0".to_owned() } else { format!("say its type: let {name}: i32") };
                self.program.fraction(self.module, ident.id.span, format!("{name} is a number, so it can be a fraction"), &help);
                let _ = writeln!(self.out, "double {c} = {};", value.float());
                Ok(Self::local(c, Type::F64, false))
            }
            Kind::Bool => {
                let _ = writeln!(self.out, "bool {c} = {};", value.code);
                Ok(Self::local(c, Type::Bool, false))
            }
            Kind::Array(_) => self.refuse(init.span(), "an array has one name here", None),
            Kind::Object(of) => {
                if !stays {
                    return self.refuse(one.span, "an object has one name here, which is always its own", Some("make it a const"));
                }
                let _ = writeln!(self.out, "{} *const {c} = {};", of.c, value.code);
                Ok(Self::local(c, Type::Object(of), true))
            }
            Kind::Register(_) => {
                let _ = writeln!(self.out, "const uintptr_t {c} = {};", value.code);
                Ok(Local { c, kind: value.kind, of: None, constant: true, below: Vec::new() })
            }
            Kind::Void | Kind::Wrong => self.refuse(init.span(), "this has no value", None),
        }
    }

    /// `expression`, which is to be of type `of`. Of a `bigint` each side of a choice is made one by itself.
    fn valued(&mut self, expression: &ast::Expr, of: Type) -> Result<Value> {
        match (unwrapped(expression), of) {
            (ast::Expr::Cond(choice), Type::Whole(whole)) if whole.is_big() => {
                let side = |lower: &mut Self, side: &ast::Expr| {
                    let value = lower.valued(side, of)?;
                    let code = lower.converted(&value, of, side.span())?;
                    Ok(lower.read(of, code))
                };
                let test = self.test(&choice.test)?;
                self.chosen(test, |lower| side(lower, &choice.cons), |lower| side(lower, &choice.alt), choice.span)
            }
            _ => self.expression(expression),
        }
    }

    /// What `init` makes, named `c`: an array, a text's bytes, an object or a table of them. `None`: nothing new.
    fn made_here(&mut self, init: &ast::Expr, c: &str) -> Result<Option<Local>> {
        let inner = match init {
            ast::Expr::Paren(inner) => &*inner.expr,
            other => other,
        };
        match inner {
            ast::Expr::New(new) => {
                match self.class_of(new) {
                    Some(of) => self.object(new, of, c).map(Some),
                    None => self.array(new, c).map(Some),
                }
            }
            ast::Expr::Call(call) => match self.native_name(call) {
                Some("bytes") => self.bytes(call, c).map(Some),
                Some("objects") => self.objects(call, c).map(Some),
                Some("shared") => self.shared(call, c).map(Some),
                Some(_) => Ok(None),
                None => self.part_of(call, c),
            },
            ast::Expr::Array(list) => self.listed(list, c).map(Some),
            // One more name for an array that is there.
            ast::Expr::Ident(_) | ast::Expr::Member(_) | ast::Expr::TsNonNull(_) if !self.outside && !matches!(unwrapped(inner), ast::Expr::Call(_)) => {
                let (array, code) = self.apart(|lower| lower.array_of(inner));
                let array = array?.and_then(|local| if let Kind::Array(element) = local.kind { Some(Local { of: Some(Type::Array(element)), constant: true, ..local }) } else { None });
                if array.is_some() {
                    self.out.push_str(&code);
                }
                Ok(array)
            }
            _ => Ok(None),
        }
    }

    /// `values.subarray(from, to)`, of which no element is copied. `None`: it is another call.
    fn part_of(&mut self, call: &ast::CallExpr, c: &str) -> Result<Option<Local>> {
        let Some(whole) = part_of(call) else { return Ok(None) };
        let Some(Local { c: array, kind: Kind::Array(element), .. }) = self.array_of(whole)? else { return Ok(None) };
        if let Element::Object(_) = element {
            return self.refuse(call.span, "a part of a table is a new array, which needs a runtime", Some("take the table, and where the part begins and ends"));
        }
        if self.outside || call.args.len() > 2 {
            return self.refuse(call.span, "a part of an array is made in a function, by where it begins and ends", None);
        }
        let values = self.arguments(&call.args)?;
        let mut ends = Vec::with_capacity(2);
        for (value, argument) in values.iter().zip(&call.args) {
            ends.push(match value.kind {
                Kind::Int(0, 0) => "0".to_owned(),
                Kind::Int(..) => format!("v_whole_end({}, {array}_length)", value.code),
                Kind::F64 => format!("v_part_end({}, {array}_length)", value.code),
                _ => return self.refuse(argument.expr.span(), "this is not a number", None),
            });
        }
        let from = ends.first().map_or("0", String::as_str);
        let to = ends.get(1).cloned().unwrap_or_else(|| format!("{array}_length"));
        let _ = writeln!(self.out, "const size_t {c}_from = {from}, {c}_to = {to};\n__typeof__(&{array}[0]) const {c} = {array} + {c}_from;\nconst size_t {c}_length = {c}_to > {c}_from ? {c}_to - {c}_from : 0;");
        Ok(Some(Self::local(c.into(), Type::Array(element), true)))
    }

    /// `[new Point(), new Point()]`: a table of objects.
    fn listed(&mut self, list: &ast::ArrayLit, c: &str) -> Result<Local> {
        let mut all: Vec<(&ast::NewExpr, Of)> = Vec::with_capacity(list.elems.len());
        for one in &list.elems {
            let new = one.as_ref().filter(|one| one.spread.is_none()).and_then(|one| unwrapped(&one.expr).as_new());
            let class = new.and_then(|new| self.class_of(new));
            let (Some(new), Some(of)) = (new, class) else {
                return self.refuse(list.span, "an array that grows needs a runtime", Some("say what it has: new Float64Array([1, 2, 3]), or [new Point(), new Point()]"));
            };
            if all.first().is_some_and(|(_, first)| *first != of) {
                return self.refuse(new.span, "the objects of a table are all of one class", None);
            }
            all.push((new, of));
        }
        let Some(&(_, of)) = all.first() else {
            return self.refuse(list.span, "an array that grows needs a runtime", Some("say what it has: new Float64Array([1, 2, 3]), or [new Point(), new Point()]"));
        };
        self.known(of, list.span)?;
        self.table(of, all.len() as i64, c, list.span)?;
        for (at, (new, _)) in all.into_iter().enumerate() {
            self.constructed(new, of, &format!("&{c}[{at}]"))?;
        }
        Ok(Self::local(c.into(), Type::Array(Element::Object(of)), true))
    }

    /// The class of this program that `new` makes an object of.
    fn class_of(&self, new: &ast::NewExpr) -> Option<Of> {
        match self.program.modules[self.module].types.get(&*new.callee.as_ident()?.sym) {
            Some(Type::Object(of)) => Some(*of),
            _ => None,
        }
    }

    /// Objects of `of`, one after another, as they are before a constructor.
    fn table(&mut self, of: Of, size: i64, c: &str, span: Span) -> Result<()> {
        let place = self.room(size.saturating_mul(self.program.classes[of.class].size), span)?;
        let first = self.first(of, span)?;
        // Zeros need no room in the program's file.
        let first = if self.program.zeros(of) { "{0}".to_owned() } else { format!("{{[0 ... {}] = {first}}}", size - 1) };
        self.program.sizes.insert(c.into(), size);
        let _ = writeln!(self.out, "{place}{} {c}[{size}] = {first};\n{place}const size_t {c}_length = {size};", of.c);
        Ok(())
    }

    /// What an object of `of` is at first.
    fn first(&mut self, of: Of, span: Span) -> Result<String> {
        let first = self.program.first(of);
        if self.outside && !is_fixed(&first) {
            return self.refuse(span, format!("what {} has at first is made by code, and nothing runs when a program starts", of.c), Some("write the values themselves in the class"));
        }
        Ok(first)
    }

    /// Runs the constructor of `of`, if it has one, for the object at `c`, as `new` says.
    fn constructed(&mut self, new: &ast::NewExpr, of: Of, c: &str) -> Result<()> {
        let arguments = new.args.as_deref().unwrap_or_default();
        let Some(constructor) = self.program.classes[of.class].methods.get("constructor").copied() else {
            return if arguments.is_empty() { Ok(()) } else { self.refuse(new.span, format!("{} has no constructor that takes this", of.c), None) };
        };
        if self.outside {
            return self.refuse(new.span, "an object outside functions is one of a class without a constructor: nothing runs when a program starts", None);
        }
        let given = self.given(constructor, 1, arguments, of.c, new.span)?;
        let made = &self.program.functions[constructor].c;
        let _ = writeln!(self.out, "{made}({});", std::iter::once(c.to_owned()).chain(given).collect::<Vec<_>>().join(", "));
        Ok(())
    }

    /// Room for `size` bytes more: on the stack, where there is not much, unless it is outside functions.
    fn room(&mut self, size: i64, span: Span) -> Result<&'static str> {
        if self.outside {
            return Ok("static ");
        }
        if self.fixed {
            return Ok("static const ");
        }
        self.made = self.made.saturating_add(size);
        if self.made > STACK {
            return self.refuse(span, format!("what a function makes is on the stack, and has {} KiB at most", STACK >> 10), Some("make it a const outside functions, or take it as a parameter"));
        }
        Ok("")
    }

    /// A size that is known when it is built.
    fn size(&mut self, size: Option<&ast::ExprOrSpread>, span: Span) -> Result<i64> {
        let kind = match size {
            Some(size) if size.spread.is_none() => self.expression(&size.expr)?.kind,
            _ => Kind::Void,
        };
        match kind {
            Kind::Int(size, same) if size == same && size >= 1 => Ok(size),
            _ => self.refuse(span, "what is made here has a size that is known when it is built, of 1 or more", Some("take it as a parameter")),
        }
    }

    /// `new Float64Array(16)`.
    fn array(&mut self, new: &ast::NewExpr, c: &str) -> Result<Local> {
        let Some(element) = new.callee.as_ident().and_then(|name| Element::of(&name.sym)) else {
            return self.refuse(new.span, "this is no class of this program, nor a typed array: it needs a runtime", None);
        };
        let (size, first) = self.filled(new, element)?;
        self.fixed &= is_fixed(&first);
        let place = self.room(size.saturating_mul(element.size()), new.span)?;
        self.program.sizes.insert(c.into(), size);
        let _ = writeln!(self.out, "{place}{} {c}[{size}] = {first};\n{}const size_t {c}_length = {size};", element.c(), place.trim_end_matches("const "));
        Ok(Self::local(c.into(), Type::Array(element), true))
    }

    /// How many elements `new Float64Array(16)` or `new Float64Array([1, 2, 3])` has, and the C of what they are.
    fn filled(&mut self, new: &ast::NewExpr, element: Element) -> Result<(i64, String)> {
        let given = if let Some([given]) = new.args.as_deref() { Some(given) } else { None };
        let Some(ast::Expr::Array(list)) = given.filter(|given| given.spread.is_none()).map(|given| unwrapped(&given.expr)) else {
            return Ok((self.size(given, new.span)?, "{0}".into()));
        };
        let values: Option<Vec<ast::ExprOrSpread>> = list.elems.iter().cloned().collect();
        let Some(values) = values.filter(|values| !values.is_empty()) else {
            return self.refuse(list.span, "what an array has is said here for each element, of which there is one or more", Some("new Float64Array([1, 2, 3])"));
        };
        let made = self.arguments(&values)?;
        let mut first = Vec::with_capacity(made.len());
        for (value, said) in made.iter().zip(&values) {
            let code = self.stored(element, value, said.expr.span())?;
            if self.outside && !is_fixed(&code) {
                return self.refuse(said.expr.span(), "this is made by code, and nothing runs when a program starts", Some("write the number itself"));
            }
            first.push(code);
        }
        Ok((first.len() as i64, format!("{{{}}}", first.join(", "))))
    }

    /// An array or an object that is a field of each object of a class.
    fn part(&mut self, new: &ast::NewExpr, name: &str) -> Result<Field> {
        let called = new.callee.as_ident().map(|name| name.sym.to_string()).unwrap_or_default();
        if let Some(&Type::Object(of)) = self.program.modules[self.module].types.get(&called) {
            self.known(of, new.span)?;
            if self.program.classes[of.class].methods.contains_key("constructor") || new.args.as_ref().is_some_and(|args| !args.is_empty()) {
                return self.refuse(new.span, "an object in another is one without a constructor here", None);
            }
            return Ok(Field { name: name.into(), of: Type::Object(of), length: 0, first: self.program.first(of) });
        }
        let Some(element) = Element::of(&called) else { return self.refuse(new.span, "this needs a runtime", None) };
        let (length, first) = self.filled(new, element)?;
        Ok(Field { name: name.into(), of: Type::Array(element), length, first })
    }

    /// Whether the class was read: an object of one further down cannot be made.
    fn known(&mut self, of: Of, span: Span) -> Result<()> {
        if self.program.classes[of.class].ready { Ok(()) } else { self.refuse(span, format!("{} is used before its declaration", of.c), None) }
    }

    /// `new Page(1)`.
    fn object(&mut self, new: &ast::NewExpr, of: Of, c: &str) -> Result<Local> {
        self.known(of, new.span)?;
        let place = self.room(self.program.classes[of.class].size, new.span)?;
        let first = self.first(of, new.span)?;
        let _ = writeln!(self.out, "{place}{} {c} = {first};", of.c);
        self.constructed(new, of, &format!("&{c}"))?;
        Ok(Self::local(format!("(&{c})"), Type::Object(of), true))
    }

    /// `objects(Page, 256)`.
    fn objects(&mut self, call: &ast::CallExpr, c: &str) -> Result<Local> {
        let class = call.args.first().and_then(|of| of.expr.as_ident()).and_then(|name| self.program.modules[self.module].types.get(&*name.sym).copied());
        let (Some(Type::Object(of)), 2) = (class, call.args.len()) else {
            return self.refuse(call.span, "objects takes a class and how many", Some("objects(Page, 256)"));
        };
        self.known(of, call.span)?;
        if self.program.classes[of.class].methods.contains_key("constructor") {
            return self.refuse(call.span, "a table is of a class without a constructor", None);
        }
        let size = self.size(call.args.get(1), call.span)?;
        self.table(of, size, c, call.span)?;
        Ok(Self::local(c.into(), Type::Array(Element::Object(of)), true))
    }

    /// The name that `call` has in `vela:ffi`, when it calls something of that.
    fn native_name(&self, call: &ast::CallExpr) -> Option<&str> {
        let name = call.callee.as_expr()?.as_ident()?;
        self.program.modules[self.module].native.get(&*name.sym).map(String::as_str)
    }

    /// `bytes('a text')`: its UTF-8, in an array of this call of the function.
    fn bytes(&mut self, call: &ast::CallExpr, c: &str) -> Result<Local> {
        let text = match &*call.args {
            [text] if text.spread.is_none() => match &*text.expr {
                ast::Expr::Lit(ast::Lit::Str(text)) => text.value.as_str().map(str::to_owned),
                ast::Expr::Tpl(text) if text.exprs.is_empty() => text.quasis[0].cooked.as_ref().and_then(|text| text.as_str()).map(str::to_owned),
                _ => None,
            },
            _ => None,
        };
        let Some(text) = text.filter(|text| !text.is_empty()) else {
            return self.refuse(call.span, "bytes takes a text that is written here, and not an empty one", None);
        };
        let place = self.room(text.len() as i64, call.span)?;
        let bytes: Vec<String> = text.bytes().map(|byte| byte.to_string()).collect();
        self.program.sizes.insert(c.into(), text.len() as i64);
        let _ = writeln!(self.out, "{place}uint8_t {c}[] = {{{}}};\n{}const size_t {c}_length = {};", bytes.join(","), place.trim_end_matches("const "), text.len());
        Ok(Self::local(c.into(), Type::Array(Element::Whole(Whole::U8)), true))
    }

    /// `shared<u32>(0)`: a value that others change too, as what handles an interrupt.
    fn shared(&mut self, call: &ast::CallExpr, c: &str) -> Result<Local> {
        if !self.outside {
            return self.refuse(call.span, "what is shared is there for all: a const outside functions", None);
        }
        let of = match call.type_args.as_deref().map(|of| &*of.params) {
            Some([of]) => self.program.type_of(self.module, of)?,
            _ => Type::Void,
        };
        let (Type::Whole(whole), [first]) = (of, &*call.args) else {
            return self.refuse(call.span, "shared has one of the whole types of 'vela:ffi', and its first value", Some("for example shared<u32>(0)"));
        };
        let value = self.expression(&first.expr)?;
        let value = self.converted(&value, of, first.expr.span())?;
        let _ = writeln!(self.out, "static volatile {} {c} = {value};", whole.c());
        Ok(Local { c: format!("(uintptr_t)&{c}"), kind: Kind::Register(whole), of: None, constant: true, below: Vec::new() })
    }

    /// `register<u32>(0x09000000)`.
    fn register(&mut self, call: &ast::CallExpr) -> Result<Value> {
        let of = match call.type_args.as_deref().map(|of| &*of.params) {
            Some([of]) => self.program.type_of(self.module, of)?,
            _ => return self.refuse(call.span, "the type of the register is not said", Some("for example register<u32>(0x09000000)")),
        };
        let Type::Whole(whole) = of else {
            return self.refuse(call.span, "a register is one of the whole types of 'vela:ffi'", Some("for example register<u32>(0x09000000)"));
        };
        let [address] = &*call.args else { return self.refuse(call.span, "a register is given its address", None) };
        // One at the top of the addresses is more than a number counts to, and yet exact.
        if let ast::Expr::Lit(ast::Lit::Num(number)) = &*address.expr
            && number.value >= 0.0
            && number.value < 18446744073709551616.0
            && number.value.fract() == 0.0
        {
            return Ok(Value::new(format!("UINT64_C({:#x})", number.value as u64), Kind::Register(whole)));
        }
        let value = self.expression(&address.expr)?;
        match value.kind {
            Kind::Int(low, _) if low >= 0 => Ok(Value::new(value.code, Kind::Register(whole))),
            Kind::Big(..) if value.held_by() == Some(Whole::U64) => Ok(Value::new(value.code, Kind::Register(whole))),
            _ => self.refuse(address.expr.span(), "an address is a whole number that is not below 0", Some("say that it is one: (...) >>> 0")),
        }
    }

    /// The register that `member` is the `value` of.
    fn registered(&mut self, member: &ast::MemberExpr) -> Result<Option<(String, Whole)>> {
        let value = match &*member.obj {
            ast::Expr::Ident(name) => self.held(name)?.map(|local| (local.c, local.kind)),
            ast::Expr::Call(call) if self.native_name(call) == Some("register") => {
                let value = self.register(call)?;
                Some((value.code, value.kind))
            }
            _ => None,
        };
        let Some((code, Kind::Register(whole))) = value else { return Ok(None) };
        if member.prop.as_ident().is_none_or(|name| &*name.sym != "value") {
            return self.refuse(member.prop.span(), "a register has only its value", None);
        }
        Ok(Some((format!("*(volatile {} *)(uintptr_t)({code})", whole.c()), whole)))
    }

    /// Whether `last` is the same in each round of a loop with this body.
    fn settled(&mut self, last: &ast::Expr, body: &ast::Stmt) -> bool {
        match unwrapped(last) {
            ast::Expr::Lit(ast::Lit::Num(_)) => true,
            ast::Expr::Ident(name) => !assigns(&name.sym, [body]),
            ast::Expr::Member(member) => {
                // An array's length is that for good; a field can have that name too.
                let length = member.prop.as_ident().is_some_and(|name| &*name.sym == "length") && root(&member.obj).is_some() && {
                    let told = self.program.problems.len();
                    let (array, _) = self.apart(|lower| lower.array_of(&member.obj));
                    self.program.problems.truncate(told);
                    matches!(array, Ok(Some(Local { kind: Kind::Array(_), .. })))
                };
                length || {
                    let name = member.prop.as_ident().filter(|_| root(&member.obj).is_some());
                    name.is_some_and(|name| !self.program.can_change(self.module, &name.sym, body))
                }
            }
            ast::Expr::TsAs(cast) => self.settled(&cast.expr, body),
            ast::Expr::Bin(binary) => {
                use ast::BinaryOp as Op;
                matches!(binary.op, Op::Add | Op::Sub | Op::Mul | Op::Div | Op::RShift | Op::ZeroFillRShift | Op::BitAnd | Op::BitOr)
                    && self.settled(&binary.left, body)
                    && self.settled(&binary.right, body)
            }
            _ => false,
        }
    }

    /// What the counter of a loop is, when that is a whole number in a known range.
    fn counter(&mut self, of: &ast::ForStmt) -> Option<Counter> {
        let Some(ast::VarDeclOrExpr::VarDecl(declaration)) = &of.init else { return None };
        let [one] = &*declaration.decls else { return None };
        let ident = one.name.as_ident().filter(|ident| ident.type_ann.is_none())?;
        let name = &*ident.id.sym;
        let is_it = |expression: &ast::Expr| matches!(expression, ast::Expr::Ident(ident) if &*ident.sym == name);
        if assigns(name, [&*of.body]) {
            return None;
        }
        let step = match of.update.as_deref()? {
            ast::Expr::Update(update) if is_it(&update.arg) => if update.op == ast::UpdateOp::PlusPlus { 1 } else { -1 },
            ast::Expr::Assign(assign) => {
                let ast::AssignTarget::Simple(ast::SimpleAssignTarget::Ident(target)) = &assign.left else { return None };
                // A number, or a const that is one.
                let told = self.program.problems.len();
                let (by, _) = self.apart(|lower| lower.expression(&assign.right));
                self.program.problems.truncate(told);
                let Kind::Int(by @ 1..=65536, same) = by.ok()?.kind else { return None };
                if by != same {
                    return None;
                }
                match assign.op {
                    _ if &*target.id.sym != name => return None,
                    ast::AssignOp::AddAssign => by,
                    ast::AssignOp::SubAssign => -by,
                    _ => return None,
                }
            }
            _ => return None,
        };
        let ast::Expr::Bin(test) = of.test.as_deref()? else { return None };
        if !is_it(&test.left) || mentions(name, &test.right) {
            return None;
        }
        // Looked at here for what they are only: they are made again, where what is wrong is told.
        let told = self.program.problems.len();
        let (looked, _) = self.apart(|lower| {
            let first = lower.expression(one.init.as_deref()?).ok()?;
            let last = lower.expression(&test.right).ok()?;
            Some((first, last))
        });
        self.program.problems.truncate(told);
        let (first, last) = looked?;
        let Kind::Int(low, high) = first.kind else { return None };
        let (least, most) = match last.kind {
            Kind::Int(least, most) => (least, most),
            // So many rounds are not done.
            Kind::F64 => (-SAFE, SAFE),
            _ => return None,
        };
        let (body, all) = match (test.op, step > 0) {
            (ast::BinaryOp::Lt, true) => ((low, (most - 1).max(low)), (low, high.max(most - 1 + step))),
            (ast::BinaryOp::LtEq, true) => ((low, most.max(low)), (low, high.max(most + step))),
            (ast::BinaryOp::Gt, false) => (((least + 1).min(high), high), (low.min(least + 1 + step), high)),
            (ast::BinaryOp::GtEq, false) => ((least.min(high), high), (low.min(least + step), high)),
            _ => return None,
        };
        let below = (test.op == ast::BinaryOp::Lt && low >= 0)
            .then(|| match &*test.right {
                ast::Expr::Member(member) if member.prop.as_ident().is_some_and(|name| &*name.sym == "length") => member.obj.as_ident().cloned(),
                _ => None,
            })
            .flatten()
            .and_then(|array| self.held(&array).ok().flatten())
            .map(|array| array.c);
        let settled = (step > 0 && low >= 0 && self.settled(&test.right, &of.body)).then_some(step);
        Some(Counter { name: name.to_owned(), body, all, below, settled, reaches: test.op == ast::BinaryOp::LtEq })
    }

    /// A loop.
    fn around(&mut self, statement: &ast::Stmt, label: Option<String>) -> Result<()> {
        let number = self.number();
        self.out.push_str("{\n");
        self.scopes.push(HashMap::default());
        self.pending.push(HashSet::default());
        let made = self.looped(statement, label, number);
        let broken = self.loops.pop_if(|one| one.number == number).is_some_and(|one| one.broken);
        self.pending.pop();
        self.scopes.pop();
        self.out.push_str("}\n");
        if broken {
            let _ = writeln!(self.out, "end_{number}:;");
        }
        made
    }

    fn looped(&mut self, statement: &ast::Stmt, label: Option<String>, number: usize) -> Result<()> {
        let empty = Loop { number, label, steps: false, continued: false, broken: false, split: false, choice: false };
        let (test, body, update) = match statement {
            ast::Stmt::While(of) => (Some(&of.test), &of.body, None),
            ast::Stmt::For(of) => {
                match &of.init {
                    Some(ast::VarDeclOrExpr::VarDecl(declaration)) => {
                        if declaration.kind == ast::VarDeclKind::Var {
                            return self.refuse(declaration.span, "a var is of the whole function, also before it", Some("use let"));
                        }
                        if let Some(Counter { name, body: in_body, all, below, settled, reaches }) = self.counter(of) {
                            let init = declaration.decls[0].init.as_deref().expect("it was looked at");
                            let first = self.expression(init)?;
                            let c = format!("{}_{}", plain(&name), self.number());
                            let _ = writeln!(self.out, "int64_t {c} = {};", first.code);
                            let counter = Local { c: c.clone(), kind: Kind::Int(all.0, all.1), of: None, constant: false, below: Vec::new() };
                            if let Some(step) = settled {
                                let counter = Local { kind: Kind::Int(in_body.0, in_body.1), constant: true, ..counter };
                                let test = of.test.as_deref().and_then(|test| test.as_bin()).expect("it was looked at");
                                return self.counted(&name, counter, below, step, &test.right, reaches, &of.body, empty);
                            }
                            self.declare(&name, counter.clone());
                            self.out.push_str("for (;;) {\n");
                            self.leaves(of.test.as_deref().expect("it was looked at"))?;
                            self.loops.push(Loop { steps: true, ..empty });
                            self.declare(&name, Local { kind: Kind::Int(in_body.0, in_body.1), below: below.into_iter().collect(), constant: true, ..counter });
                            self.round(&of.body, number);
                            let by = match of.update.as_deref() {
                                Some(ast::Expr::Assign(assign)) => {
                                    let by = self.expression(&assign.right)?;
                                    format!("{} {}", if assign.op == ast::AssignOp::AddAssign { "+=" } else { "-=" }, by.code)
                                }
                                Some(ast::Expr::Update(update)) if update.op == ast::UpdateOp::MinusMinus => "-= 1".into(),
                                _ => "+= 1".into(),
                            };
                            let _ = write!(self.out, "{c} {by};\n}}\n");
                            return Ok(());
                        }
                        for one in &declaration.decls {
                            // What the loop does with it is in the loop itself.
                            self.variable(one, declaration.kind == ast::VarDeclKind::Const, std::slice::from_ref(statement))?;
                        }
                    }
                    Some(ast::VarDeclOrExpr::Expr(first)) => self.effect(first)?,
                    None => {}
                }
                (of.test.as_ref(), &of.body, of.update.as_ref())
            }
            ast::Stmt::DoWhile(of) => {
                self.loops.push(Loop { steps: true, ..empty });
                self.out.push_str("for (;;) {\n");
                self.round(&of.body, number);
                self.leaves(&of.test)?;
                self.out.push_str("}\n");
                return Ok(());
            }
            _ => unreachable!("it is a loop"),
        };
        self.out.push_str("for (;;) {\n");
        if let Some(test) = test {
            self.leaves(test)?;
        }
        self.loops.push(Loop { steps: update.is_some(), ..empty });
        self.round(body, number);
        if let Some(update) = update {
            self.effect(update)?;
        }
        self.out.push_str("}\n");
        Ok(())
    }

    /// A loop that counts up to what stays the same: one of C's, which its compiler knows best. When the body has
    /// elements of arrays that may be shorter, it is two: first as far as all of them have one, and then the rest.
    #[allow(clippy::too_many_arguments)]
    fn counted(&mut self, name: &str, counter: Local, below: Option<String>, step: i64, last: &ast::Expr, reaches: bool, body: &ast::Stmt, empty: Loop) -> Result<()> {
        let (c, number) = (counter.c.clone(), empty.number);
        let value = self.expression(last)?;
        let end = match value.kind {
            Kind::Int(..) => format!("({}) + {}", value.code, i64::from(reaches)),
            _ if reaches => format!("v_end_with({})", value.code),
            _ => format!("v_end({})", value.code),
        };
        let _ = writeln!(self.out, "const int64_t end{number} = {end};");
        let known: Vec<String> = below.into_iter().collect();
        let Indexed { arrays, places, names, loops } = indexed(name, body);
        let mut more = Vec::new();
        for array in arrays {
            if let Some(Local { c, kind: Kind::Array(_), .. }) = self.held(&array)?
                && !known.contains(&c)
                && !more.contains(&c)
            {
                more.push(c);
            }
        }
        // One inside another would be there four times.
        let places = if loops || names.contains_key(name) { Vec::new() } else { self.lines(places, &names, name, &c, number, body)? };
        if !(more.is_empty() && places.is_empty()) && !loops {
            let _ = writeln!(self.out, "int64_t all{number} = end{number};");
            for array in &more {
                let _ = writeln!(self.out, "if ((uint64_t)all{number} > {array}_length && all{number} > 0) all{number} = (int64_t){array}_length;");
            }
            let within = self.within.len();
            if !places.is_empty() {
                let _ = writeln!(self.out, "const int64_t last{number} = all{number} - 1;\nbool sure{number} = true;");
                for (one, code) in places {
                    self.out.push_str(&code);
                    let (Line { first, last, by, .. }, array) = (&one.line, &one.local.c);
                    let _ = match *by {
                        // As far as it has elements.
                        Some(by) if by > 0 => writeln!(self.out, "sure{number} &= {first} >= 0;\nif (sure{number}) {{ const int64_t fit = {c} + ((int64_t){array}_length - {first} + {}) / {by}; if (fit < all{number}) all{number} = fit; }}", by - 1),
                        _ => writeln!(self.out, "sure{number} &= {first} >= 0 && {first} < (int64_t){array}_length && {last} >= 0 && {last} < (int64_t){array}_length;"),
                    };
                    self.within.push(one);
                }
                let _ = writeln!(self.out, "if (!sure{number}) all{number} = {c};");
            }
            self.declare(name, Local { below: known.iter().cloned().chain(more).collect(), ..counter.clone() });
            let _ = writeln!(self.out, "for (; {c} < all{number}; {c} += {step}) {{");
            // What is wrong is told of the second, which is as the loop is written.
            let (told, fractions, made) = (self.program.problems.len(), self.program.fractions.len(), self.made);
            self.loops.push(Loop { number, label: empty.label.clone(), steps: false, continued: false, broken: false, split: true, choice: false });
            self.block(std::slice::from_ref(body));
            let broken = self.loops.pop().is_some_and(|one| one.broken);
            let wrong = self.program.problems.split_off(told);
            self.program.fractions.truncate(fractions);
            self.made = made;
            self.within.truncate(within);
            self.out.push_str("}\n");
            self.declare(name, Local { below: known, ..counter });
            let _ = writeln!(self.out, "for (; {c} < end{number}; {c} += {step}) {{");
            self.loops.push(Loop { broken, ..empty });
            self.block(std::slice::from_ref(body));
            self.out.push_str("}\n");
            if self.program.problems.len() == told {
                self.program.problems.extend(wrong);
            }
            return Ok(());
        }
        self.declare(name, Local { below: known, ..counter });
        let _ = writeln!(self.out, "for (; {c} < end{number}; {c} += {step}) {{");
        self.loops.push(empty);
        self.block(std::slice::from_ref(body));
        // For a `continue` of a loop inside, which names this one.
        if self.loops.last().is_some_and(|one| one.number == number && one.continued) {
            let _ = writeln!(self.out, "next_{number}:;");
        }
        self.out.push_str("}\n");
        Ok(())
    }

    /// Of `places` in the loop `number`, whose counter is `name`, those that go up or down evenly, and what has to be
    /// done first for each.
    fn lines(&mut self, places: Vec<(ast::Expr, ast::Expr)>, names: &HashMap<String, Option<ast::Expr>>, name: &str, c: &str, number: usize, body: &ast::Stmt) -> Result<Vec<(Within, String)>> {
        let mut lines = Vec::new();
        for (array, place) in places {
            if root(&array).is_none_or(|name| names.contains_key(name)) {
                continue;
            }
            let (made, code) = self.apart(|lower| {
                let local = lower.array_of(&array)?.filter(|local| matches!(local.kind, Kind::Array(_)));
                Ok(local.zip(lower.line(&place, names, (name, c, number), body)))
            });
            if let Some((local, line)) = made? {
                lines.push((Within { array, local, place, line }, code));
            }
        }
        Ok(lines)
    }

    /// What `expression` is in the rounds of a loop, when that is a whole number that goes up or down evenly. Each
    /// step on the way is one that an `f64` has exactly, or the loop's `sure` is made false.
    fn line(&mut self, expression: &ast::Expr, names: &HashMap<String, Option<ast::Expr>>, counter: (&str, &str, usize), body: &ast::Stmt) -> Option<Line> {
        use ast::BinaryOp as Op;
        let (name, c, number) = counter;
        let expression = unwrapped(expression);
        match expression {
            ast::Expr::Ident(ident) if &*ident.sym == name => Some(Line { first: c.into(), last: format!("last{number}"), any: c.into(), by: Some(1) }),
            ast::Expr::Ident(ident) if let Some(value) = names.get(&*ident.sym) => {
                // Another of that name is outside the body, and it is not looked at which of them this is.
                let around = self.scopes.iter().any(|scope| scope.contains_key(&*ident.sym)) || self.pending.iter().any(|names| names.contains(&*ident.sym));
                if around || self.program.named(self.module, &ident.sym, 0).is_some() {
                    return None;
                }
                self.line(value.as_ref()?, names, counter, body)
            }
            ast::Expr::Bin(binary) => {
                let (left, right) = (self.line(&binary.left, names, counter, body)?, self.line(&binary.right, names, counter, body)?);
                let (known, by) = (written(&binary.right), left.by.zip(right.by));
                let (operation, right, by, range) = match binary.op {
                    Op::Add => ("sum", right, by.and_then(|(a, b)| a.checked_add(b)), None),
                    Op::Sub => ("difference", right, by.and_then(|(a, b)| a.checked_sub(b)), None),
                    Op::Mul if left.by == Some(0) => {
                        let by = if right.by == Some(0) { Some(0) } else { written(&binary.left).zip(right.by).and_then(|(a, b)| a.checked_mul(b)) };
                        ("product", right, by, None)
                    }
                    Op::Mul if right.by == Some(0) => ("product", right, known.zip(left.by).and_then(|(a, b)| a.checked_mul(b)), None),
                    // The same number, if it is one of 32 bits.
                    Op::BitOr if known == Some(0) => ("sum", right, left.by, Some(Whole::I32)),
                    Op::ZeroFillRShift if known == Some(0) => ("sum", right, left.by, Some(Whole::U32)),
                    Op::LShift if let Some(bits @ 0..=30) = known => ("product", Line::still(format!("INT64_C({})", 1 << bits)), left.by.and_then(|by| by.checked_mul(1 << bits)), Some(Whole::I32)),
                    _ => return None,
                };
                let still = left.by == Some(0) && right.by == Some(0);
                let mut node = |a: &str, b: &str| {
                    let made = format!("t{}", self.number());
                    let _ = writeln!(self.out, "int64_t {made};\nsure{number} &= v_{operation}({a}, {b}, &{made});");
                    if let Some((low, high)) = range.map(Whole::range) {
                        let _ = writeln!(self.out, "sure{number} &= {made} >= INT64_C({low}) && {made} <= INT64_C({high});");
                    }
                    made
                };
                let first = node(&left.first, &right.first);
                if still {
                    return Some(Line::still(first));
                }
                let last = node(&left.last, &right.last);
                let sign = match operation { "sum" => "+", "difference" => "-", _ => "*" };
                Some(Line { first, last, any: format!("(({}) {sign} ({}))", left.any, right.any), by })
            }
            // It is the same number, which is shown where it is used.
            ast::Expr::TsAs(cast) => self.line(&cast.expr, names, counter, body),
            ast::Expr::Lit(_) => written(expression).map(|known| Line::still(format!("INT64_C({known})"))),
            ast::Expr::Ident(_) | ast::Expr::Member(_) => {
                let stays = match expression {
                    ast::Expr::Ident(ident) => !assigns(&ident.sym, [body]),
                    _ => root(expression).is_some_and(|name| !names.contains_key(name)) && self.settled(expression, body),
                };
                if !stays {
                    return None;
                }
                let (told, fractions) = (self.program.problems.len(), self.program.fractions.len());
                let (value, before) = self.apart(|lower| lower.expression(expression));
                self.program.problems.truncate(told);
                self.program.fractions.truncate(fractions);
                let value = value.ok().filter(|_| before.is_empty())?;
                match value.kind {
                    // For C, what is written to an array could change a field.
                    Kind::Int(low, high) if low != high && expression.is_member() => {
                        let made = format!("t{}", self.number());
                        let _ = writeln!(self.out, "const int64_t {made} = {};", value.code);
                        Some(Line::still(made))
                    }
                    Kind::Int(..) => Some(Line::still(format!("({})", value.code))),
                    Kind::F64 => {
                        let made = format!("t{}", self.number());
                        let _ = writeln!(self.out, "const int64_t {made} = v_whole_part({});\nsure{number} &= (double){made} == ({});", value.code, value.code);
                        Some(Line::still(made))
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// The body of a loop, and the label where `continue` goes.
    fn round(&mut self, body: &ast::Stmt, number: usize) {
        self.out.push_str("{\n");
        self.block(std::slice::from_ref(body));
        self.out.push_str("}\n");
        if self.loops.iter().any(|one| one.number == number && one.continued) {
            let _ = writeln!(self.out, "next_{number}:;");
        }
    }

    /// Leaves the loop when `test` is false.
    fn leaves(&mut self, test: &ast::Expr) -> Result<()> {
        let test = self.test(test)?;
        let _ = writeln!(self.out, "if (!({test})) break;");
        Ok(())
    }

    /// An expression whose value is not used.
    fn effect(&mut self, expression: &ast::Expr) -> Result<()> {
        match expression {
            ast::Expr::Paren(inner) => self.effect(&inner.expr),
            ast::Expr::Seq(sequence) => sequence.exprs.iter().try_for_each(|one| self.effect(one)),
            ast::Expr::Assign(assign) => {
                let operator = match assign.op {
                    ast::AssignOp::Assign => None,
                    op => match op.to_update() {
                        Some(op) => Some(op),
                        None => return self.refuse(assign.span, "this needs a runtime", None),
                    },
                };
                // `values[i]! += 1` is a target too.
                let inner = match &assign.left {
                    ast::AssignTarget::Simple(ast::SimpleAssignTarget::TsNonNull(inner)) => Some(unwrapped(&inner.expr)),
                    ast::AssignTarget::Simple(ast::SimpleAssignTarget::Paren(inner)) => Some(unwrapped(&inner.expr)),
                    _ => None,
                };
                let target = match inner {
                    Some(ast::Expr::Member(member)) => ast::AssignTarget::Simple(ast::SimpleAssignTarget::Member(member.clone())),
                    _ => assign.left.clone(),
                };
                match &target {
                    ast::AssignTarget::Simple(ast::SimpleAssignTarget::Ident(name)) => {
                        let ident = ast::Ident { ..name.id.clone() };
                        self.assign(&ident, assign.span, |lower, before| {
                            let Some(operator) = operator else { return lower.expression(&assign.right) };
                            let at = lower.out.len();
                            let right = lower.expression(&assign.right)?;
                            let before = if lower.out.len() > at { lower.kept(before, at) } else { before };
                            lower.operated(operator, before, right, assign.span)
                        })
                    }
                    ast::AssignTarget::Simple(ast::SimpleAssignTarget::Member(member)) => {
                        self.store(member, operator.is_some(), |lower, before| {
                            let Some(operator) = operator else { return lower.expression(&assign.right) };
                            let at = lower.out.len();
                            let right = lower.expression(&assign.right)?;
                            let before = if lower.out.len() > at { lower.kept(before, at) } else { before };
                            lower.operated(operator, before, right, assign.span)
                        })
                    }
                    other => self.refuse(other.span(), "only a variable or an element of an array can be given a value here", None),
                }
            }
            ast::Expr::Update(update) => {
                let operator = if update.op == ast::UpdateOp::PlusPlus { ast::BinaryOp::Add } else { ast::BinaryOp::Sub };
                // As what it is added to.
                let one = |before: &Value| if before.is_big() { Value::big(String::new(), Some((1, 1))) } else { Value::new("INT64_C(1)", Kind::Int(1, 1)) };
                match unwrapped(&update.arg) {
                    ast::Expr::Ident(name) => self.assign(name, update.span, |lower, before| {
                        let one = one(&before);
                        lower.operated(operator, before, one, update.span)
                    }),
                    ast::Expr::Member(member) => self.store(member, true, |lower, before| {
                        let one = one(&before);
                        lower.operated(operator, before, one, update.span)
                    }),
                    other => self.refuse(other.span(), "only a variable or an element of an array can be given a value here", None),
                }
            }
            ast::Expr::Call(call) => {
                let value = self.call(call, true)?;
                let _ = value;
                Ok(())
            }
            other => {
                self.expression(other)?;
                Ok(())
            }
        }
    }

    fn assign(&mut self, name: &ast::Ident, span: Span, value: impl FnOnce(&mut Self, Value) -> Result<Value>) -> Result<()> {
        let Some(local) = self.find(name)? else {
            return self.refuse(name.span, format!("{} is no variable of this function", name.sym), None);
        };
        if local.constant {
            return self.refuse(span, format!("{} is not given another value here", name.sym), None);
        }
        let of = match (local.of, local.kind) {
            (Some(Type::Array(_)), _) => return self.refuse(span, "an array has one name here", None),
            (Some(of), _) => of,
            _ => Type::F64,
        };
        let before = self.read(of, local.c.clone());
        let value = value(self, before)?;
        let code = self.converted(&value, of, span)?;
        let _ = writeln!(self.out, "{} = {code};", local.c);
        Ok(())
    }

    /// `array[index] = value`, where the value can be made of what is there.
    fn store(&mut self, member: &ast::MemberExpr, reads: bool, value: impl FnOnce(&mut Self, Value) -> Result<Value>) -> Result<()> {
        if let Some((register, whole)) = self.registered(member)? {
            // It is read only when what is written is made of that: reading can do something too.
            let before = if reads {
                let name = format!("t{}", self.number());
                let _ = writeln!(self.out, "const {} {name} = {register};", whole.c());
                self.read(Type::Whole(whole), name)
            } else {
                Value::new("0", Kind::Int(0, 0))
            };
            let value = value(self, before)?;
            let code = self.converted(&value, Type::Whole(whole), member.span)?;
            let _ = writeln!(self.out, "{register} = {code};");
            return Ok(());
        }
        if !member.prop.is_computed()
            && let Some(object) = self.objectish(&member.obj)?
        {
            let at = self.out.len();
            let (code, field) = self.field_of(&object, member)?;
            if let Type::Array(_) | Type::Object(_) = field.of {
                return self.refuse(member.span, "an object always has the same arrays and objects in it", Some("give that other values"));
            }
            let value = value(self, self.read(field.of, code.clone()))?;
            // What it is a field of was found before the value was made.
            let code = if self.out.len() > at { format!("{}->{}", self.kept(object, at).code, field.name) } else { code };
            let made = self.converted(&value, field.of, member.span)?;
            let _ = writeln!(self.out, "{code} = {made};");
            return Ok(());
        }
        let (array, element, index, known) = self.place(member)?;
        if let Element::Object(_) = element {
            return self.refuse(member.span, "a table always has the same objects", Some("give the object there other values"));
        }
        let before = Self::element(&array, element, &index, known);
        let at = self.out.len();
        let value = value(self, before)?;
        let index = if self.out.len() > at { self.kept(index, at) } else { index };
        let stored = self.stored(element, &value, member.span)?;
        if known {
            let _ = writeln!(self.out, "{}[{}] = {stored};", array.c, index.code);
        } else {
            let _ = writeln!(self.out, "{{ const uint64_t at = {}; if (at < {}_length) {}[at] = {stored}; }}", at_of(&index), array.c, array.c);
        }
        Ok(())
    }

    /// The C of `value` as an element of an array.
    fn stored(&mut self, element: Element, value: &Value, span: Span) -> Result<String> {
        let wide = element.whole().is_some_and(Whole::is_big);
        if !(if wide { value.is_big() } else { value.is_number() }) {
            let (message, help) = if wide { ("an element of this array is a bigint", "BigInt(...)") } else { ("an element of this array is a number", "Number(...)") };
            return self.refuse(span, message, value.is_big().then_some(help).or(value.is_number().then_some(help)));
        }
        Ok(match element {
            Element::F64 => value.float(),
            Element::F32 => format!("(float)({})", value.float()),
            // Its last 64 bits, as JavaScript keeps them there.
            Element::Whole(whole) if whole.is_big() => format!("({})({})", whole.c(), value.code),
            Element::Whole(whole) => format!("({})({})", whole.c(), value.word()),
            Element::Clamped => match value.kind {
                Kind::Int(known, same) if known == same => format!("(uint8_t)({})", known.clamp(0, 255)),
                _ => format!("v_clamped({})", value.float()),
            },
            Element::Object(_) => return self.refuse(span, "a table always has the same objects", None),
        })
    }

    /// The array that `expression` names.
    fn array_of(&mut self, expression: &ast::Expr) -> Result<Option<Local>> {
        Ok(match unwrapped(expression) {
            ast::Expr::Ident(name) => self.held(name)?,
            ast::Expr::Call(call) => {
                let c = format!("t{}", self.number());
                self.part_of(call, &c)?
            }
            ast::Expr::Member(inner) if !inner.prop.is_computed() => match self.field(inner)? {
                // By a name of its own, as others have.
                Some((code, Field { of: Type::Array(element), length, .. })) => {
                    let c = format!("{}_t{}", self.program.modules.len(), self.number());
                    let c = format!("a{c}");
                    self.program.sizes.insert(c.clone(), length);
                    let _ = writeln!(self.out, "{} *const {c} = {code};\nconst size_t {c}_length = {length};", element.c());
                    Some(Self::local(c, Type::Array(element), true))
                }
                _ => None,
            },
            _ => None,
        })
    }

    /// The array and the index of `array[index]`, and whether it is known to have that.
    fn place(&mut self, member: &ast::MemberExpr) -> Result<(Local, Element, Value, bool)> {
        if let ast::MemberProp::Computed(computed) = &member.prop
            && let Some(one) = self.within.iter().find(|one| one.place.eq_ignore_span(&computed.expr) && one.array.eq_ignore_span(&member.obj))
            && let Kind::Array(element) = one.local.kind
        {
            let (local, index) = (one.local.clone(), Value::new(one.line.any.clone(), Kind::Int(0, LONGEST)));
            // Another can have its name in a block.
            if !matches!(&*member.obj, ast::Expr::Ident(name) if self.held(name)?.is_none_or(|held| held.c != local.c)) {
                return Ok((local, element, index, true));
            }
        }
        let array = self.array_of(&member.obj)?;
        let Some((array, Kind::Array(element))) = array.map(|array| (array.clone(), array.kind)) else {
            return self.refuse(member.obj.span(), "this is no typed array, nor an object of a class of this program", None);
        };
        let ast::MemberProp::Computed(computed) = &member.prop else {
            return self.refuse(member.prop.span(), "a typed array has only its elements and its length here", None);
        };
        let index = self.expression(&computed.expr)?;
        if !index.is_number() {
            return self.refuse(computed.span, "an index is a number", None);
        }
        let counter = match &*computed.expr {
            ast::Expr::Ident(name) => self.find(name)?,
            _ => None,
        };
        let size = self.program.sizes.get(&array.c).copied();
        let inside = matches!((index.kind, size), (Kind::Int(low, high), Some(size)) if low >= 0 && high < size);
        let known = inside || counter.is_some_and(|counter| counter.below.contains(&array.c));
        Ok((array, element, index, known))
    }

    fn element(array: &Local, element: Element, index: &Value, known: bool) -> Value {
        let c = &array.c;
        if let Element::Object(of) = element {
            // JavaScript would throw for what is not there, and here the program stops.
            let at = if known { index.code.clone() } else { format!("v_there({}, {c}_length)", at_of(index)) };
            return Value::new(format!("(&{c}[{at}])"), Kind::Object(of));
        }
        if known {
            let code = format!("{c}[{}]", index.code);
            return match element.whole() {
                Some(whole) => Value::new(format!("({}){code}", if whole.is_big() { "uint64_t" } else { "int64_t" }), whole.kind()),
                None => Value { single: element == Element::F32, ..Value::new(format!("(double){code}"), Kind::F64) },
            };
        }
        let at = at_of(index);
        if let Some(whole) = element.whole().filter(|whole| whole.is_big()) {
            // What is not there is undefined, with which JavaScript throws for a bigint: here the program stops.
            return Value::new(format!("(uint64_t){c}[v_there({at}, {c}_length)]"), whole.kind());
        }
        // What is not there is undefined, which as a number is NaN, and as a whole one 0.
        let name = element.c();
        Value {
            code: format!("v_{name}_at({c}, {c}_length, {at})"),
            kind: Kind::F64,
            word: element.whole().map(|_| format!("v_{name}_word({c}, {c}_length, {at})")),
            single: element == Element::F32,
            whole: None,
            made: None,
        }
    }

    /// The C of whether `expression` is true.
    fn test(&mut self, expression: &ast::Expr) -> Result<String> {
        let value = self.expression(expression)?;
        self.truth(&value, expression.span())
    }

    fn truth(&mut self, value: &Value, span: Span) -> Result<String> {
        match value.kind {
            Kind::Bool => Ok(value.code.clone()),
            Kind::Int(..) => Ok(format!("({}) != 0", value.code)),
            Kind::F64 => Ok(format!("v_true({})", value.code)),
            Kind::Big(..) => {
                self.holds(value, span)?;
                Ok(format!("({}) != 0", value.code))
            }
            _ => self.refuse(span, "this is not true or false", None),
        }
    }

    fn expression(&mut self, expression: &ast::Expr) -> Result<Value> {
        match expression {
            ast::Expr::Paren(inner) => self.expression(&inner.expr),
            ast::Expr::TsAs(cast) => self.cast(&cast.expr, &cast.type_ann, cast.span),
            ast::Expr::TsSatisfies(cast) => self.cast(&cast.expr, &cast.type_ann, cast.span),
            ast::Expr::TsNonNull(inner) => self.expression(&inner.expr),
            ast::Expr::Lit(ast::Lit::Num(number)) => Ok(literal(number.value)),
            ast::Expr::Lit(ast::Lit::BigInt(number)) => match number.value.to_string().parse() {
                Ok(known) => Ok(Value::big(String::new(), Some((known, known)))),
                Err(_) => self.refuse(number.span, "this bigint is more than 64 bits hold", None),
            },
            ast::Expr::Lit(ast::Lit::Bool(known)) => Ok(Value::new(if known.value { "true" } else { "false" }, Kind::Bool)),
            ast::Expr::Lit(ast::Lit::Str(_)) | ast::Expr::Tpl(_) => self.refuse(expression.span(), "a string needs a runtime", None),
            ast::Expr::Ident(name) => self.name(name),
            ast::Expr::Unary(unary) => self.unary(unary),
            ast::Expr::Bin(binary) => self.binary(binary),
            ast::Expr::Cond(choice) => {
                let test = self.test(&choice.test)?;
                self.chosen(test, |lower| lower.expression(&choice.cons), |lower| lower.expression(&choice.alt), choice.span)
            }
            ast::Expr::Member(member) => {
                if let (ast::Expr::Member(inner), Some("length")) = (&*member.obj, member.prop.as_ident().map(|name| &*name.sym))
                    && let Some((_, Field { of: Type::Array(_), length, .. })) = self.field(inner)?
                {
                    return Ok(literal(length as f64));
                }
                if let (ast::Expr::Call(call), Some("length")) = (unwrapped(&member.obj), member.prop.as_ident().map(|name| &*name.sym))
                    && part_of(call).is_some()
                    && let Some(Local { c, kind: Kind::Array(_), .. }) = self.array_of(&member.obj)?
                {
                    return Ok(Value::new(format!("(int64_t){c}_length"), Kind::Int(0, LONGEST)));
                }
                if let (ast::Expr::Ident(object), Some(name)) = (&*member.obj, member.prop.as_ident()) {
                    if let Some(local) = self.held(object)? {
                        if let (Kind::Array(_), "length") = (local.kind, &*name.sym) {
                            if let Some(&size) = self.program.sizes.get(&local.c) {
                                return Ok(literal(size as f64));
                            }
                            return Ok(Value::new(format!("(int64_t){}_length", local.c), Kind::Int(0, LONGEST)));
                        }
                    } else if &*object.sym == "Math" {
                        let known = match &*name.sym {
                            "PI" => std::f64::consts::PI,
                            "E" => std::f64::consts::E,
                            "SQRT2" => std::f64::consts::SQRT_2,
                            "SQRT1_2" => std::f64::consts::FRAC_1_SQRT_2,
                            "LN2" => std::f64::consts::LN_2,
                            "LN10" => std::f64::consts::LN_10,
                            "LOG2E" => std::f64::consts::LOG2_E,
                            "LOG10E" => std::f64::consts::LOG10_E,
                            _ => return self.refuse(member.span, format!("Math.{} is not there yet without a runtime", name.sym), None),
                        };
                        return Ok(literal(known));
                    }
                }
                if self.outside {
                    return self.refuse(member.span, "what this is can change while the program runs, and a const outside functions cannot", Some("write its value here, or read it in a function"));
                }
                if let Some((register, whole)) = self.registered(member)? {
                    let name = format!("t{}", self.number());
                    let _ = writeln!(self.out, "const {} {name} = {register};", whole.c());
                    return Ok(self.read(Type::Whole(whole), name));
                }
                if !member.prop.is_computed()
                    && let Some((code, field)) = self.field(member)?
                {
                    return match field.of {
                        Type::Array(_) => self.refuse(member.span, "an array in an object is used by its elements here", None),
                        Type::Object(of) => Ok(Value::new(format!("(&{code})"), Kind::Object(of))),
                        of => Ok(self.read(of, code)),
                    };
                }
                let (array, element, index, known) = self.place(member)?;
                Ok(Self::element(&array, element, &index, known))
            }
            ast::Expr::Call(call) => self.call(call, false),
            ast::Expr::Assign(_) | ast::Expr::Update(_) => self.refuse(expression.span(), "a variable is given a value in a statement of its own here", None),
            ast::Expr::Arrow(_) | ast::Expr::Fn(_) => self.refuse(expression.span(), "a function in a function can outlive it, which needs a runtime", Some("put it beside this one")),
            ast::Expr::This(_) => Ok(self.objectish(expression)?.expect("it is refused where there is none")),
            ast::Expr::New(_) => self.refuse(expression.span(), "what is made has a name here", Some("const page = new Page()")),
            ast::Expr::Array(_) => self.refuse(expression.span(), "an array that grows needs a runtime", Some("say what it has: new Float64Array([1, 2, 3])")),
            ast::Expr::Object(_) | ast::Expr::Class(_) => self.refuse(expression.span(), "an object that is not of a class needs a runtime", Some("say its fields in a class")),
            ast::Expr::Await(_) | ast::Expr::Yield(_) => self.refuse(expression.span(), "waiting needs a runtime", None),
            _ => self.refuse(expression.span(), "this needs a runtime", None),
        }
    }

    /// `value as i32`: what TypeScript takes on trust is shown here to be so.
    fn cast(&mut self, expression: &ast::Expr, of: &ast::TsType, span: Span) -> Result<Value> {
        let value = self.expression(expression)?;
        if of.as_ts_type_ref().is_some_and(|name| name.type_name.as_ident().is_some_and(|name| &*name.sym == "const")) {
            return Ok(value);
        }
        let of = self.program.type_of(self.module, of)?;
        let code = self.converted(&value, of, span)?;
        // It can be known to be less than all that the type has.
        Ok(if of == Type::F64 || matches!(value.kind, Kind::Int(..)) { value } else { self.read(of, code) })
    }

    fn name(&mut self, name: &ast::Ident) -> Result<Value> {
        if let Some(local) = self.find(name)? {
            return Ok(match local.of {
                Some(of) => self.read(of, local.c),
                None => Value::new(local.c, local.kind),
            });
        }
        if let Some((module, original)) = self.program.named(self.module, &name.sym, 0) {
            if let Some(value) = self.program.modules[module].constants.get(&original) {
                return Ok(value.clone());
            }
            return self.refuse(name.span, "a function is called here, and nothing else", None);
        }
        match &*name.sym {
            "NaN" => Ok(Value::new("v_nan", Kind::F64)),
            "Infinity" => Ok(Value::new("v_infinity", Kind::F64)),
            "undefined" => self.refuse(name.span, "undefined needs a runtime", None),
            other => self.refuse(name.span, format!("{other} is not declared here, and there is no runtime that has it"), None),
        }
    }

    fn unary(&mut self, unary: &ast::UnaryExpr) -> Result<Value> {
        let value = self.expression(&unary.arg)?;
        match unary.op {
            ast::UnaryOp::Bang => Ok(Value::new(format!("!({})", self.truth(&value, unary.arg.span())?), Kind::Bool)),
            ast::UnaryOp::Minus if let Kind::Big(low, high) = value.kind => Ok(Value::big(format!("(UINT64_C(0) - ({}))", value.code), high.checked_neg().zip(low.checked_neg()))),
            ast::UnaryOp::Tilde if let Kind::Big(low, high) = value.kind => Ok(Value::big(format!("(~({}))", value.code), Some((!high, !low)))),
            _ if !value.is_number() => self.refuse(unary.arg.span(), "this is not a number", None),
            ast::UnaryOp::Plus => Ok(value),
            ast::UnaryOp::Minus => Ok(match value.kind {
                // Without 0, whose negative is -0.
                Kind::Int(low, high) if low > 0 || high < 0 => Value::new(format!("-({})", value.code), Kind::Int(-high, -low)),
                _ => Value { single: value.single, ..Value::new(format!("-({})", value.float()), Kind::F64) },
            }),
            ast::UnaryOp::Tilde => Ok(Value::new(format!("(int64_t)~({})", value.word()), I32)),
            _ => self.refuse(unary.span, "this needs a runtime", None),
        }
    }

    /// One of two values, of which only that is made.
    fn chosen(&mut self, test: String, yes: impl FnOnce(&mut Self) -> Result<Value>, no: impl FnOnce(&mut Self) -> Result<Value>, span: Span) -> Result<Value> {
        let (yes, before_yes) = self.apart(yes);
        let (no, before_no) = self.apart(no);
        let (yes, no) = (yes?, no?);
        let (kind, of, yes, no, single) = match (yes.kind, no.kind) {
            (Kind::Bool, Kind::Bool) => (Kind::Bool, "bool".to_owned(), yes.code, no.code, false),
            (Kind::Object(of), Kind::Object(other)) if of == other => (yes.kind, format!("{} *", of.c), yes.code, no.code, false),
            (Kind::Int(a, b), Kind::Int(c, d)) => (Kind::Int(a.min(c), b.max(d)), "int64_t".into(), yes.code, no.code, false),
            (Kind::Big(a, b), Kind::Big(c, d)) => (Kind::Big(a.min(c), b.max(d)), "uint64_t".into(), yes.code, no.code, false),
            _ if yes.is_number() && no.is_number() => (Kind::F64, "double".into(), yes.float(), no.float(), yes.single && no.single),
            _ => return self.refuse(span, "the two sides are of different types", None),
        };
        if before_yes.is_empty() && before_no.is_empty() {
            return Ok(Value { single, ..Value::new(format!("(({test}) ? ({yes}) : ({no}))"), kind) });
        }
        let name = format!("t{}", self.number());
        let _ = write!(self.out, "{of} {name};\nif ({test}) {{\n{before_yes}{name} = {yes};\n}} else {{\n{before_no}{name} = {no};\n}}\n");
        Ok(Value { single, ..Value::new(name, kind) })
    }

    fn binary(&mut self, binary: &ast::BinExpr) -> Result<Value> {
        let and = match binary.op {
            ast::BinaryOp::LogicalAnd => true,
            ast::BinaryOp::LogicalOr => false,
            _ => {
                let (left, right) = self.both(&binary.left, &binary.right)?;
                return self.operated(binary.op, left, right, binary.span);
            }
        };
        let left = self.expression(&binary.left)?;
        if left.kind != Kind::Bool {
            return self.refuse(binary.left.span(), "this is not true or false", Some("compare it: ... !== 0"));
        }
        let right = |lower: &mut Self| {
            let value = lower.expression(&binary.right)?;
            if value.kind == Kind::Bool { Ok(value) } else { lower.refuse(binary.right.span(), "this is not true or false", Some("compare it: ... !== 0")) }
        };
        if and {
            self.chosen(left.code, right, |_| Ok(Value::new("false", Kind::Bool)), binary.span)
        } else {
            self.chosen(left.code, |_| Ok(Value::new("true", Kind::Bool)), right, binary.span)
        }
    }

    fn operated(&mut self, op: ast::BinaryOp, left: Value, right: Value, span: Span) -> Result<Value> {
        use ast::BinaryOp as Op;
        if let (Kind::Bool, Kind::Bool, Op::EqEqEq | Op::EqEq | Op::NotEq | Op::NotEqEq) = (left.kind, right.kind, op) {
            let sign = if matches!(op, Op::EqEqEq | Op::EqEq) { "==" } else { "!=" };
            return Ok(Value::new(format!("(({}) {sign} ({}))", left.code, right.code), Kind::Bool));
        }
        if let (Kind::Object(of), Kind::Object(other), Op::EqEqEq | Op::EqEq | Op::NotEq | Op::NotEqEq) = (left.kind, right.kind, op)
            && of == other
        {
            let sign = if matches!(op, Op::EqEqEq | Op::EqEq) { "==" } else { "!=" };
            return Ok(Value::new(format!("(({}) {sign} ({}))", left.code, right.code), Kind::Bool));
        }
        if left.is_big() || right.is_big() {
            return self.big(op, &left, &right, span);
        }
        if !left.is_number() || !right.is_number() {
            return self.refuse(span, "this is not done with two numbers", None);
        }
        let compared = match op {
            Op::EqEqEq | Op::EqEq => Some("=="),
            Op::NotEqEq | Op::NotEq => Some("!="),
            Op::Lt => Some("<"),
            Op::LtEq => Some("<="),
            Op::Gt => Some(">"),
            Op::GtEq => Some(">="),
            _ => None,
        };
        if let Some(sign) = compared {
            let code = match (left.kind, right.kind) {
                (Kind::Int(..), Kind::Int(..)) => format!("(({}) {sign} ({}))", left.code, right.code),
                _ => format!("(({}) {sign} ({}))", left.float(), right.float()),
            };
            return Ok(Value::new(code, Kind::Bool));
        }
        let float = |sign: &str| Value::new(format!("(({}) {sign} ({}))", left.float(), right.float()), Kind::F64);
        // Exact when it is a number that all below are too, and not -0.
        let whole = |sign: &str, low: i128, high: i128| {
            let fits = low >= -i128::from(SAFE) && high <= i128::from(SAFE);
            fits.then(|| Value::new(format!("(({}) {sign} ({}))", left.code, right.code), Kind::Int(low as i64, high as i64)))
        };
        let wide = |kind: Kind| match kind {
            Kind::Int(low, high) => Some((i128::from(low), i128::from(high))),
            _ => None,
        };
        let ranges = wide(left.kind).zip(wide(right.kind));
        let words = |sign: &str| format!("(int64_t)(({}) {sign} ({}))", left.word(), right.word());
        let shift = || format!("(({}) & 31)", right.word());
        let missing = [&left, &right].into_iter().any(|one| one.kind == Kind::F64 && one.word.is_some());
        let made = match op {
            Op::Add => ranges.and_then(|((a, b), (c, d))| whole("+", a + c, b + d)).unwrap_or_else(|| float("+")),
            Op::Sub => ranges.and_then(|((a, b), (c, d))| whole("-", a - d, b - c)).unwrap_or_else(|| float("-")),
            Op::Mul => ranges
                // 0 times what is below it is -0.
                .filter(|((a, _), (c, _))| *a >= 0 && *c >= 0)
                .and_then(|((a, b), (c, d))| whole("*", a * c, b * d))
                .unwrap_or_else(|| float("*")),
            Op::Div => match ranges {
                // Of two below 2^53 the quotient is not rounded up to the next whole number.
                Some(((a, b), (c, d))) if a >= 0 && c > 0 => {
                    let whole = Value::new(format!("(({}) / ({}))", left.code, right.code), Kind::Int((a / d) as i64, (b / c) as i64));
                    Value { word: Some(whole.word()), whole: Some(Box::new(whole)), ..float("/") }
                }
                _ => float("/"),
            },
            Op::Mod => match ranges {
                Some(((a, b), (c, d))) if a >= 0 && c > 0 => Value::new(format!("(({}) % ({}))", left.code, right.code), Kind::Int(0, b.min(d - 1) as i64)),
                // By 0 it is NaN, which as a whole number is 0.
                Some(((a, _), (c, _))) if a >= 0 && c >= 0 => Value {
                    word: Some(format!("(int32_t)v_whole_rest({}, {})", left.code, right.code)),
                    ..Value::new(format!("v_mod({}, {})", left.float(), right.float()), Kind::F64)
                },
                _ => Value::new(format!("v_mod({}, {})", left.float(), right.float()), Kind::F64),
            },
            Op::BitAnd => {
                // Not more than what has no sign of the two.
                let most = [left.kind, right.kind].into_iter().filter_map(|kind| match kind {
                    Kind::Int(low, high) if low >= 0 && high <= i32::MAX.into() => Some(high),
                    _ => None,
                });
                let kind = most.min().map_or(I32, |most| Kind::Int(0, most));
                Value::new(words("&"), kind)
            }
            Op::BitOr => match (left.kind, right.kind) {
                (Kind::Int(low, high), Kind::Int(0, 0)) if low >= i32::MIN.into() && high <= i32::MAX.into() => left,
                (_, Kind::Int(0, 0)) => Value::new(format!("(int64_t)({})", left.word()), I32),
                _ => Value::new(words("|"), I32),
            },
            Op::BitXor => Value::new(words("^"), I32),
            Op::LShift => Value::new(format!("(int64_t)(int32_t)((uint32_t)({}) << {})", left.word(), shift()), I32),
            Op::RShift => {
                let kind = match (left.kind, right.kind) {
                    (Kind::Int(low, high), Kind::Int(by, same)) if by == same && (0..32).contains(&by) && low >= i32::MIN.into() && high <= i32::MAX.into() => {
                        Kind::Int(low >> by, high >> by)
                    }
                    _ => I32,
                };
                Value::new(format!("(int64_t)(({}) >> {})", left.word(), shift()), kind)
            }
            Op::ZeroFillRShift => Value::new(format!("(int64_t)((uint32_t)({}) >> {})", left.word(), shift()), Kind::Int(0, u32::MAX.into())),
            Op::Exp => Value::new(format!("v_pow({}, {})", left.float(), right.float()), Kind::F64),
            _ => return self.refuse(span, "this needs a runtime", None),
        };
        if made.kind == Kind::F64 && made.word.is_none() {
            let (message, help) = if missing {
                ("an element here may not be there, and is NaN then", "say what it is as a whole number: (values[i]! | 0), or show that it is there")
            } else {
                ("this can be a fraction, or more than is counted exactly", "make it of i32s and u32s, each made one again: (a + b) | 0")
            };
            self.program.fraction(self.module, span, message.into(), help);
        }
        Ok(made)
    }

    /// The type of 64 bits that holds the `bigint` `value`, which something is done with that is not only of its
    /// last bits.
    fn holds(&mut self, value: &Value, span: Span) -> Result<Whole> {
        match value.held_by() {
            Some(whole) => Ok(whole),
            None => self.refuse(span, "a bigint here may be more than 64 bits hold", Some("say how it is kept to them: BigInt.asUintN(64, ...) or BigInt.asIntN(64, ...)")),
        }
    }

    /// `left op right` of two `bigint`s.
    fn big(&mut self, op: ast::BinaryOp, left: &Value, right: &Value, span: Span) -> Result<Value> {
        use ast::BinaryOp as Op;
        let (Kind::Big(a, b), Kind::Big(c, d)) = (left.kind, right.kind) else {
            return self.refuse(span, "a bigint and a number are not mixed", Some("make one of them the other: BigInt(...) or Number(...)"));
        };
        let (l, r) = (&left.code, &right.code);
        // The least and the most of what the ends of both give, if all of that is known.
        let hull = |of: &dyn Fn(i128, i128) -> Option<i128>| -> Option<(i128, i128)> {
            let all = [of(a, c)?, of(a, d)?, of(b, c)?, of(b, d)?];
            Some((*all.iter().min()?, *all.iter().max()?))
        };
        let operated = |sign: &str, operation: &'static str, range: Option<(i128, i128)>| {
            let made = left.held_by().zip(right.held_by()).filter(|(one, other)| operation != "mul" || one == other);
            Value { made: made.map(|(one, other)| (operation, format!("({})({l})", one.c()), format!("({})({r})", other.c()))), ..Value::big(format!("(({l}) {sign} ({r}))"), range) }
        };
        // How many bits a number has, with its sign.
        let bits = |number: i128| 129 - if number < 0 { !number } else { number }.leading_zeros();
        let signed = [a, b, c, d].into_iter().map(bits).max().unwrap_or(128);
        let signed = (signed < 128).then(|| (-(1_i128 << (signed - 1)), (1_i128 << (signed - 1)) - 1));
        let point = a == b && c == d;
        Ok(match op {
            Op::Add => operated("+", "add", a.checked_add(c).zip(b.checked_add(d))),
            Op::Sub => operated("-", "sub", a.checked_sub(d).zip(b.checked_sub(c))),
            Op::Mul => operated("*", "mul", hull(&i128::checked_mul)),
            Op::BitAnd => {
                let most = [(a, b), (c, d)].into_iter().filter(|(low, _)| *low >= 0).map(|(_, high)| high).min();
                let range = if point { Some((a & c, a & c)) } else { most.map(|most| (0, most)).or(signed) };
                Value::big(format!("(({l}) & ({r}))"), range)
            }
            Op::BitOr | Op::BitXor => {
                let (sign, known) = if op == Op::BitOr { ("|", a | c) } else { ("^", a ^ c) };
                let range = if point {
                    Some((known, known))
                } else if a >= 0 && c >= 0 {
                    signed.map(|(_, most)| (0, most))
                } else {
                    signed
                };
                Value::big(format!("(({l}) {sign} ({r}))"), range)
            }
            Op::LShift | Op::RShift => {
                if self.holds(right, span)? != Whole::U64 {
                    return self.refuse(span, "a shift by less than 0 goes the other way: this one may be", Some("say that it is not: shift by a u64"));
                }
                if op == Op::LShift {
                    let range = hull(&|number, by| if number == 0 { Some(0) } else { u32::try_from(by).ok().filter(|by| *by < 126).and_then(|by| number.checked_mul(1 << by)) });
                    return Ok(Value::big(format!("v_big_left({l}, {r})"), range));
                }
                let name = if self.holds(left, span)? == Whole::U64 { "v_big_right" } else { "v_big_right_signed" };
                Value::big(format!("{name}({l}, {r})"), hull(&|number, by| Some(number >> by.min(127))))
            }
            Op::Div | Op::Mod => {
                let signed = match (self.holds(left, span)?, self.holds(right, span)?) {
                    (Whole::U64, Whole::U64) => "",
                    _ if b <= i64::MAX.into() && d <= i64::MAX.into() => "_signed",
                    _ => return self.refuse(span, "one of these may be below 0, and the other more than an i64", Some("make both of one type: BigInt.asIntN(64, ...)")),
                };
                let most = a.abs().max(b.abs());
                if op == Op::Mod {
                    let most = most.min(c.abs().max(d.abs()) - 1).max(0);
                    return Ok(Value::big(format!("v_big_rest{signed}({l}, {r})"), Some((if a < 0 { -most } else { 0 }, if b > 0 { most } else { 0 }))).unless_fixed(&format!("v_big_rest{signed}({l}, {r})"), c > 0 || d < 0));
                }
                // 0 is none to divide by: the program stops then.
                let range = if c > 0 { (if a < 0 { a / c } else { a / d }, if b < 0 { b / d } else { b / c }) } else if d < 0 { (-(most / -d), most / -d) } else if a >= 0 && c >= 0 { (0, b) } else { (-most, most) };
                let code = format!("v_big_over{signed}({l}, {r})");
                Value::big(code.clone(), Some(range)).unless_fixed(&code, c > 0 || d < 0)
            }
            Op::Exp if point => match u32::try_from(c).ok().and_then(|by| a.checked_pow(by)) {
                Some(known) => Value::big(String::new(), Some((known, known))),
                None => return self.refuse(span, "this bigint is more than 64 bits hold, or none", None),
            },
            Op::Exp => return self.refuse(span, "** of bigints that are not written here is not there without a runtime", Some("multiply")),
            Op::ZeroFillRShift => return self.refuse(span, "bigints have no >>>", Some("use >> of a u64")),
            Op::EqEqEq | Op::EqEq | Op::NotEqEq | Op::NotEq | Op::Lt | Op::LtEq | Op::Gt | Op::GtEq => {
                let sign = match op {
                    Op::EqEqEq | Op::EqEq => "==",
                    Op::NotEqEq | Op::NotEq => "!=",
                    Op::Lt => "<",
                    Op::LtEq => "<=",
                    Op::Gt => ">",
                    _ => ">=",
                };
                let code = match (self.holds(left, span)?, self.holds(right, span)?) {
                    (Whole::U64, Whole::U64) => format!("(({l}) {sign} ({r}))"),
                    _ if b <= i64::MAX.into() && d <= i64::MAX.into() => format!("((int64_t)({l}) {sign} (int64_t)({r}))"),
                    (one, other) => format!("(v_big_compared({l}, {}, {r}, {}) {sign} 0)", one == Whole::I64, other == Whole::I64),
                };
                Value::new(code, Kind::Bool)
            }
            _ => return self.refuse(span, "this needs a runtime", None),
        })
    }

    /// `BigInt(value)`, `Number(value)`.
    fn made_of(&mut self, name: &str, call: &ast::CallExpr) -> Result<Value> {
        let [value] = &*self.arguments(&call.args)? else { return self.refuse(call.span, format!("{name} is given one value here"), None) };
        match (name, value.kind) {
            ("BigInt", Kind::Big(..)) | ("Number", Kind::Int(..) | Kind::F64) => Ok(value.clone()),
            ("BigInt", Kind::Int(low, high)) => Ok(Value::big(format!("(uint64_t)({})", value.code), Some((low.into(), high.into())))),
            ("BigInt", Kind::F64) => self.refuse(call.span, "this number may be a fraction, of which there is no bigint", Some("say how it is a whole number: BigInt((...) >>> 0)")),
            ("Number", Kind::Big(low, high)) => {
                let whole = self.holds(value, call.span)?;
                if low >= -i128::from(SAFE) && high <= i128::from(SAFE) {
                    return Ok(Value::new(format!("(int64_t)({})", value.code), Kind::Int(low as i64, high as i64)));
                }
                self.program.fraction(self.module, call.span, "this can be more than is counted exactly".into(), "keep it a bigint, or take its last bits: Number(... & 0xffffffffn)");
                Ok(Value::new(format!("(double)({})({})", whole.c(), value.code), Kind::F64))
            }
            _ => self.refuse(call.span, format!("{name} of this needs a runtime"), None),
        }
    }

    /// `BigInt.asUintN(64, value)`, `BigInt.asIntN(64, value)`.
    fn last_bits(&mut self, name: &str, call: &ast::CallExpr) -> Result<Value> {
        let values = self.arguments(&call.args)?;
        let (Some(Kind::Int(bits, same)), Some(Kind::Big(low, high)), 2) = (values.first().map(|bits| bits.kind), values.get(1).map(|value| value.kind), values.len()) else {
            return self.refuse(call.span, format!("BigInt.{name} is given how many bits, and a bigint"), Some("for example BigInt.asUintN(64, a * b)"));
        };
        if bits != same || !(1..=64).contains(&bits) {
            return self.refuse(call.args[0].expr.span(), "how many bits is a number from 1 to 64 that is written here", None);
        }
        let value = &values[1];
        let (least, most) = match name {
            "asUintN" => (0, (1_i128 << bits) - 1),
            "asIntN" => (-(1_i128 << (bits - 1)), (1_i128 << (bits - 1)) - 1),
            _ => return self.refuse(call.span, format!("BigInt.{name} needs a runtime"), None),
        };
        if low >= least && high <= most {
            return Ok(value.clone());
        }
        let (code, left) = (&value.code, 64 - bits);
        let code = match name {
            _ if bits == 64 => code.clone(),
            "asUintN" => format!("(({code}) & UINT64_C({most:#x}))"),
            _ => format!("(uint64_t)((int64_t)(({code}) << {left}) >> {left})"),
        };
        Ok(Value::new(code, Kind::Big(least, most)))
    }

    /// Values in their order, each kept when a later one does something.
    fn arguments(&mut self, arguments: &[ast::ExprOrSpread]) -> Result<Vec<Value>> {
        self.each(arguments, |lower, _, argument| lower.expression(argument))
    }

    /// What is given to a function that says which of them it `writes` to: it can be made there, without a name.
    fn passed(&mut self, argument: &ast::Expr, writes: bool) -> Result<Value> {
        let c = format!("t{}", self.number());
        // An object is one that the function can change.
        let fixed = !writes
            && match unwrapped(argument) {
                ast::Expr::New(new) => self.class_of(new).is_none(),
                ast::Expr::Call(call) => self.native_name(call) == Some("bytes"),
                _ => false,
            };
        let around = std::mem::replace(&mut self.fixed, fixed);
        let made = self.made_here(unwrapped(argument), &c);
        self.fixed = around;
        match made? {
            Some(local) => Ok(Value::new(local.c, local.kind)),
            None => self.expression(argument),
        }
    }

    /// The values of `arguments`, of which the first is made first, by `value`.
    fn each(&mut self, arguments: &[ast::ExprOrSpread], value: impl Fn(&mut Self, usize, &ast::Expr) -> Result<Value>) -> Result<Vec<Value>> {
        let mut values: Vec<(Value, usize)> = Vec::with_capacity(arguments.len());
        for (at, argument) in arguments.iter().enumerate() {
            if let Some(spread) = argument.spread {
                return self.refuse(spread, "arguments of a number that is not known need a runtime", None);
            }
            let before = self.out.len();
            let value = value(self, at, &argument.expr)?;
            if self.out.len() > before {
                let mut at = before;
                for (earlier, _) in &mut values {
                    let length = self.out.len();
                    let kept = self.kept(std::mem::replace(earlier, Value::new("", Kind::Void)), at);
                    at += self.out.len() - length;
                    *earlier = kept;
                }
            }
            values.push((value, before));
        }
        Ok(values.into_iter().map(|(value, _)| value).collect())
    }

    fn call(&mut self, call: &ast::CallExpr, unused: bool) -> Result<Value> {
        let callee = match &call.callee {
            ast::Callee::Expr(callee) => &**callee,
            other => return self.refuse(other.span(), "this needs a runtime", None),
        };
        if let ast::Expr::Member(member) = callee {
            if let (ast::Expr::Ident(object), Some(name)) = (&*member.obj, member.prop.as_ident()) {
                if &*object.sym == "Math" && self.find(object)?.is_none() {
                    return self.math(&name.sym, call);
                }
                if &*object.sym == "BigInt" && self.find(object)?.is_none() {
                    return self.last_bits(&name.sym, call);
                }
                if self.held(object)?.is_none() {
                    return self.refuse(call.span, format!("{}.{} needs a runtime", object.sym, name.sym), None);
                }
            }
            let Some(object) = self.objectish(&member.obj)? else {
                return self.refuse(call.span, "a method here is one of a class of this program", None);
            };
            let (Kind::Object(of), Some(name)) = (object.kind, member.prop.as_ident()) else {
                return self.refuse(call.span, "a method is called by its name here", None);
            };
            let Some(&method) = self.program.classes[of.class].methods.get(&*name.sym).filter(|_| &*name.sym != "constructor") else {
                return self.refuse(name.span, format!("{} has no method {}", of.c, name.sym), None);
            };
            let at = self.out.len();
            let given = self.given(method, 1, &call.args, &name.sym, call.span)?;
            let object = if self.out.len() > at { self.kept(object, at) } else { object };
            return Ok(self.called(method, std::iter::once(object.code).chain(given).collect(), unused));
        }
        let ast::Expr::Ident(name) = callee else { return self.refuse(callee.span(), "a function is called by its name here", None) };
        if self.find(name)?.is_some() {
            return self.refuse(name.span, format!("{} is no function", name.sym), None);
        }
        match self.native_name(call) {
            Some("register") => return self.register(call),
            Some("bytes") => return self.refuse(call.span, "an array has a name here", Some("const text = bytes('...')")),
            Some("objects") => return self.refuse(call.span, "an array has a name here", Some("const pages = objects(Page, 256)")),
            Some("shared") => return self.refuse(call.span, "what is shared has a name", Some("const ticks = shared<u32>(0)")),
            _ => {}
        }
        let found = self.program.named(self.module, &name.sym, 0);
        let function = found.and_then(|(module, name)| self.program.modules[module].functions.get(&name).copied());
        let Some(function) = function else {
            if let "BigInt" | "Number" = &*name.sym {
                return self.made_of(&name.sym, call);
            }
            return self.refuse(name.span, format!("{} is no function of this program, and there is no runtime that has it", name.sym), None);
        };
        let given = self.given(function, 0, &call.args, &name.sym, call.span)?;
        Ok(self.called(function, given, unused))
    }

    /// The arguments in C of a call of `function`, whose first `own` parameters are not among them.
    fn given(&mut self, function: usize, own: usize, arguments: &[ast::ExprOrSpread], name: &str, span: Span) -> Result<Vec<String>> {
        let types: Vec<Type> = self.program.functions[function].parameters[own..].iter().map(|(_, of, _)| *of).collect();
        if types.len() != arguments.len() {
            return self.refuse(span, format!("{name} takes {} arguments, and is given {}", types.len(), arguments.len()), None);
        }
        let writes = self.program.functions[function].writes.clone();
        let values = self.each(arguments, |lower, at, argument| lower.passed(argument, writes.contains(&(at + own))))?;
        let mut given = Vec::with_capacity(values.len());
        for ((value, of), argument) in values.iter().zip(types).zip(arguments) {
            given.push(match (of, value.kind) {
                (Type::Array(wanted), Kind::Array(has)) if wanted == has => format!("{0}, {0}_length", value.code),
                _ => self.converted(value, of, argument.expr.span())?,
            });
        }
        Ok(given)
    }

    /// Calls `function`: its value, kept in a variable.
    fn called(&mut self, function: usize, given: Vec<String>, unused: bool) -> Value {
        let of = &self.program.functions[function];
        let (made, result) = (format!("{}({})", of.c, given.join(", ")), of.result);
        if result == Type::Void || unused {
            let _ = writeln!(self.out, "{made};");
            return Value::new("", Kind::Void);
        }
        let kept = format!("t{}", self.number());
        let _ = writeln!(self.out, "const {} {kept} = {made};", result.c());
        self.read(result, kept)
    }

    fn math(&mut self, name: &str, call: &ast::CallExpr) -> Result<Value> {
        let values = self.arguments(&call.args)?;
        if let Some(at) = values.iter().position(|value| !value.is_number()) {
            return self.refuse(call.args[at].expr.span(), "this is not a number", None);
        }
        let float = |name: &str, value: &Value| Value { single: value.single, ..Value::new(format!("{name}({})", value.float()), Kind::F64) };
        let made = match (name, &*values) {
            ("sqrt", [value]) => Value::new(format!("__builtin_sqrt({})", value.float()), Kind::F64),
            ("abs", [value]) => match value.kind {
                Kind::Int(low, high) => Value::new(format!("v_whole_abs({})", value.code), Kind::Int(if low > 0 { low } else if high < 0 { -high } else { 0 }, high.max(-low))),
                _ => float("__builtin_fabs", value),
            },
            ("floor" | "ceil" | "trunc" | "round", [value]) => match (value.kind, name) {
                (Kind::Int(..), _) => value.clone(),
                // Not below 0, where the two are the same.
                (_, "floor" | "trunc") if value.whole.is_some() => value.whole.as_deref().expect("it is there").clone(),
                (_, "round") => float("v_round", value),
                _ => float(&format!("v_{name}"), value),
            },
            ("fround", [value]) => Value { single: true, ..Value::new(format!("(double)(float)({})", value.float()), Kind::F64) },
            ("imul", [left, right]) => Value::new(format!("(int64_t)(int32_t)((uint32_t)({}) * (uint32_t)({}))", left.word(), right.word()), I32),
            ("clz32", [value]) => Value::new(format!("v_zeros({})", value.word()), Kind::Int(0, 32)),
            ("min" | "max", [first, rest @ ..]) if !rest.is_empty() => rest.iter().fold(first.clone(), |left, right| match (left.kind, right.kind) {
                (Kind::Int(a, b), Kind::Int(c, d)) => {
                    let kind = if name == "min" { Kind::Int(a.min(c), b.min(d)) } else { Kind::Int(a.max(c), b.max(d)) };
                    Value::new(format!("v_whole_{name}({}, {})", left.code, right.code), kind)
                }
                _ => Value { single: left.single && right.single, ..Value::new(format!("v_{name}({}, {})", left.float(), right.float()), Kind::F64) },
            }),
            ("sign", [Value { kind: Kind::Int(low, high), code, .. }]) => Value::new(format!("v_whole_sign({code})"), Kind::Int((*low).clamp(-1, 1), (*high).clamp(-1, 1))),
            ("f16round", [value]) => float("v_half", value),
            (name, [value]) if ONE_NUMBER.contains(&name) => Value::new(format!("v_{name}({})", value.float()), Kind::F64),
            ("atan2" | "pow", [left, right]) => Value::new(format!("v_{name}({}, {})", left.float(), right.float()), Kind::F64),
            ("hypot", [_, ..]) => {
                let given: Vec<String> = values.iter().map(Value::float).collect();
                Value::new(format!("v_hypot((const double[]){{ {} }}, {})", given.join(", "), given.len()), Kind::F64)
            }
            _ => return self.refuse(call.span, format!("Math.{name} is not there without a runtime, or not with {} arguments", values.len()), None),
        };
        if made.kind == Kind::F64 {
            self.program.fraction(self.module, call.span, format!("Math.{name} gives a number that can be a fraction"), "make it of whole numbers, with + - * / and | 0");
        }
        Ok(made)
    }
}

const I32: Kind = Kind::Int(i32::MIN as i64, i32::MAX as i64);

/// The functions of `Math` that [MATHS] has by their names, of one number.
const ONE_NUMBER: &[&str] = &[
    "sin", "cos", "tan", "asin", "acos", "atan", "sinh", "cosh", "tanh", "asinh", "acosh", "atanh", "exp", "expm1", "log", "log1p", "log2",
    "log10", "cbrt", "sign",
];

fn literal(number: f64) -> Value {
    if number.fract() == 0.0 && number.abs() <= SAFE as f64 && !(number == 0.0 && number.is_sign_negative()) {
        let whole = number as i64;
        return Value::new(format!("INT64_C({whole})"), Kind::Int(whole, whole));
    }
    if number.is_infinite() {
        return Value::new("v_infinity", Kind::F64);
    }
    // The fewest digits that are this number again.
    Value { single: f64::from(number as f32) == number, ..Value::new(format!("{number:e}"), Kind::F64) }
}

/// An index in C: what is none is one that no array has.
fn at_of(index: &Value) -> String {
    match index.kind {
        Kind::Int(..) => format!("(uint64_t)({})", index.code),
        _ => format!("v_index({})", index.code),
    }
}

/// What the C of every program begins with. Without an operating system under it there is no library of C:
/// what the compiler itself may call is here then, and what it has an instruction for it is asked for.
const HEAD: &str = r#"#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#if defined(__GNUC__) || defined(__clang__)
#define V_EXPORT __attribute__((visibility("default")))
#define V_INLINE static inline __attribute__((always_inline, unused))
#pragma GCC diagnostic ignored "-Wunused-function"
#pragma GCC diagnostic ignored "-Wunused-variable"
#pragma GCC diagnostic ignored "-Wunused-const-variable"
#pragma GCC diagnostic ignored "-Wunused-parameter"
#pragma GCC diagnostic ignored "-Wimplicit-fallthrough"
#if defined(__clang__)
#pragma GCC diagnostic ignored "-Wparentheses-equality"
#endif
#else
#define V_EXPORT
#define V_INLINE static inline
#endif
"#;

const ALONE: &str = r#"
#if !__STDC_HOSTED__
#define V_WEAK __attribute__((weak, used))
V_WEAK void *memcpy(void *to, const void *from, size_t size) {
  volatile unsigned char *a = to; const unsigned char *b = from;
  while (size--) *a++ = *b++;
  return to;
}
V_WEAK void *memmove(void *to, const void *from, size_t size) {
  volatile unsigned char *a = to; const unsigned char *b = from;
  if ((uintptr_t)a <= (uintptr_t)b) while (size--) *a++ = *b++;
  else while (size--) a[size] = b[size];
  return to;
}
V_WEAK void *memset(void *to, int value, size_t size) {
  volatile unsigned char *a = to;
  while (size--) *a++ = (unsigned char)value;
  return to;
}
#endif
"#;

/// What a program's C can use, each by its name and after those it uses: only what it does use is in it, so
/// that one without fractions has no instruction for them.
const HELPERS: &[(&str, &str)] = &[
    ("v_nan", "#define v_nan __builtin_nan(\"\")\n"),
    ("v_infinity", "#define v_infinity __builtin_inf()\n"),
    ("v_word_slow", r#"/* JavaScript's ToInt32. */
static int32_t v_word_slow(double value) {
  union { double number; uint64_t bits; } as = { value };
  int by = (int)((as.bits >> 52) & 0x7ff) - 1075;
  if (by > 31) return 0;
  uint64_t digits = (as.bits & ((UINT64_C(1) << 52) - 1)) | UINT64_C(1) << 52;
  uint32_t word = by >= 0 ? (uint32_t)(digits << by) : by > -53 ? (uint32_t)(digits >> -by) : 0;
  return (int32_t)(as.bits >> 63 ? 0u - word : word);
}
"#),
    ("v_word", r#"V_INLINE int32_t v_word(double value) {
  return value > -2147483649.0 && value < 2147483648.0 ? (int32_t)value : v_word_slow(value);
}
"#),
    ("v_index", r#"V_INLINE uint64_t v_index(double value) {
  return value >= 0 && value < 9007199254740992.0 && (double)(uint64_t)value == value ? (uint64_t)value : UINT64_MAX;
}
"#),
    ("v_there", "V_INLINE uint64_t v_there(uint64_t at, size_t length) { if (at >= length) __builtin_trap(); return at; }\n"),
    ("v_sure_add", "/* Of bigints: what the type does not hold stops the program. */\n#define v_sure_add(a, b, type) __extension__({ type v_made; if (__builtin_add_overflow(a, b, &v_made)) __builtin_trap(); v_made; })\n"),
    ("v_sure_sub", "#define v_sure_sub(a, b, type) __extension__({ type v_made; if (__builtin_sub_overflow(a, b, &v_made)) __builtin_trap(); v_made; })\n"),
    ("v_sure_mul", "#define v_sure_mul(a, b, type) __extension__({ type v_made; if (__builtin_mul_overflow(a, b, &v_made)) __builtin_trap(); v_made; })\n"),
    ("v_big_left", "V_INLINE uint64_t v_big_left(uint64_t a, uint64_t by) { return by < 64 ? a << by : 0; }\n"),
    ("v_big_right", "V_INLINE uint64_t v_big_right(uint64_t a, uint64_t by) { return by < 64 ? a >> by : 0; }\n"),
    ("v_big_right_signed", "V_INLINE uint64_t v_big_right_signed(uint64_t a, uint64_t by) { return (uint64_t)((int64_t)a >> (by < 64 ? by : 63)); }\n"),
    ("v_big_over", "V_INLINE uint64_t v_big_over(uint64_t a, uint64_t b) { if (!b) __builtin_trap(); return a / b; }\n"),
    ("v_big_over_signed", "V_INLINE uint64_t v_big_over_signed(uint64_t a, uint64_t b) { if (!b) __builtin_trap(); return b == UINT64_MAX ? 0 - a : (uint64_t)((int64_t)a / (int64_t)b); }\n"),
    ("v_big_rest", "V_INLINE uint64_t v_big_rest(uint64_t a, uint64_t b) { if (!b) __builtin_trap(); return a % b; }\n"),
    ("v_big_rest_signed", "V_INLINE uint64_t v_big_rest_signed(uint64_t a, uint64_t b) { if (!b) __builtin_trap(); return b == UINT64_MAX ? 0 : (uint64_t)((int64_t)a % (int64_t)b); }\n"),
    ("v_big_compared", r#"/* Two of which one may be below 0, and the other more than an int64_t. */
V_INLINE int v_big_compared(uint64_t a, bool a_signed, uint64_t b, bool b_signed) {
  bool a_below = a_signed && (int64_t)a < 0, b_below = b_signed && (int64_t)b < 0;
  return a_below != b_below ? (a_below ? -1 : 1) : a < b ? -1 : a > b;
}
"#),
    ("v_whole_part", "/* 0 for what is no whole number that is counted exactly, or so large. */\nV_INLINE int64_t v_whole_part(double value) { return value > -9007199254740992.0 && value < 9007199254740992.0 ? (int64_t)value : 0; }\n"),
    ("v_counted", "/* Whether all below it are exact as doubles. */\nV_INLINE bool v_counted(int64_t value) { return value > -INT64_C(9007199254740992) && value < INT64_C(9007199254740992); }\n"),
    ("v_sum", "V_INLINE bool v_sum(int64_t a, int64_t b, int64_t *made) { return !__builtin_add_overflow(a, b, made) && v_counted(*made); }\n"),
    ("v_difference", "V_INLINE bool v_difference(int64_t a, int64_t b, int64_t *made) { return !__builtin_sub_overflow(a, b, made) && v_counted(*made); }\n"),
    ("v_product", "V_INLINE bool v_product(int64_t a, int64_t b, int64_t *made) { return !__builtin_mul_overflow(a, b, made) && v_counted(*made); }\n"),
    ("v_true", "V_INLINE bool v_true(double value) { return value != 0 && value == value; }\n"),
    // To a whole number: with the library of C by its own, which is an instruction where there is one.
    ("v_trunc", r#"V_INLINE double v_trunc(double value) {
#if __STDC_HOSTED__ || defined(__aarch64__) || defined(__SSE4_1__)
  return __builtin_trunc(value);
#else
  if (!(__builtin_fabs(value) < 4503599627370496.0)) return value;
  return __builtin_copysign((double)(int64_t)value, value);
#endif
}
"#),
    ("v_floor", r#"V_INLINE double v_floor(double value) {
#if __STDC_HOSTED__ || defined(__aarch64__) || defined(__SSE4_1__)
  return __builtin_floor(value);
#else
  double whole = v_trunc(value);
  return whole > value ? whole - 1 : whole;
#endif
}
"#),
    ("v_ceil", r#"V_INLINE double v_ceil(double value) {
#if __STDC_HOSTED__ || defined(__aarch64__) || defined(__SSE4_1__)
  return __builtin_ceil(value);
#else
  double whole = v_trunc(value);
  return __builtin_copysign(whole < value ? whole + 1 : whole, value);
#endif
}
"#),
    // The first whole number that is not below it, and the first above it.
    ("v_end", "V_INLINE int64_t v_end(double last) { return last > 0 ? last < 9007199254740992.0 ? (int64_t)v_ceil(last) : INT64_C(9007199254740992) : 0; }\n"),
    ("v_end_with", "V_INLINE int64_t v_end_with(double last) { return last >= 0 ? last < 9007199254740992.0 ? (int64_t)v_floor(last) + 1 : INT64_C(9007199254740992) : 0; }\n"),
    ("v_rest", r#"/* The remainder of two that are not both whole: exact, as fmod is. */
static double v_rest(double a, double b) {
#if __STDC_HOSTED__
  return __builtin_fmod(a, b);
#else
  double left = __builtin_fabs(a), by = __builtin_fabs(b);
  if (!(left < v_infinity) || !(by > 0)) return v_nan;
  while (left >= by) {
    double part = by;
    while (part <= left / 2) part *= 2;
    left -= part;
  }
  return __builtin_copysign(left, a);
#endif
}
"#),
    ("v_mod", r#"/* Most numbers are whole, for which a division of integers is many times quicker. */
V_INLINE double v_mod(double a, double b) {
  const double left = __builtin_fabs(a), by = __builtin_fabs(b);
  if (left < 9007199254740992.0 && by > 0 && by < 9007199254740992.0 && (double)(int64_t)left == left && (double)(int64_t)by == by)
    return __builtin_copysign((double)((int64_t)left % (int64_t)by), a);
  return v_rest(a, b);
}
"#),
    ("v_min", "V_INLINE double v_min(double a, double b) { return a < b ? a : b < a ? b : a == b ? (__builtin_signbit(a) ? a : b) : v_nan; }\n"),
    ("v_max", "V_INLINE double v_max(double a, double b) { return a > b ? a : b > a ? b : a == b ? (__builtin_signbit(a) ? b : a) : v_nan; }\n"),
    ("v_whole_end", "/* Where a part of an array begins or ends: below 0 it is counted from the end. */\nV_INLINE size_t v_whole_end(int64_t at, size_t length) {\n  if (at < 0) at = at + (int64_t)length > 0 ? at + (int64_t)length : 0;\n  return (uint64_t)at < length ? (size_t)at : length;\n}\n"),
    ("v_part_end", "V_INLINE size_t v_part_end(double at, size_t length) {\n  at = at == at ? v_trunc(at) : 0;\n  if (at < 0) at = at + (double)length > 0 ? at + (double)length : 0;\n  return at < (double)length ? (size_t)at : length;\n}\n"),
    ("v_whole_min", "V_INLINE int64_t v_whole_min(int64_t a, int64_t b) { return a < b ? a : b; }\n"),
    ("v_whole_max", "V_INLINE int64_t v_whole_max(int64_t a, int64_t b) { return a > b ? a : b; }\n"),
    ("v_whole_rest", "V_INLINE int64_t v_whole_rest(int64_t a, int64_t b) { return b ? a % b : 0; }\n"),
    ("v_whole_sign", "V_INLINE int64_t v_whole_sign(int64_t a) { return (a > 0) - (a < 0); }\n"),
    ("v_whole_abs", "V_INLINE int64_t v_whole_abs(int64_t a) { return a < 0 ? -a : a; }\n"),
    ("v_round", r#"V_INLINE double v_round(double value) {
  double whole = v_floor(value);
  return __builtin_copysign(value - whole >= 0.5 ? whole + 1 : whole, value);
}
"#),
    ("v_zeros", "V_INLINE int64_t v_zeros(int32_t value) { return value ? __builtin_clz((uint32_t)value) : 32; }\n"),
    ("v_clamped", r#"V_INLINE uint8_t v_clamped(double value) {
  if (!(value > 0)) return 0;
  if (value >= 255) return 255;
  double whole = v_floor(value), over = value - whole;
  return (uint8_t)(over > 0.5 || (over == 0.5 && ((int)whole & 1)) ? whole + 1 : whole);
}
"#),
];

/// More of them, which are long: each after a line `//: name`, and before them who wrote the first of them.
const MATHS: &str = include_str!("bare/math.c");

/// The helpers that `code` uses, and those that these use.
fn helpers(code: &str) -> String {
    let mut maths = MATHS.split("//: ");
    let from = maths.next().unwrap_or_default();
    let all: Vec<(&str, &str)> = HELPERS.iter().copied().chain(maths.filter_map(|part| part.split_once('\n'))).collect();
    let mut used = vec![""; all.len()];
    // One is after those it uses.
    for (at, (name, text)) in all.iter().enumerate().rev() {
        if uses(code, name) || used.iter().any(|one| uses(one, name)) {
            used[at] = text;
        }
    }
    if used[HELPERS.len()..].iter().any(|one| !one.is_empty()) {
        used.insert(HELPERS.len(), from);
    }
    let mut made = used.concat();
    for element in ["double", "float", "int8_t", "uint8_t", "int16_t", "uint16_t", "int32_t", "uint32_t"] {
        if uses(code, &format!("v_{element}_at")) {
            if !uses(&made, "v_nan") {
                made.insert_str(0, HELPERS[0].1);
            }
            let _ = writeln!(made, "V_INLINE double v_{element}_at(const {element} *array, size_t length, uint64_t at) {{ return at < length ? (double)array[at] : v_nan; }}");
        }
        if uses(code, &format!("v_{element}_word")) {
            let _ = writeln!(made, "V_INLINE int32_t v_{element}_word(const {element} *array, size_t length, uint64_t at) {{ return at < length ? (int32_t)array[at] : 0; }}");
        }
    }
    made
}

/// Whether the C `code` has the name `name`.
fn uses(code: &str, name: &str) -> bool {
    let part = |c: char| c.is_ascii_alphanumeric() || c == '_';
    code.match_indices(name).any(|(at, _)| !code[..at].ends_with(part) && !code[at + name.len()..].starts_with(part))
}
