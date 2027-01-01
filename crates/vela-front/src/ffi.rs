//! A `.d.ts` of C functions, read into the signatures that calls are compiled from and that the C
//! compiler checks against the header (see docs/ffi.md).

use crate::CompileError;
use rustc_hash::{FxHashMap as HashMap, FxHashSet as HashSet};
use std::path::Path;
use std::sync::Arc;
use swc_common::{FileName, SourceMap, Span, Spanned};
use swc_ecma_ast as ast;
use swc_ecma_parser::{Syntax, TsSyntax, parse_file_as_module};
use vela_ir::ffi::{Element, Parameter, Signature, Type};

/// Why a declaration file cannot be read: with its place and text, as other compile errors.
pub type Problem = CompileError;

/// The module of the C types.
const TYPES: &str = "vela:ffi";

/// A name of `vela:ffi`.
#[derive(Clone, Copy)]
enum Named {
    Number(Number),
    Pointer,
}

#[derive(Clone, Copy)]
enum Number {
    I8,
    U8,
    I16,
    U16,
    I32,
    U32,
    I64,
    U64,
    Isize,
    Usize,
    F32,
    F64,
}

impl Named {
    fn of(name: &str) -> Option<Self> {
        use Number::*;
        Some(Self::Number(match name {
            "i8" => I8,
            "u8" => U8,
            "i16" => I16,
            "u16" => U16,
            "i32" => I32,
            "u32" => U32,
            "i64" => I64,
            "u64" => U64,
            "isize" => Isize,
            "usize" => Usize,
            "f32" => F32,
            "f64" => F64,
            "Ptr" => return Some(Self::Pointer),
            _ => return None,
        }))
    }
}

impl From<Number> for Type {
    fn from(number: Number) -> Self {
        match number {
            Number::I8 => Self::I8,
            Number::U8 => Self::U8,
            Number::I16 => Self::I16,
            Number::U16 => Self::U16,
            Number::I32 => Self::I32,
            Number::U32 => Self::U32,
            Number::I64 => Self::I64,
            Number::U64 => Self::U64,
            Number::Isize => Self::Isize,
            Number::Usize => Self::Usize,
            Number::F32 => Self::F32,
            Number::F64 => Self::F64,
        }
    }
}

fn element(class: &str) -> Option<Element> {
    Some(match class {
        "Int8Array" => Element::I8,
        "Uint8Array" => Element::U8,
        "Uint8ClampedArray" => Element::U8Clamped,
        "Int16Array" => Element::I16,
        "Uint16Array" => Element::U16,
        "Int32Array" => Element::I32,
        "Uint32Array" => Element::U32,
        "BigInt64Array" => Element::I64,
        "BigUint64Array" => Element::U64,
        "Float32Array" => Element::F32,
        "Float64Array" => Element::F64,
        _ => return None,
    })
}

/// Words that C keeps to itself, so that no function there has them.
const C_KEYWORDS: &[&str] = &[
    "alignas", "alignof", "auto", "bool", "break", "case", "char", "const", "constexpr", "continue", "default", "do",
    "double", "else", "enum", "extern", "false", "float", "for", "goto", "if", "inline", "int", "long", "nullptr",
    "register", "restrict", "return", "short", "signed", "sizeof", "static", "static_assert", "struct", "switch",
    "thread_local", "true", "typedef", "typeof", "typeof_unqual", "union", "unsigned", "void", "volatile", "while",
    "_Alignas", "_Alignof", "_Atomic", "_BitInt", "_Bool", "_Complex", "_Generic", "_Imaginary", "_Noreturn",
    "_Static_assert", "_Thread_local",
];

/// What the parser lets a declaration have and the module made of it cannot bind.
const UNBOUND: &[&str] = &["arguments", "await", "eval", "this"];

pub(crate) fn c_identifier(name: &str) -> bool {
    name.starts_with(|first: char| first.is_ascii_alphabetic() || first == '_')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !C_KEYWORDS.contains(&name)
}

struct Reader {
    path: String,
    map: Arc<SourceMap>,
    start: swc_common::BytePos,
    text: Arc<str>,
    /// The local names of what is imported from `vela:ffi`.
    imported: HashMap<ast::Id, Named>,
    problems: Vec<Problem>,
}

