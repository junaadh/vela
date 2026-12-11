//! TypeScript to JavaScript for the comparison engines: parses with swc's TypeScript
//! syntax and blanks every type-only range with spaces, so lines and columns stay put.
//!
//! Covers what the workloads use: annotations, type parameters and arguments, `as`,
//! `satisfies`, `!`, `interface`, `type`, `implements`. Parameter properties,
//! enums and namespaces are not erasable and are left as they are.

use swc_common::{BytePos, FileName, SourceMap, Span, Spanned};
use swc_ecma_ast as ast;
use swc_ecma_parser::{Syntax, parse_file_as_module};
use swc_ecma_visit::{Visit, VisitWith};

/// `source` without its types, or the parse error.
pub fn strip_types(source: &str) -> Result<String, String> {
    let map = SourceMap::default();
    let file = map.new_source_file(FileName::Anon.into(), source.to_owned());
    let mut errors = Vec::new();
    let module = parse_file_as_module(
        &file,
        Syntax::Typescript(Default::default()),
        ast::EsVersion::latest(),
        None,
        &mut errors,
    )
    .map_err(|error| error.kind().msg().to_string())?;
    if let Some(error) = errors.first() {
        return Err(error.kind().msg().to_string());
    }
    let mut types = Types {
        source,
        start: file.start_pos,
        ranges: Vec::new(),
    };
    module.visit_with(&mut types);
    let mut out = source.as_bytes().to_vec();
    for (lo, hi) in types.ranges {
        for byte in &mut out[lo..hi] {
            // Newlines stay, so line numbers match; every other byte (UTF-8 included)
            // becomes a space.
            if *byte != b'\n' {
                *byte = b' ';
            }
        }
    }
    String::from_utf8(out).map_err(|error| error.to_string())
}

struct Types<'s> {
    source: &'s str,
    start: BytePos,
    ranges: Vec<(usize, usize)>,
}

impl Types<'_> {
    fn offset(&self, pos: BytePos) -> usize {
        (pos.0 - self.start.0) as usize
    }

    fn erase(&mut self, span: Span) {
        self.erase_between(span.lo, span.hi);
    }

    fn erase_between(&mut self, lo: BytePos, hi: BytePos) {
        let (lo, hi) = (self.offset(lo), self.offset(hi));
        if lo < hi && hi <= self.source.len() {
            self.ranges.push((lo, hi));
        }
    }
}

impl Visit for Types<'_> {
    // `: T`, the colon included.
    fn visit_ts_type_ann(&mut self, node: &ast::TsTypeAnn) {
        self.erase(node.span);
    }

    fn visit_ts_type_param_decl(&mut self, node: &ast::TsTypeParamDecl) {
        self.erase(node.span);
    }

    fn visit_ts_type_param_instantiation(&mut self, node: &ast::TsTypeParamInstantiation) {
        self.erase(node.span);
    }

    fn visit_ts_interface_decl(&mut self, node: &ast::TsInterfaceDecl) {
        self.erase(node.span);
    }

    fn visit_ts_type_alias_decl(&mut self, node: &ast::TsTypeAliasDecl) {
        self.erase(node.span);
    }

    // `e as T`, `e satisfies T`, `e!`: everything after the expression.
    fn visit_ts_as_expr(&mut self, node: &ast::TsAsExpr) {
        self.erase_between(node.expr.span().hi, node.span.hi);
        node.expr.visit_with(self);
    }

    fn visit_ts_satisfies_expr(&mut self, node: &ast::TsSatisfiesExpr) {
        self.erase_between(node.expr.span().hi, node.span.hi);
        node.expr.visit_with(self);
    }

    fn visit_ts_non_null_expr(&mut self, node: &ast::TsNonNullExpr) {
        self.erase_between(node.expr.span().hi, node.span.hi);
        node.expr.visit_with(self);
    }

    fn visit_class(&mut self, node: &ast::Class) {
        if let (Some(first), Some(last)) = (node.implements.first(), node.implements.last()) {
            // From the `implements` keyword, which has no span of its own.
            let lo = self.offset(first.span.lo);
            if let Some(keyword) = self.source[..lo].rfind("implements") {
                let keyword = self.start + BytePos(keyword as u32);
                self.erase_between(keyword, last.span.hi);
            }
        }
        node.visit_children_with(self);
    }
}

#[cfg(test)]
mod tests {
    use super::strip_types;

    #[test]
    fn erases_types_and_keeps_positions() {
        let source = "interface P { x: number }\ntype N = number;\nclass V<T> implements P {\n  x: number;\n  dot(o: V<T>): number { return (o as any).x! + f<number>(1); }\n}\nconst k = { a: 1 } satisfies object;\n";
        let out = strip_types(source).unwrap();
        assert_eq!(out.len(), source.len());
        assert_eq!(out.lines().count(), source.lines().count());
        let squashed: String = out.chars().filter(|c| !c.is_whitespace()).collect();
        assert_eq!(squashed, "classV{x;dot(o){return(o).x+f(1);}}constk={a:1};");
    }
}
