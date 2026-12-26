//! TypeScript into JavaScript, by swc's own transform: types go, and enums, namespaces,
//! parameter properties and `import x = require` become the JavaScript TypeScript emits,
//! configured as Node's type stripping configures it (class fields with define
//! semantics).
//!
//! The transform drops every type annotation, but Vela reads the ones on bindings
//! (`let n: number`, `(s: string) =>`) as evidence for its typed code. They are taken
//! out before and put back after, by the position of the name they annotate.

use rustc_hash::FxHashMap as HashMap;
use swc_common::{BytePos, Mark};
use swc_ecma_ast as ast;
use swc_ecma_visit::{Visit, VisitMut, VisitMutWith, VisitWith};

/// `module` as JavaScript. `marks`: the resolver's unresolved and top-level marks.
pub(crate) fn lower(module: ast::Module, (unresolved, top_level): (Mark, Mark)) -> ast::Module {
    let mut kept = Annotations::default();
    module.visit_with(&mut kept);
    let config = swc_ecma_transforms_typescript::Config {
        native_class_properties: true,
        // Vela knows every file is a module; an added `export {}` would only end the
        // top level's completion value.
        no_empty_export: true,
        ..Default::default()
    };
    let program = ast::Program::Module(module).apply(swc_ecma_transforms_typescript::typescript(
        config, unresolved, top_level,
    ));
    let ast::Program::Module(mut module) = program else {
        unreachable!("a module stays a module")
    };
    module.visit_mut_with(&mut kept);
    module
}

/// Binding annotations, by where their name starts.
#[derive(Default)]
struct Annotations(HashMap<BytePos, Box<ast::TsTypeAnn>>);

impl Visit for Annotations {
    fn visit_binding_ident(&mut self, binding: &ast::BindingIdent) {
        if let Some(annotation) = &binding.type_ann {
            self.0.insert(binding.id.span.lo, annotation.clone());
        }
    }
}

impl VisitMut for Annotations {
    fn visit_mut_binding_ident(&mut self, binding: &mut ast::BindingIdent) {
        if binding.type_ann.is_none()
            && let Some(annotation) = self.0.get(&binding.id.span.lo)
        {
            binding.type_ann = Some(annotation.clone());
        }
    }
}
