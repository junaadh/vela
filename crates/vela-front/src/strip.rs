//! `module.stripTypeScriptTypes`: TypeScript to JavaScript with every type blanked in place, so
//! that lines and columns stay put. What is blanked, where a `;` goes and what is refused are
//! those of swc's strip-only mode, which Node uses (test: `strip_types` in vela's node_cli).

use swc_common::comments::{Comments, SingleThreadedComments};
use swc_common::{BytePos, FileName, SourceMap, Span, Spanned};
use swc_ecma_ast as ast;
use swc_ecma_parser::{Parser, StringInput, Syntax, TsSyntax, lexer::Lexer};
use swc_ecma_visit::{Visit, VisitWith};

/// Why there is no JavaScript.
#[derive(Debug)]
pub struct Refused {
    /// It is TypeScript, but more than types: an `enum`. Else it does not parse.
    pub unsupported: bool,
    pub message: String,
    pub line: usize,
    /// The lines there, what is meant marked.
    pub snippet: String,
}

/// `source` without its types.
pub fn strip_types(source: &str) -> Result<String, Refused> {
    let map = SourceMap::default();
    let file = map.new_source_file(FileName::Anon.into(), source.to_owned());
    let comments = SingleThreadedComments::default();
    let syntax = Syntax::Typescript(TsSyntax { decorators: true, ..Default::default() });
    let lexer = Lexer::new(syntax, ast::EsVersion::latest(), StringInput::from(&*file), Some(&comments as &dyn Comments));
    let mut parser = Parser::new_from(lexer);
    let parsed = parser.parse_program();
    let place = |span: Span| ((span.lo.0 - file.start_pos.0) as usize, (span.hi.0 - file.start_pos.0) as usize);
    let refuse = |unsupported, message: String, span: Span| {
        let (line, snippet) = snippet(source, place(span));
        Refused { unsupported, message, line, snippet }
    };
    let invalid = |error: swc_ecma_parser::error::Error| refuse(false, error.kind().msg().to_string(), error.span());
    let program = parsed.map_err(invalid)?;
    if let Some(error) = parser.take_errors().into_iter().next() {
        return Err(invalid(error));
    }
    let (leading, trailing) = comments.take_all();
    let mut comments: Vec<_> = (leading.borrow().values().chain(trailing.borrow().values()).flatten()).map(|comment| place(comment.span)).collect();
    comments.sort_unstable();
    let mut types = Types { source, start: file.start_pos, comments, blanked: Vec::new(), written: Vec::new(), refused: None };
    match &program {
        ast::Program::Module(module) => module.body.iter().for_each(|item| types.module_keywords(item)),
        ast::Program::Script(script) => script.body.iter().for_each(|statement| types.module_keyword(statement)),
    }
    program.visit_with(&mut types);
    if let Some((span, message)) = types.refused {
        return Err(refuse(true, message.into(), span));
    }
    Ok(types.text())
}

/// The line `span` starts on, and that and the lines around it: under a span of one line are
/// carets, and the first and last of more are marked.
fn snippet(source: &str, (lo, hi): (usize, usize)) -> (usize, String) {
    let lines: Vec<&str> = source.split('\n').collect();
    let line_of = |at: usize| source.as_bytes()[..at.min(source.len())].iter().filter(|&&byte| byte == b'\n').count();
    let first = line_of(lo);
    let last = line_of(hi.saturating_sub(1).max(lo));
    let shown = |line: usize| {
        let mut text = String::new();
        let mut column = 0;
        let text_of = lines.get(line)?;
        // The `\r` of the last line shown is there still.
        let ends = if line <= last && line + 1 < lines.len() { text_of.strip_suffix('\r') } else { None };
        for c in ends.unwrap_or(text_of).chars() {
            let to = column + width(c, column);
            if c == '\t' { (column..to).for_each(|_| text.push(' ')) } else { text.push(c) }
            column = to;
        }
        Some(text)
    };
    let mut out = String::new();
    for line in first.saturating_sub(1)..=last + 1 {
        let Some(text) = shown(line) else { continue };
        // An empty line after it is not shown.
        if line > last && text.is_empty() {
            continue;
        }
        if first != last {
            out.push_str(if line == first || line == last { "  > " } else { "    " });
        }
        out.push_str(&text);
        out.push('\n');
        if line == first && first == last {
            let start = source[..lo].rfind('\n').map_or(0, |at| at + 1);
            let column = |to: usize| source[start..to].chars().fold(0, |column, c| column + width(c, column));
            let (from, to) = (column(lo), column(lo + source[lo..hi].trim_end_matches(['\r', '\n']).len()));
            if from < to {
                out.push_str(&format!("{}{}\n", " ".repeat(from), "^".repeat(to - from)));
            }
        }
    }
    (first + 1, out)
}

