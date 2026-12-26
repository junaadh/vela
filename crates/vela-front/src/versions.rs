//! The `too-new-for-target` lint: syntax the target Node or TypeScript does not read
//! yet (versions from MDN's browser-compat-data and TypeScript's release notes). The
//! file would not run there, but Vela runs it, so this warns rather than refuses.

use crate::lint::{Finding, Lint};
use crate::target::{Target, Version};
use rustc_hash::FxHashSet as HashSet;
use swc_common::{BytePos, Span, Spanned};
use swc_ecma_ast as ast;
use swc_ecma_visit::{Visit, VisitWith};

/// The findings for `module` (before TypeScript is lowered), whose text is `text`
/// starting at `start`.
pub(crate) fn check(
    module: &ast::Module,
    text: &str,
    start: BytePos,
    typescript: bool,
    target: &Target,
) -> Vec<Finding> {
    let mut checker = Checker {
        text,
        start,
        typescript,
        target,
        findings: Vec::new(),
    };
    module.visit_with(&mut checker);
    checker.findings
}

struct Checker<'a> {
    text: &'a str,
    start: BytePos,
    typescript: bool,
    target: &'a Target,
    findings: Vec<Finding>,
}

impl Checker<'_> {
    /// `what` needs Node `since`.
    fn node(&mut self, span: Span, since: Version, what: &str) {
        if self.target.node_at_least(since) {
            return;
        }
        self.findings.push(Finding {
            lint: Lint::TooNewForTarget,
            span,
            message: format!(
                "{what} is Node {}.{} syntax, and this program targets Node {}: Node would not run the file, Vela does",
                since.major,
                since.minor,
                self.target.node
            ),
            help: Some(format!(
                "raise `engines.node` (or `vela.node`) in package.json to {}.{} or later, or use --node",
                since.major, since.minor
            )),
        });
    }

    /// `what` needs TypeScript `since`.
    fn typescript(&mut self, span: Span, since: Version, what: &str) {
        if !self.typescript || self.target.typescript_at_least(since) {
            return;
        }
        self.findings.push(Finding {
            lint: Lint::TooNewForTarget,
            span,
            message: format!(
                "{what} is TypeScript {}.{} syntax, and this project's TypeScript is {}: tsc would reject it, Vela runs it",
                since.major,
                since.minor,
                self.target.typescript
            ),
            help: Some(format!(
                "raise the `typescript` dependency (or `vela.typescript`) in package.json to {}.{} or later, or use --typescript",
                since.major, since.minor
            )),
        });
    }

    /// An import's or re-export's attributes: `with` (Node 18.20 and 20.10 on) or the
    /// older `assert` (until Node 22).
    fn attributes(&mut self, after: Span, attributes: &Option<Box<ast::ObjectLit>>) {
        let Some(attributes) = attributes else {
            return;
        };
        let offset =
            |pos: BytePos| (pos.0.saturating_sub(self.start.0) as usize).min(self.text.len());
        let between = self
            .text
            .get(offset(after.hi)..offset(attributes.span.lo))
            .unwrap_or("");
        let span = Span::new(after.hi, attributes.span.hi);
        if between.trim() == "assert" {
            if !self.target.import_assert() {
                self.findings.push(Finding {
                    lint: Lint::TooNewForTarget,
                    span,
                    message: format!(
                        "import assertions (`assert`) were removed in Node 22, and this program targets Node {}: Node would not run the file, Vela does",
                        self.target.node
                    ),
                    help: Some("write `with` in place of `assert`".into()),
                });
            }
        } else if !self.target.import_with() {
            let help = if self.target.import_assert() {
                "write `assert` in place of `with` for this Node, or raise `engines.node` to ^18.20 or ^20.10"
            } else {
                "raise `engines.node` (or `vela.node`) to ^18.20 or ^20.10"
            };
            self.findings.push(Finding {
                lint: Lint::TooNewForTarget,
                span,
                message: format!(
                    "import attributes (`with`) are Node 18.20 and 20.10 syntax, and this program targets Node {}: Node would not run the file, Vela does",
                    self.target.node
                ),
                help: Some(help.into()),
            });
        }
    }
}

const fn v(major: u32, minor: u32) -> Version {
    Version::new(major, minor, 0)
}

