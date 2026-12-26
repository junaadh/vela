//! A module's names as numbers, and the names each of its functions mentions.
//!
//! Lowering asks what a closure mentions at every closure, once per copy of the function
//! around it. Reading the closure's body each time costs its size times its depth, so the
//! bodies are read once, innermost first, before the module is lowered.

use crate::pure::Bodies;
use crate::{Mentions, ast};
use rustc_hash::{FxBuildHasher, FxHashMap};
use std::borrow::Cow;
use std::cell::{Ref, RefCell};
use std::collections::HashMap;
use swc_ecma_visit::{Visit, VisitWith};

/// A name, by when the module first used it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct NameId(u32);

/// `this`, which every table starts with.
pub(crate) const THIS: NameId = NameId(0);

/// Names in order of their ids, without repeats.
pub(crate) type NameSet<'a> = Cow<'a, [NameId]>;

/// A map from names, hashed as the numbers they are.
pub(crate) type NameMap<T> = HashMap<NameId, T, FxBuildHasher>;

#[derive(Default)]
struct Table {
    ids: FxHashMap<Box<str>, NameId>,
    texts: Vec<Box<str>>,
}

impl Table {
    fn intern(&mut self, name: &str) -> NameId {
        if let Some(&id) = self.ids.get(name) {
            return id;
        }
        let id = NameId(self.texts.len() as u32);
        self.ids.insert(name.into(), id);
        self.texts.push(name.into());
        id
    }
}

pub(crate) struct Names {
    table: RefCell<Table>,
    /// What each function and arrow of the module mentions, by where its node is: the
    /// module's tree neither moves nor changes while it is lowered, so no other node has
    /// that address. A copy of a node is not here, and is read where it is needed.
    /// `None`: the scan gave up (see [Mentions]).
    functions: FxHashMap<usize, Option<Box<[NameId]>>>,
    /// Its functions whose calls are lowered as their bodies.
    pub(crate) bodies: Bodies,
}

fn address<T>(node: &T) -> usize {
    std::ptr::from_ref(node).addr()
}

impl Names {
    /// Reads every function in `body`, which must outlive the result's use, in place.
    pub(crate) fn of(body: &[ast::ModuleItem]) -> Self {
        let mut table = Table::default();
        assert_eq!(table.intern("this"), THIS);
        let mut reader = Reader(Self { table: RefCell::new(table), functions: FxHashMap::default(), bodies: Bodies::default() });
        for item in body {
            item.visit_with(&mut reader);
        }
        reader.0
    }

    /// Reads the functions of `body`, a part of the same module: its names keep their ids.
    pub(crate) fn read_again(&mut self, body: &[ast::ModuleItem]) {
        let (table, bodies) = (std::mem::take(&mut self.table), std::mem::take(&mut self.bodies));
        let mut reader = Reader(Self { table, functions: FxHashMap::default(), bodies });
        for item in body {
            item.visit_with(&mut reader);
        }
        *self = reader.0;
    }

    /// Forgets what each function mentions, when the tree they are in goes.
    pub(crate) fn forget_functions(&mut self) {
        self.functions = FxHashMap::default();
    }

    /// Forgets every name but those `used`, which get new ids.
    pub(crate) fn keep_only<'n>(&mut self, used: impl Iterator<Item = &'n mut NameId>) {
        let before = std::mem::replace(self, Self::of(&[]));
        self.bodies = before.bodies;
        for id in used {
            *id = self.intern(&before.table.borrow().texts[id.0 as usize]);
        }
        let table = self.table.get_mut();
        table.ids.shrink_to_fit();
        table.texts.shrink_to_fit();
    }

    pub(crate) fn intern(&self, name: &str) -> NameId {
        self.table.borrow_mut().intern(name)
    }

    /// The name's id, if the module has used it.
    pub(crate) fn get(&self, name: &str) -> Option<NameId> {
        self.table.borrow().ids.get(name).copied()
    }

    pub(crate) fn text(&self, id: NameId) -> Ref<'_, str> {
        Ref::map(self.table.borrow(), |table| &*table.texts[id.0 as usize])
    }

    /// The names the function or arrow at `address` mentions, as for `function`.
    pub(crate) fn at(&self, address: usize) -> Option<Option<&[NameId]>> {
        self.functions.get(&address).map(Option::as_deref)
    }

    /// The names `function` mentions, its own `this` included; `None` outside when it is
    /// not one of the module's own nodes.
    pub(crate) fn function(&self, function: &ast::Function) -> Option<Option<&[NameId]>> {
        self.functions.get(&address(function)).map(Option::as_deref)
    }

    /// The same for an arrow, whose `this` is the enclosing function's.
    pub(crate) fn arrow(&self, arrow: &ast::ArrowExpr) -> Option<Option<&[NameId]>> {
        self.functions.get(&address(arrow)).map(Option::as_deref)
    }
}

/// Reads functions innermost first, so each body is read once: the functions inside it
/// are known by then.
struct Reader(Names);

impl Visit for Reader {
    fn visit_function(&mut self, function: &ast::Function) {
        function.visit_children_with(self);
        let names = Mentions::of(&self.0, |names| names.function_body(function));
        self.0.functions.insert(address(function), names.map(Into::into));
    }