impl Reader {
    fn refuse(&mut self, span: Span, message: impl Into<String>) {
        let at = self.map.lookup_char_pos(span.lo);
        let range = (span.lo.0 - self.start.0) as usize..(span.hi.0 - self.start.0) as usize;
        self.problems.push(Problem {
            source: self.path.clone(),
            line: at.line,
            column: at.col.0 + 1,
            message: message.into(),
            span: Some(range),
            text: Some(self.text.clone()),
            ..Problem::default()
        });
    }

    fn written(&self, span: Span) -> &str {
        &self.text[(span.lo.0 - self.start.0) as usize..(span.hi.0 - self.start.0) as usize]
    }

    fn import(&mut self, import: &ast::ImportDecl) {
        if import.src.value.as_str() != Some(TYPES) {
            return self.refuse(import.span, format!("only '{TYPES}' can be imported in a file of C functions"));
        }
        for specifier in &import.specifiers {
            let ast::ImportSpecifier::Named(named) = specifier else {
                self.refuse(specifier.span(), format!("the types of '{TYPES}' are imported by their names, in braces"));
                continue;
            };
            let name = match &named.imported {
                None => named.local.sym.to_string(),
                Some(ast::ModuleExportName::Ident(name)) => name.sym.to_string(),
                Some(ast::ModuleExportName::Str(name)) => name.value.to_string_lossy().into_owned(),
            };
            match Named::of(&name) {
                Some(of) => {
                    self.imported.insert(named.local.to_id(), of);
                }
                None => self.refuse(named.span, format!("'{TYPES}' has no type `{name}`")),
            }
        }
    }

    /// The type `of` says, of a parameter or of the result. `what` names the place, for a refusal.
    fn read(&mut self, of: &ast::TsType, result: bool, what: &str) -> Option<Type> {
        match of {
            ast::TsType::TsParenthesizedType(inner) => self.read(&inner.type_ann, result, what),
            ast::TsType::TsUnionOrIntersectionType(ast::TsUnionOrIntersectionType::TsUnionType(union)) => {
                let is_null = |of: &ast::TsType| {
                    of.as_ts_keyword_type().is_some_and(|keyword| keyword.kind == ast::TsKeywordTypeKind::TsNullKeyword)
                };
                let others: Vec<_> = union.types.iter().filter(|of| !is_null(of)).collect();
                if others.len() != 1 || others.len() == union.types.len() {
                    let written = self.written(union.span).to_owned();
                    self.refuse(union.span, format!("{what} is `{written}`: the one union C has is `X | null`"));
                    return None;
                }
                let mut read = self.read(others[0], result, what)?;
                match &mut read {
                    Type::Text { nullable } | Type::View { nullable, .. } | Type::Pointer { nullable, .. } => *nullable = true,
                    _ => {
                        let written = self.written(union.span).to_owned();
                        self.refuse(union.span, format!("{what} is `{written}`: only a string, a typed array or a `Ptr` can be null"));
                        return None;
                    }
                }
                Some(read)
            }
            _ => self.read_plain(of, result, what),
        }
    }

    fn read_plain(&mut self, of: &ast::TsType, result: bool, what: &str) -> Option<Type> {
        use ast::TsKeywordTypeKind as Keyword;
        let why = match of {
            ast::TsType::TsKeywordType(keyword) => match keyword.kind {
                Keyword::TsNumberKeyword => return Some(Type::F64),
                Keyword::TsBooleanKeyword => return Some(Type::Bool),
                Keyword::TsStringKeyword => return Some(Type::Text { nullable: false }),
                Keyword::TsVoidKeyword if result => return Some(Type::Void),
                Keyword::TsVoidKeyword => "`void` is a result only".into(),
                Keyword::TsBigIntKeyword => "`bigint` does not say its C type: use `i64` or `u64` of 'vela:ffi'".into(),
                _ => format!("`{}` is not a C type", self.written(keyword.span)),
            },
            ast::TsType::TsTypeRef(reference) => return self.reference(reference, result, what),
            ast::TsType::TsFnOrConstructorType(_) => "callbacks are not supported".into(),
            ast::TsType::TsTypeLit(_) => "objects are not supported".into(),
            _ => format!("`{}` is not a C type", self.written(of.span())),
        };
        self.refuse(of.span(), format!("{what}: {why}"));
        None
    }