impl Visit for Checker<'_> {
    fn visit_regex(&mut self, regex: &ast::Regex) {
        if regex.flags.contains('v') {
            self.node(regex.span, v(20, 0), "the regular expression flag `v`");
        }
        let (modifiers, duplicates) = pattern_features(&regex.exp);
        if modifiers {
            self.node(
                regex.span,
                v(23, 0),
                "a regular expression modifier group (`(?i:...)`)",
            );
        }
        if duplicates {
            self.node(
                regex.span,
                v(23, 0),
                "a capture group name used twice in one regular expression",
            );
        }
    }

    fn visit_import_decl(&mut self, import: &ast::ImportDecl) {
        self.attributes(import.src.span, &import.with);
        import.visit_children_with(self);
    }

    fn visit_named_export(&mut self, export: &ast::NamedExport) {
        if let Some(src) = &export.src {
            self.attributes(src.span, &export.with);
        }
        export.visit_children_with(self);
    }

    fn visit_export_all(&mut self, export: &ast::ExportAll) {
        self.attributes(export.src.span, &export.with);
        if export.type_only {
            self.typescript(export.span, v(5, 0), "`export type *`");
        }
    }

    fn visit_using_decl(&mut self, using: &ast::UsingDecl) {
        let what = if using.is_await {
            "`await using`"
        } else {
            "`using`"
        };
        self.node(using.span, v(24, 0), what);
        self.typescript(using.span, v(5, 2), what);
        using.visit_children_with(self);
    }

    fn visit_ts_satisfies_expr(&mut self, expr: &ast::TsSatisfiesExpr) {
        let span = Span::new(expr.expr.span().hi, expr.span.hi);
        self.typescript(span, v(4, 9), "`satisfies`");
        expr.visit_children_with(self);
    }

    fn visit_auto_accessor(&mut self, accessor: &ast::AutoAccessor) {
        self.typescript(accessor.span, v(4, 9), "an `accessor` field");
        accessor.visit_children_with(self);
    }

    fn visit_ts_type_param(&mut self, param: &ast::TsTypeParam) {
        if param.is_const {
            self.typescript(param.span, v(5, 0), "a `const` type parameter");
        }
        if param.is_in || param.is_out {
            self.typescript(param.span, v(4, 7), "a variance annotation (`in`, `out`)");
        }
        param.visit_children_with(self);
    }

    fn visit_ts_infer_type(&mut self, infer: &ast::TsInferType) {
        if infer.type_param.constraint.is_some() {
            self.typescript(infer.span, v(4, 7), "`infer ... extends`");
        }
        infer.visit_children_with(self);
    }

    fn visit_ts_tpl_lit_type(&mut self, template: &ast::TsTplLitType) {
        self.typescript(template.span, v(4, 1), "a template literal type");
        template.visit_children_with(self);
    }

    fn visit_ts_instantiation(&mut self, expr: &ast::TsInstantiation) {
        let span = Span::new(expr.expr.span().hi, expr.span.hi);
        self.typescript(
            span,
            v(4, 7),
            "an instantiation expression (`f<T>` without a call)",
        );
        expr.visit_children_with(self);
    }

    fn visit_import_named_specifier(&mut self, specifier: &ast::ImportNamedSpecifier) {
        if specifier.is_type_only {
            self.typescript(
                specifier.span,
                v(4, 5),
                "a `type` modifier on an imported name",
            );
        }
    }

    fn visit_export_named_specifier(&mut self, specifier: &ast::ExportNamedSpecifier) {
        if specifier.is_type_only {
            self.typescript(
                specifier.span,
                v(4, 5),
                "a `type` modifier on an exported name",
            );
        }
    }

    fn visit_class_method(&mut self, method: &ast::ClassMethod) {
        if method.is_override {
            self.typescript(method.span, v(4, 3), "`override`");
        }
        method.visit_children_with(self);
    }

    fn visit_class_prop(&mut self, prop: &ast::ClassProp) {
        if prop.is_override {
            self.typescript(prop.span, v(4, 3), "`override`");
        }
        prop.visit_children_with(self);
    }
}

/// Whether a pattern has modifier groups (`(?i:`, `(?-s:`) and whether it names two
/// groups alike, skipping escapes and character classes.
fn pattern_features(pattern: &str) -> (bool, bool) {
    let chars: Vec<char> = pattern.chars().collect();
    let (mut modifiers, mut duplicates) = (false, false);
    let mut names = HashSet::default();
    let mut in_class = false;
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '\\' => i += 1,
            '[' if !in_class => in_class = true,
            ']' if in_class => in_class = false,
            '(' if !in_class && chars.get(i + 1) == Some(&'?') => {
                let rest = &chars[i + 2..];
                if rest.first() == Some(&'<') && !matches!(rest.get(1), Some('=' | '!')) {
                    let name: String = rest[1..].iter().take_while(|&&c| c != '>').collect();
                    if !names.insert(name) {
                        duplicates = true;
                    }
                } else {
                    let flags: String = rest.iter().take_while(|c| "ims-".contains(**c)).collect();
                    if !flags.is_empty() && rest.get(flags.chars().count()) == Some(&':') {
                        modifiers = true;
                    }
                }
            }
            _ => {}
        }
        i += 1;
    }
    (modifiers, duplicates)
}

#[cfg(test)]
mod tests {
    use super::pattern_features;

    #[test]
    fn finds_modifiers_and_duplicate_names() {
        assert_eq!(pattern_features("(?i:a)b"), (true, false));
        assert_eq!(pattern_features("(?-s:.)"), (true, false));
        assert_eq!(pattern_features("(?:a)(?=b)(?<=c)"), (false, false));
        assert_eq!(pattern_features("(?<y>\\d+)|(?<y>x)"), (false, true));
        assert_eq!(pattern_features("[(?i:]\\(?i:"), (false, false));
    }
}