/// The columns a character takes at `column` of a terminal.
fn width(c: char, column: usize) -> usize {
    match c as u32 {
        0x09 => 4 - column % 4,
        0x300..=0x36f | 0x200b..=0x200f | 0xfe00..=0xfe0f | 0xfeff => 0,
        0x1100..=0x115f | 0x2e80..=0x303e | 0x3041..=0xa4cf | 0xac00..=0xd7a3 | 0xf900..=0xfaff | 0xfe30..=0xfe6f | 0xff00..=0xff60 | 0xffe0..=0xffe6
        | 0x1f300..=0x1f64f | 0x1f680..=0x1f6ff | 0x1f900..=0x1f9ff | 0x20000..=0x3fffd => 2,
        _ => 1,
    }
}

struct Types<'s> {
    source: &'s str,
    start: BytePos,
    /// Where they are, in order.
    comments: Vec<(usize, usize)>,
    blanked: Vec<(usize, usize)>,
    /// Punctuation in place of a blank.
    written: Vec<(usize, u8)>,
    /// The first thing that cannot be blanked, and what is said of it.
    refused: Option<(Span, &'static str)>,
}

impl Types<'_> {
    fn text(mut self) -> String {
        self.blanked.sort_unstable();
        self.written.sort_unstable();
        let mut out = String::with_capacity(self.source.len());
        let (mut blanked, mut written) = (self.blanked.iter().peekable(), self.written.iter().peekable());
        // How far what was seen so far blanks.
        let mut until = 0;
        for (at, c) in self.source.char_indices() {
            while let Some(&&(_, hi)) = blanked.peek().filter(|(lo, _)| *lo <= at) {
                until = until.max(hi);
                blanked.next();
            }
            let mut put = None;
            while let Some(&&(_, byte)) = written.peek().filter(|(place, _)| *place < at + c.len_utf8()) {
                put = Some(byte);
                written.next();
            }
            match put {
                Some(byte) => out.push(byte.into()),
                None if at < until => blank(c, &mut out),
                None => out.push(c),
            }
        }
        out
    }

    fn at(&self, pos: BytePos) -> usize {
        (pos.0 - self.start.0) as usize
    }

    fn blank(&mut self, lo: usize, hi: usize) {
        if lo < hi {
            self.blanked.push((lo, hi));
        }
    }

    fn blank_span(&mut self, span: Span) {
        self.blank(self.at(span.lo), self.at(span.hi));
    }

    fn refuse(&mut self, span: Span, message: &'static str) {
        self.refused.get_or_insert((span, message));
    }

    /// Where the token at or after `at` starts.
    fn next(&self, mut at: usize) -> usize {
        loop {
            let rest = &self.source[at..];
            at += rest.len() - rest.trim_start_matches(is_space).len();
            match self.comments.binary_search_by_key(&at, |comment| comment.0) {
                Ok(comment) => at = self.comments[comment].1,
                Err(_) => return at,
            }
        }
    }

    /// Where the token before `at` ends, 0 for none.
    fn prev(&self, mut at: usize) -> usize {
        loop {
            at = self.source[..at].trim_end_matches(is_space).len();
            let before = self.comments.partition_point(|comment| comment.0 < at);
            match before.checked_sub(1).map(|comment| self.comments[comment]) {
                Some((lo, hi)) if hi >= at => at = lo,
                _ => return at,
            }
        }
    }

    fn byte(&self, at: usize) -> u8 {
        self.source.as_bytes().get(at).copied().unwrap_or_default()
    }

    /// The name or keyword at `at`, `""` for anything else.
    fn word(&self, at: usize) -> &str {
        let rest = &self.source[at..];
        &rest[..rest.find(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '$' | '\u{200c}' | '\u{200d}'))).unwrap_or(rest.len())]
    }

    /// Where the name that starts at `at` ends, its escapes included.
    fn name_end(&self, mut at: usize) -> usize {
        loop {
            at += self.word(at).len();
            if !self.source[at..].starts_with("\\u") {
                return at;
            }
            at += if self.byte(at + 2) == b'{' { self.source[at..].find('}').map_or(2, |end| end + 1) } else { 6 };
            at = at.min(self.source.len());
        }
    }

    /// Blanks the `mark` that is the next token after `at`.
    fn blank_mark(&mut self, at: usize, mark: u8) {
        let at = self.next(at);
        if self.byte(at) == mark {
            self.blank(at, at + 1);
        }
    }

    /// Blanks an item of a list with the comma after it.
    fn blank_item(&mut self, lo: usize, hi: usize) {
        let comma = self.next(hi);
        self.blank(lo, if self.byte(comma) == b',' { comma + 1 } else { hi });
    }

    /// Whether `span` is a statement of types alone.
    fn is_type(&self, declaration: &ast::Decl) -> bool {
        match declaration {
            ast::Decl::TsInterface(_) | ast::Decl::TsTypeAlias(_) => true,
            ast::Decl::Var(var) => var.declare,
            ast::Decl::Fn(function) => function.declare || function.function.body.is_none(),
            ast::Decl::Class(class) => class.declare,
            ast::Decl::TsEnum(declaration) => declaration.declare,
            ast::Decl::TsModule(module) => {
                module.declare || module.global || matches!(module.id, ast::TsModuleName::Str(_)) || module.body.as_ref().is_none_or(only_types)
            }
            ast::Decl::Using(_) => false,
        }
    }

    /// Blanks a statement. Where the next one would go on with the one before, a `;` stays.
    fn blank_statement(&mut self, span: Span) {
        self.blank_span(span);
        let lo = self.at(span.lo);
        let next = self.next(self.at(span.hi));
        let goes_on = match self.byte(next) {
            b'(' | b'[' | b'`' | b'/' => true,
            sign @ (b'+' | b'-') => self.byte(next + 1) != sign,
            _ => false,
        };
        let before = self.prev(lo);
        if goes_on && before > 0 {
            // One that ended types stays then.
            let ended = self.byte(before - 1) == b';';
            self.written.push((if ended { before - 1 } else { lo }, b';'));
        }
    }

    /// `if (a) type B = 1`: the body of a statement cannot be nothing.
    fn body(&mut self, statement: &ast::Stmt) {
        if let ast::Stmt::Decl(declaration) = statement
            && self.is_type(declaration)
        {
            self.written.push((self.at(statement.span().lo), b';'));
        }
    }

    /// `x as T` after `inner`: `T` ended the statement, which a `;` then has to do.
    fn blank_after(&mut self, inner: Span, span: Span, ends: bool) {
        self.blank_span(Span::new(inner.hi, span.hi));
        if ends && matches!(self.byte(self.next(self.at(span.hi))), b'(' | b'[' | b'`') {
            let keyword = self.next(self.at(inner.hi));
            self.written.push((keyword, b';'));
        }
    }

    /// The `?` after a pattern in brackets.
    fn optional_pattern(&mut self, span: Span, type_ann: Option<&ast::TsTypeAnn>) {
        let end = type_ann.map_or(self.at(span.hi), |type_ann| self.at(type_ann.span.lo));
        let end = self.prev(end);
        if end > 0 && self.byte(end - 1) == b'?' {
            self.blank(end - 1, end);
        } else {
            self.blank_mark(end, b'?');
        }
    }

    /// `module A {}` anywhere in the top level is what is said first.
    fn module_keywords(&mut self, item: &ast::ModuleItem) {
        match item {
            ast::ModuleItem::Stmt(statement) => self.module_keyword(statement),
            ast::ModuleItem::ModuleDecl(ast::ModuleDecl::ExportDecl(export)) => self.module_keyword_of(&export.decl),
            ast::ModuleItem::ModuleDecl(_) => {}
        }
    }

    fn module_keyword(&mut self, statement: &ast::Stmt) {
        if let ast::Stmt::Decl(declaration) = statement {
            self.module_keyword_of(declaration);
        }
    }

    fn module_keyword_of(&mut self, declaration: &ast::Decl) {
        let ast::Decl::TsModule(module) = declaration else { return };
        if let ast::TsModuleName::Ident(name) = &module.id
            && !module.namespace
            && !module.global
        {
            let mut keyword = self.at(module.span.lo);
            if self.word(keyword) == "declare" {
                keyword = self.next(keyword + "declare".len());
            }
            let keyword = self.start + BytePos(keyword as u32);
            self.refuse(Span::new(keyword, name.span.hi), "`module` keyword is not supported. Use `namespace` instead.");
        }
        let mut body = module.body.as_ref();
        while let Some(ast::TsNamespaceBody::TsNamespaceDecl(inner)) = body {
            body = Some(&inner.body);
        }
        if let Some(ast::TsNamespaceBody::TsModuleBlock(block)) = body {
            block.body.iter().for_each(|item| self.module_keywords(item));
        }
    }

    /// The class at `span` whose own words are done with: `abstract` and `implements`.
    fn class(&mut self, class: &ast::Class, name: Option<&ast::Ident>) {
        let mut at = class.decorators.last().map_or(self.at(class.span.lo), |decorator| self.at(decorator.span.hi));
        at = self.next(at);
        if class.is_abstract {
            let hi = at + self.word(at).len();
            self.blank(at, hi);
        }
        let (Some(_), Some(last)) = (class.implements.first(), class.implements.last()) else { return };
        // From the keyword, which has no span of its own: the first token after these.
        while matches!(self.word(at), "export" | "default" | "abstract" | "class") {
            at = self.next(at + self.word(at).len());
        }
        let before = [
            name.map(|name| name.span.hi),
            class.type_params.as_ref().map(|params| params.span.hi),
            class.super_class.as_ref().map(|class| class.span().hi),
            class.super_type_params.as_ref().map(|params| params.span.hi),
        ];
        if let Some(end) = before.into_iter().flatten().max() {
            at = self.next(self.at(end));
        }
        self.blank(at, self.at(last.span.hi));
    }

    /// The modifiers of a class member that types have, before its key.
    fn modifiers(&mut self, span: Span, decorators: &[ast::Decorator], key: Span, joins: bool, is_static: bool) {
        let first = self.at(span.lo);
        let key = self.at(key.lo);
        let mut at = self.next(decorators.last().map_or(first, |decorator| self.at(decorator.span.hi)));
        while at < key {
            let word = self.word(at);
            let hi = at + word.len().max(1);
            let next = self.next(hi);
            // Alone on its line it is a field of that name.
            let is_modifier = matches!(word, "public" | "private" | "protected" | "override" | "readonly" | "declare" | "abstract")
                && !self.source[hi..next].contains(['\n', '\r', '\u{2028}', '\u{2029}']);
            if is_modifier {
                // What is left would go on with the member before.
                if at == first && joins && !is_static {
                    self.written.push((at, b';'));
                }
                self.blank(at, hi);
            }
            at = next;
        }
    }

    fn method(&mut self, span: Span, key: Span, joins: bool, is_static: bool, optional: bool, function: &ast::Function) -> bool {
        if function.body.is_none() {
            self.blank_span(span);
            return false;
        }
        self.modifiers(span, &function.decorators, key, joins || function.is_generator, is_static);
        if optional {
            self.blank_mark(self.at(key.hi), b'?');
        }
        true
    }
}