    fn reference(&mut self, reference: &ast::TsTypeRef, result: bool, what: &str) -> Option<Type> {
        let ast::TsEntityName::Ident(name) = &reference.type_name else {
            let written = self.written(reference.span).to_owned();
            self.refuse(reference.span, format!("{what}: `{written}` is not a C type"));
            return None;
        };
        let arguments = reference.type_params.as_deref().map_or(&[][..], |arguments| &arguments.params);
        let why = match self.imported.get(&name.to_id()).copied() {
            Some(Named::Number(number)) if arguments.is_empty() => return Some(number.into()),
            Some(Named::Pointer) => {
                let to = match arguments {
                    [argument] => argument.as_ts_lit_type().and_then(|literal| match &literal.lit {
                        ast::TsLit::Str(to) => to.value.as_str().filter(|to| c_identifier(to)),
                        _ => None,
                    }),
                    _ => None,
                };
                match to {
                    Some(to) => return Some(Type::Pointer { to: to.to_owned(), nullable: false }),
                    None => "`Ptr` takes the name of a C type, as `Ptr<'Device'>`".into(),
                }
            }
            None if arguments.is_empty() && element(&name.sym).is_some() => {
                if !result {
                    return Some(Type::View { element: element(&name.sym)?, nullable: false });
                }
                format!("a `{}` cannot be a result: C's pointer does not say how long it is", name.sym)
            }
            None if Named::of(&name.sym).is_some() => format!("`{0}` is not imported: `import type {{ {0} }} from 'vela:ffi'`", name.sym),
            _ => format!("`{}` is not a C type", self.written(reference.span)),
        };
        self.refuse(reference.span, format!("{what}: {why}"));
        None
    }

    fn function(&mut self, declared: &ast::FnDecl) -> Option<Signature> {
        let name = declared.ident.sym.to_string();
        let function = &declared.function;
        let at = declared.ident.span;
        let before = self.problems.len();
        if !c_identifier(&name) {
            self.refuse(at, format!("`{name}` cannot be the name of a C function"));
        }
        if UNBOUND.contains(&name.as_str()) {
            self.refuse(at, format!("`{name}` cannot be the name of an export of the module that calls C"));
        }
        if function.type_params.is_some() {
            self.refuse(at, format!("`{name}` is generic, which a C function cannot be"));
        }
        if function.is_async {
            self.refuse(at, format!("`{name}` is async: a C function returns its result itself"));
        }
        if function.is_generator {
            self.refuse(at, format!("`{name}` is a generator, which a C function cannot be"));
        }
        if function.body.is_some() {
            self.refuse(at, format!("`{name}` has a body: a declaration file only declares"));
        }
        let mut parameters = Vec::new();
        for parameter in &function.params {
            let binding = match &parameter.pat {
                ast::Pat::Ident(binding) if &*binding.sym == "this" => {
                    self.refuse(binding.span, format!("`{name}` takes `this`, which C has not"));
                    continue;
                }
                ast::Pat::Ident(binding) => binding,
                ast::Pat::Rest(rest) => {
                    self.refuse(rest.span, format!("`{name}` has a rest parameter: C's variable arguments are not supported"));
                    continue;
                }
                other => {
                    self.refuse(other.span(), format!("`{name}` has a parameter that is no plain name"));
                    continue;
                }
            };
            let called = binding.sym.to_string();
            if binding.optional {
                self.refuse(binding.span, format!("`{name}`: parameter `{called}` is optional, which no C parameter is"));
            }
            let Some(annotation) = &binding.type_ann else {
                self.refuse(binding.span, format!("`{name}`: parameter `{called}` has no type"));
                continue;
            };
            if let Some(of) = self.read(&annotation.type_ann, false, &format!("`{name}`: parameter `{called}`")) {
                parameters.push(Parameter { name: called, of });
            }
        }
        let result = match &function.return_type {
            Some(annotation) => self.read(&annotation.type_ann, true, &format!("`{name}`: the result")),
            None => {
                self.refuse(at, format!("`{name}` does not say its result: `void` if it has none"));
                None
            }
        };
        let line = self.map.lookup_char_pos(at.lo).line as u32;
        (self.problems.len() == before).then_some(())?;
        Some(Signature { name, parameters, result: result?, line })
    }
}