    fn visit_arrow_expr(&mut self, arrow: &ast::ArrowExpr) {
        arrow.visit_children_with(self);
        let names = Mentions::of(&self.0, |names| names.arrow_body(arrow));
        self.0.functions.insert(address(arrow), names.map(Into::into));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Source;
    use std::path::Path;

    /// Compares what was recorded for each function with a scan that knows none of them.
    struct Check<'n> {
        known: &'n Names,
        fresh: Names,
        checked: usize,
    }

    impl Check<'_> {
        fn same(&mut self, known: Option<Option<&[NameId]>>, fresh: Option<Vec<NameId>>) {
            let texts = |names: &Names, ids: &[NameId]| {
                let mut texts: Vec<String> = ids.iter().map(|&id| names.text(id).to_string()).collect();
                texts.sort();
                texts
            };
            let known = known.expect("every function is recorded").map(|ids| texts(self.known, ids));
            assert_eq!(known, fresh.map(|ids| texts(&self.fresh, &ids)));
            self.checked += 1;
        }
    }

    impl Visit for Check<'_> {
        fn visit_function(&mut self, function: &ast::Function) {
            let fresh = Mentions::of(&self.fresh, |names| names.function_body(function));
            self.same(self.known.function(function), fresh);
            function.visit_children_with(self);
        }

        fn visit_arrow_expr(&mut self, arrow: &ast::ArrowExpr) {
            let fresh = Mentions::of(&self.fresh, |names| names.arrow_body(arrow));
            self.same(self.known.arrow(arrow), fresh);
            arrow.visit_children_with(self);
        }
    }

    #[test]
    fn recorded_names_are_what_a_scan_finds() {
        let text = "
            function outer(a, b = () => this.x) {
                const arrow = () => { this.y; return () => [this, a, z]; };
                function inner() { return () => this; }
                for (let i = 0; i < 3; i++) { later(() => i + b); }
                const object = { method() { return super.method; }, [key]: () => new.target };
                // The scan gives up on a class: so does every function around it.
                const holder = () => class { field = () => this; go() { return unseen; } };
                return { arrow, inner, object, holder };
            }
            const top = async () => { await outer(function named() { return named; }); };
        ";
        let source = Source::parse(Path::new("names.js"), text.into(), None, true).expect("it parses");
        let known = Names::of(&source.body);
        let mut check = Check { known: &known, fresh: Names::of(&[]), checked: 0 };
        for item in &source.body {
            item.visit_with(&mut check);
        }
        assert!(check.checked >= 12, "only {} functions were checked", check.checked);
    }

    #[test]
    fn kept_names_get_new_ids() {
        let mut names = Names::of(&[]);
        let mut used = ["b", "this", "a"].map(|name| {
            names.intern("unused");
            names.intern(name)
        });
        names.keep_only(used.iter_mut());
        assert_eq!(used.map(|id| names.text(id).to_string()), ["b", "this", "a"]);
        assert_eq!((used[1], names.get("this"), names.get("a")), (THIS, Some(THIS), Some(used[2])));
        assert_eq!(names.get("unused"), None);
    }

    /// The free names of the first function in `text`.
    fn free(text: &str) -> Option<Vec<String>> {
        let source = Source::parse(Path::new("names.js"), text.into(), None, true).expect("it parses");
        let names = Names::of(&source.body);
        let function = source.body.iter().find_map(|item| match item {
            ast::ModuleItem::Stmt(ast::Stmt::Decl(ast::Decl::Fn(declaration))) => Some(&declaration.function),
            _ => None,
        });
        let found = names.function(function.expect("a function")).expect("recorded")?;
        let mut texts: Vec<String> = found.iter().map(|&id| names.text(id).to_string()).collect();
        texts.sort();
        Some(texts)
    }

    #[test]
    fn only_free_names_are_found() {
        let cases: &[(&str, &[&str])] = &[
            ("function f(a) { var b = a; let c = b; return () => c; }", &[]),
            ("function f(a = x) { var x; return x; }", &["x"]),
            ("function f(a, b = a) { return b; }", &[]),
            // Bound from the array of what was given.
            ("function f(a = b, b) { return a; }", &["%iter_len", "undefined"]),
            ("function f() { { let x; } return x; }", &["x"]),
            ("function f() { { var x; } return x; }", &[]),
            ("function f() { for (let i = 0; i < n; i++) { g(i); } return i; }", &["g", "i", "n"]),
            ("function f() { try { a(); } catch (e) { e; } return e; }", &["a", "e"]),
            ("function f() { switch (x) { case y: let x; } }", &["x", "y"]),
            ("function f() { return function g() { return g; }; }", &[]),
            ("function f() { return class A extends B { m() { return A; } }; }", &["B"]),
            ("function f() { return class { #p = q; m() { return this.#p; } }; }", &["q"]),
            ("function f() { return class { x = a; constructor(a) { a; } }; }", &["a"]),
            ("function f() { return class { static { var s = t; s; } [k]() {} }; }", &["k", "t"]),
            ("function f() { return { get g() { return u; }, set g(v) { v; } }; }", &["u"]),
            ("function f() { return () => this; }", &["this"]),
            ("function f() { return class { x = this; m() { return this; } }; }", &[]),
        ];
        for (text, expected) in cases {
            assert_eq!(free(text).expect("the scan covers it"), *expected, "{text}");
        }
    }
}