/// What a blanked character leaves: as many units of UTF-8 and of UTF-16.
fn blank(c: char, out: &mut String) {
    match c {
        _ if is_space(c) => out.push(c),
        _ => out.push_str(match c.len_utf8() {
            1 => " ",
            2 => "\u{a0}",
            3 => "\u{2002}",
            _ => " \u{feff}",
        }),
    }
}

/// White space and line ends, as JavaScript has them.
fn is_space(c: char) -> bool {
    matches!(c, '\t'..='\r' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}' | '\u{feff}')
}

/// Whether `name` after what a member before says goes on with it: `x\n in`.
fn joins(name: &ast::PropName) -> bool {
    match name {
        ast::PropName::Computed(_) => true,
        ast::PropName::Ident(name) => matches!(&*name.sym, "in" | "instanceof"),
        _ => false,
    }
}

/// Whether a namespace has types alone: then there is none when the program runs.
fn only_types(body: &ast::TsNamespaceBody) -> bool {
    let of_types = |declaration: &ast::Decl| match declaration {
        ast::Decl::TsInterface(_) | ast::Decl::TsTypeAlias(_) => true,
        ast::Decl::TsModule(module) => module.body.as_ref().is_none_or(only_types),
        _ => false,
    };
    match body {
        ast::TsNamespaceBody::TsNamespaceDecl(inner) => only_types(&inner.body),
        ast::TsNamespaceBody::TsModuleBlock(block) => block.body.iter().all(|item| match item {
            ast::ModuleItem::Stmt(ast::Stmt::Decl(declaration)) => of_types(declaration),
            ast::ModuleItem::ModuleDecl(ast::ModuleDecl::ExportDecl(export)) => of_types(&export.decl),
            _ => false,
        }),
    }
}