/// The C functions that the declaration file at `path`, which holds `source`, declares.
pub fn declarations(path: &Path, source: &str) -> Result<Vec<Signature>, Vec<Problem>> {
    let map: Arc<SourceMap> = Arc::default();
    let file = map.new_source_file(FileName::Real(path.to_owned()).into(), source.to_owned());
    let mut reader = Reader {
        path: path.display().to_string(),
        map,
        start: file.start_pos,
        text: source.into(),
        imported: HashMap::default(),
        problems: Vec::new(),
    };
    let syntax = Syntax::Typescript(TsSyntax { dts: true, ..Default::default() });
    let mut errors = Vec::new();
    let module = match parse_file_as_module(&file, syntax, ast::EsVersion::latest(), None, &mut errors) {
        Ok(module) => module,
        Err(error) => {
            reader.refuse(error.span(), error.kind().msg().to_string());
            return Err(reader.problems);
        }
    };
    // Imports first: a type can be used above its import.
    for item in &module.body {
        if let ast::ModuleItem::ModuleDecl(ast::ModuleDecl::Import(import)) = item {
            reader.import(import);
        }
    }
    let mut signatures = Vec::new();
    let mut seen = HashSet::default();
    for item in &module.body {
        let function = match item {
            ast::ModuleItem::ModuleDecl(ast::ModuleDecl::Import(_)) => continue,
            ast::ModuleItem::ModuleDecl(ast::ModuleDecl::ExportDecl(export)) => export.decl.as_fn_decl(),
            _ => None,
        };
        let Some(function) = function else {
            reader.refuse(item.span(), "a file of C functions declares `export function`s, and nothing else");
            continue;
        };
        if !seen.insert(function.ident.sym.clone()) {
            let name = &function.ident.sym;
            reader.refuse(function.ident.span, format!("`{name}` is declared twice: C has no overloads"));
            continue;
        }
        signatures.extend(reader.function(function));
    }
    // What the parser says, where nothing above has said more.
    for error in errors {
        let line = reader.map.lookup_char_pos(error.span().lo).line;
        if reader.problems.iter().all(|problem| problem.line != line) {
            reader.refuse(error.span(), error.kind().msg().to_string());
        }
    }
    if reader.problems.is_empty() {
        return Ok(signatures);
    }
    reader.problems.sort_by_key(|problem| (problem.line, problem.column));
    Err(reader.problems)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(source: &str) -> Result<Vec<Signature>, Vec<Problem>> {
        declarations(Path::new("native.d.ts"), source)
    }

    /// The type of the parameter of `export function f(a: <of>): void`.
    fn parameter(of: &str) -> Type {
        let source = format!(
            "import type {{ i8, u8, i16, u16, i32, u32, i64, u64, isize, usize, f32, f64, Ptr }} from 'vela:ffi';\n\
             export function f(a: {of}): void;"
        );
        read(&source).unwrap_or_else(|problems| panic!("{of}: {problems:?}"))[0].parameters[0].of.clone()
    }

    #[test]
    fn every_type() {
        let view = |element, nullable| Type::View { element, nullable };
        let pointer = |nullable| Type::Pointer { to: "Device".into(), nullable };
        for (written, of) in [
            ("boolean", Type::Bool),
            ("number", Type::F64),
            ("i8", Type::I8),
            ("u8", Type::U8),
            ("i16", Type::I16),
            ("u16", Type::U16),
            ("i32", Type::I32),
            ("u32", Type::U32),
            ("i64", Type::I64),
            ("u64", Type::U64),
            ("isize", Type::Isize),
            ("usize", Type::Usize),
            ("f32", Type::F32),
            ("f64", Type::F64),
            ("string", Type::Text { nullable: false }),
            ("string | null", Type::Text { nullable: true }),
            ("Int8Array", view(Element::I8, false)),
            ("Uint8Array", view(Element::U8, false)),
            ("Uint8ClampedArray", view(Element::U8Clamped, false)),
            ("Int16Array", view(Element::I16, false)),
            ("Uint16Array", view(Element::U16, false)),
            ("Int32Array", view(Element::I32, false)),
            ("Uint32Array", view(Element::U32, false)),
            ("BigInt64Array", view(Element::I64, false)),
            ("BigUint64Array", view(Element::U64, false)),
            ("Float32Array", view(Element::F32, false)),
            ("Float64Array | null", view(Element::F64, true)),
            ("Ptr<'Device'>", pointer(false)),
            ("null | (Ptr<'Device'>)", pointer(true)),
        ] {
            assert_eq!(parameter(written), of, "{written}");
        }
    }

    #[test]
    fn a_file_with_renames_comments_and_results() {
        let signatures = read(
            "// A library.\nimport type { f32 as float, usize, Ptr as P } from 'vela:ffi';\n\n\
             /** Opens it. */\nexport function open(): P<'Device'> | null;\n\
             export declare function sum(device: P<'Device'>, values: Float32Array, count: usize): float;\n\
             export function name(): string;\nexport function close(device: P<'Device'>): void;\n",
        )
        .unwrap();
        let summary: Vec<_> = signatures.iter().map(|s| (s.name.as_str(), s.line, s.parameters.len(), s.result.clone())).collect();
        assert_eq!(
            summary,
            [
                ("open", 5, 0, Type::Pointer { to: "Device".into(), nullable: true }),
                ("sum", 6, 3, Type::F32),
                ("name", 7, 0, Type::Text { nullable: false }),
                ("close", 8, 1, Type::Void),
            ]
        );
        assert_eq!(signatures[1].parameters[2], Parameter { name: "count".into(), of: Type::Usize });
    }

    #[test]
    fn refusals() {
        for (source, says) in [
            ("export function f(a?: number): void;", "`f`: parameter `a` is optional"),
            ("export function f(...a: number[]): void;", "`f` has a rest parameter"),
            ("export function f<T>(a: number): void;", "`f` is generic"),
            ("export function f(): void;\nexport function f(a: number): void;", "`f` is declared twice"),
            ("export async function f(): void;", "`f` is async"),
            ("export function f(a: () => void): void;", "callbacks are not supported"),
            ("export function f(a: { x: number }): void;", "objects are not supported"),
            ("export function f(a: number[]): void;", "`number[]` is not a C type"),
            ("export function f(a: any): void;", "`any` is not a C type"),
            ("export function f(a: Device): void;", "`Device` is not a C type"),
            ("export function f(a: f32): void;", "`f32` is not imported"),
            ("export function f(a: bigint): void;", "use `i64` or `u64`"),
            ("export function f(a: void): void;", "`void` is a result only"),
            ("export function f(a: number | null): void;", "can be null"),
            ("export function f(a: string | undefined): void;", "`X | null`"),
            ("export function f(): Uint8Array;", "cannot be a result"),
            ("export function f(a: number);", "does not say its result"),
            ("export function f(a): void;", "has no type"),
            ("export function $f(): void;", "cannot be the name of a C function"),
            ("export function register(): void;", "cannot be the name of a C function"),
            ("export function await(): void;", "cannot be the name of an export"),
            ("export function eval(): void;", "cannot be the name of an export"),
            ("export function arguments(): void;", "cannot be the name of an export"),
            ("export function this(): void;", "cannot be the name of an export"),
            ("import type { Ptr } from 'vela:ffi';\nexport function f(a: Ptr<number>): void;", "takes the name of a C type"),
            ("import type { Ptr } from 'vela:ffi';\nexport function f(a: Ptr<'a b'>): void;", "takes the name of a C type"),
            ("import type { i128 } from 'vela:ffi';", "has no type `i128`"),
            ("import type { X } from './x';", "only 'vela:ffi'"),
            ("import * as ffi from 'vela:ffi';", "by their names"),
            ("export const a: number;", "nothing else"),
            ("export interface A {}", "nothing else"),
            ("export default function f(): void;", "nothing else"),
            ("declare function f(): void;", "nothing else"),
            ("export function f(: void;", "Expected"),
        ] {
            let problems = read(source).expect_err(source);
            assert!(problems.iter().any(|problem| problem.message.contains(says)), "{source}: {problems:?}");
        }
    }

    #[test]
    fn all_problems_are_reported_at_their_lines() {
        let problems = read(
            "export function a(x: bigint): void;\nexport function b(): void;\n\
             export function c(y?: number, z: symbol): void;\n",
        )
        .unwrap_err();
        let lines: Vec<_> = problems.iter().map(|problem| problem.line).collect();
        assert_eq!(lines, [1, 3, 3], "{problems:?}");
        assert!(problems[0].to_string().starts_with("native.d.ts:1:"), "{}", problems[0]);
    }
}