impl Visit for Types<'_> {
    // `: T`, the colon included.
    fn visit_ts_type_ann(&mut self, node: &ast::TsTypeAnn) {
        self.blank_span(node.span);
    }

    fn visit_ts_type_param_decl(&mut self, node: &ast::TsTypeParamDecl) {
        self.blank_span(node.span);
    }

    fn visit_ts_type_param_instantiation(&mut self, node: &ast::TsTypeParamInstantiation) {
        self.blank_span(node.span);
    }

    fn visit_ts_as_expr(&mut self, node: &ast::TsAsExpr) {
        self.blank_after(node.expr.span(), node.span, true);
        node.expr.visit_with(self);
    }

    fn visit_ts_satisfies_expr(&mut self, node: &ast::TsSatisfiesExpr) {
        self.blank_after(node.expr.span(), node.span, true);
        node.expr.visit_with(self);
    }

    fn visit_ts_const_assertion(&mut self, node: &ast::TsConstAssertion) {
        self.blank_after(node.expr.span(), node.span, true);
        node.expr.visit_with(self);
    }

    fn visit_ts_non_null_expr(&mut self, node: &ast::TsNonNullExpr) {
        self.blank_after(node.expr.span(), node.span, false);
        node.expr.visit_with(self);
    }

    fn visit_ts_type_assertion(&mut self, node: &ast::TsTypeAssertion) {
        self.refuse(
            node.span,
            "The angle-bracket syntax for type assertions, `<T>expr`, is not supported in type strip mode. Instead, use the 'as' syntax: `expr as T`.",
        );
    }

    fn visit_binding_ident(&mut self, node: &ast::BindingIdent) {
        if node.id.optional {
            let end = self.name_end(self.at(node.id.span.lo));
            self.blank_mark(end, b'?');
        }
        node.type_ann.visit_with(self);
    }

    fn visit_array_pat(&mut self, node: &ast::ArrayPat) {
        if node.optional {
            self.optional_pattern(node.span, node.type_ann.as_deref());
        }
        node.visit_children_with(self);
    }

    fn visit_object_pat(&mut self, node: &ast::ObjectPat) {
        if node.optional {
            self.optional_pattern(node.span, node.type_ann.as_deref());
        }
        node.visit_children_with(self);
    }

    fn visit_var_declarator(&mut self, node: &ast::VarDeclarator) {
        if node.definite
            && let ast::Pat::Ident(name) = &node.name
        {
            let end = self.name_end(self.at(name.id.span.lo));
            self.blank_mark(end, b'!');
        }
        node.visit_children_with(self);
    }

    fn visit_arrow_expr(&mut self, node: &ast::ArrowExpr) {
        let breaks = |text: &str| text.contains(['\n', '\r', '\u{2028}', '\u{2029}']);
        // `async` and its parenthesis are on one line, `)` and `=>` are too: the parenthesis moves.
        if let Some(params) = &node.type_params
            && node.is_async
            && breaks(&self.source[self.at(params.span.lo)..self.at(params.span.hi)])
        {
            self.written.push((self.at(params.span.lo), b'('));
            self.blank_mark(self.at(params.span.hi), b'(');
        }
        if let Some(result) = &node.return_type {
            let parenthesis = self.prev(self.at(result.span.lo)).saturating_sub(1);
            let end = self.at(result.span.hi);
            if breaks(&self.source[parenthesis..end]) {
                self.blank(parenthesis, parenthesis + 1);
                self.written.push((end - 1, b')'));
            }
        }
        node.visit_children_with(self);
    }

    fn visit_function(&mut self, node: &ast::Function) {
        if let Some(this) = &node.this_param {
            self.blank_item(self.at(this.span.lo), self.at(this.span.hi));
        }
        node.decorators.visit_with(self);
        node.params.visit_with(self);
        node.type_params.visit_with(self);
        node.return_type.visit_with(self);
        node.body.visit_with(self);
    }

    fn visit_class_decl(&mut self, node: &ast::ClassDecl) {
        self.class(&node.class, Some(&node.ident));
        node.class.visit_with(self);
    }

    fn visit_class_expr(&mut self, node: &ast::ClassExpr) {
        self.class(&node.class, node.ident.as_ref());
        node.class.visit_with(self);
    }

    fn visit_class(&mut self, node: &ast::Class) {
        // `implements` is done with.
        node.decorators.visit_with(self);
        node.type_params.visit_with(self);
        node.super_class.visit_with(self);
        node.super_type_params.visit_with(self);
        node.body.visit_with(self);
    }

    fn visit_class_member(&mut self, node: &ast::ClassMember) {
        let kept = match node {
            ast::ClassMember::TsIndexSignature(signature) => {
                self.blank_span(signature.span);
                false
            }
            ast::ClassMember::Constructor(constructor) => {
                if constructor.body.is_none() {
                    self.blank_span(constructor.span);
                } else {
                    self.modifiers(constructor.span, &[], constructor.key.span(), false, false);
                }
                constructor.body.is_some()
            }
            ast::ClassMember::Method(method) => {
                self.method(method.span, method.key.span(), joins(&method.key), method.is_static, method.is_optional, &method.function)
            }
            ast::ClassMember::PrivateMethod(method) => {
                self.method(method.span, method.key.span, false, method.is_static, method.is_optional, &method.function)
            }
            ast::ClassMember::ClassProp(property) => {
                if property.declare || property.is_abstract {
                    self.blank_span(property.span);
                    return;
                }
                self.modifiers(property.span, &property.decorators, property.key.span(), joins(&property.key), property.is_static);
                if property.is_optional || property.definite {
                    self.blank_mark(self.at(property.key.span().hi), if property.definite { b'!' } else { b'?' });
                }
                // `get: T` before another member would be its getter.
                if let ast::PropName::Ident(name) = &property.key
                    && property.value.is_none()
                    && matches!(&*name.sym, "get" | "set" | "static")
                {
                    let typed = property.type_ann.as_ref().map(|type_ann| self.at(type_ann.span.lo));
                    let mark = self.next(self.at(name.span.hi));
                    let typed = typed.or((property.is_optional && self.byte(self.next(mark + 1)) != b';').then_some(mark));
                    self.written.extend(typed.map(|at| (at, b';')));
                }
                true
            }
            ast::ClassMember::PrivateProp(property) => {
                self.modifiers(property.span, &property.decorators, property.key.span, false, property.is_static);
                if property.is_optional || property.definite {
                    self.blank_mark(self.at(property.key.span.hi), if property.definite { b'!' } else { b'?' });
                }
                true
            }
            ast::ClassMember::AutoAccessor(accessor) => {
                if accessor.is_abstract {
                    self.blank_span(accessor.span);
                    return;
                }
                self.modifiers(accessor.span, &accessor.decorators, accessor.key.span(), false, accessor.is_static);
                if accessor.definite {
                    self.blank_mark(self.at(accessor.key.span().hi), b'!');
                }
                true
            }
            ast::ClassMember::Empty(_) | ast::ClassMember::StaticBlock(_) => true,
        };
        if kept {
            node.visit_children_with(self);
        }
    }

    fn visit_ts_param_prop(&mut self, node: &ast::TsParamProp) {
        self.refuse(node.param.span(), "TypeScript parameter property is not supported in strip-only mode");
    }

    fn visit_ts_enum_decl(&mut self, node: &ast::TsEnumDecl) {
        self.refuse(node.span, "TypeScript enum is not supported in strip-only mode");
    }

    fn visit_ts_module_decl(&mut self, node: &ast::TsModuleDecl) {
        self.refuse(node.span, "TypeScript namespace declaration is not supported in strip-only mode");
    }

    fn visit_stmt(&mut self, node: &ast::Stmt) {
        match node {
            ast::Stmt::Decl(declaration) if self.is_type(declaration) => return self.blank_statement(node.span()),
            ast::Stmt::If(statement) => {
                self.body(&statement.cons);
                if let Some(alternate) = &statement.alt {
                    self.body(alternate);
                }
            }
            ast::Stmt::While(statement) => self.body(&statement.body),
            ast::Stmt::DoWhile(statement) => self.body(&statement.body),
            ast::Stmt::For(statement) => self.body(&statement.body),
            ast::Stmt::ForIn(statement) => self.body(&statement.body),
            ast::Stmt::ForOf(statement) => self.body(&statement.body),
            _ => {}
        }
        node.visit_children_with(self);
    }

    fn visit_module_decl(&mut self, node: &ast::ModuleDecl) {
        let of_types = match node {
            ast::ModuleDecl::Import(import) => import.type_only,
            ast::ModuleDecl::ExportNamed(export) => export.type_only,
            ast::ModuleDecl::ExportAll(export) => export.type_only,
            ast::ModuleDecl::ExportDecl(export) => self.is_type(&export.decl),
            ast::ModuleDecl::ExportDefaultDecl(export) => match &export.decl {
                ast::DefaultDecl::TsInterfaceDecl(_) => true,
                ast::DefaultDecl::Fn(function) => function.function.body.is_none(),
                ast::DefaultDecl::Class(_) => false,
            },
            ast::ModuleDecl::TsImportEquals(import) => {
                if !import.is_type_only {
                    self.refuse(import.span, "TypeScript import equals declaration is not supported in strip-only mode");
                }
                import.is_type_only
            }
            ast::ModuleDecl::TsExportAssignment(export) => {
                self.refuse(export.span, "TypeScript export assignment is not supported in strip-only mode");
                false
            }
            ast::ModuleDecl::ExportDefaultExpr(_) | ast::ModuleDecl::TsNamespaceExport(_) => false,
        };
        if of_types {
            self.blank_statement(node.span());
        } else {
            node.visit_children_with(self);
        }
    }

    fn visit_import_named_specifier(&mut self, node: &ast::ImportNamedSpecifier) {
        if node.is_type_only {
            self.blank_item(self.at(node.span.lo), self.at(node.span.hi));
        }
    }

    fn visit_export_named_specifier(&mut self, node: &ast::ExportNamedSpecifier) {
        if node.is_type_only {
            self.blank_item(self.at(node.span.lo), self.at(node.span.hi));
        }
    }
}
