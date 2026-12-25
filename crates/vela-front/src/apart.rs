//! A module's code apart from the program it is in, to be kept for another one (see
//! [cache](crate::lint::repl::cache)). It names its own functions, its globals and what it
//! imports by their names in the module; [Kept::functions] gives them this program's numbers,
//! before anything runs. What else a program adds to a module (its namespace object, what its
//! `import()`s load, the guard that runs it once) is compiled for each, as its initializer, which
//! then runs the module's own code.

use crate::commonjs::CommonJs;
use crate::lint::repl::cache;
use crate::modules::Dynamic;
use crate::sources::{FileId, unmarked};
use crate::{Callee, Export, Global, Import, ImportKind, MODULE_BODY, Source, Unit};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use swc_common::DUMMY_SP;
use vela_ir::{Function, Op};

/// The prefix of the module's own functions, as `3:` is of the program's module 3.
pub(crate) const OWN: &str = "~";
/// What a function it imports is called: this and its name in the module.
const IMPORTED: &str = "~>";
/// Its globals are numbered from here, by their places in [Kept::cells].
const CELLS: u32 = 1 << 31;

/// What [Compiler::add](crate::Compiler) knows of a module once it is parsed, before anything
/// is resolved: nothing in it depends on another file.
#[derive(Clone, Default, Serialize, Deserialize)]
pub(crate) struct Declared {
    typescript: bool,
    wants_prelude: bool,
    top_level_await: bool,
    sloppy: bool,
    evaluated: bool,
    /// Its functions, each by the name it has in the module.
    functions: Vec<String>,
    /// Its globals in the order of their numbers, and whether each changes and is a `var`.
    globals: Vec<(String, bool, bool)>,
    /// Those that are functions assigned to.
    reassigned: Vec<String>,
    /// Each name it imports, from where, and as what (`None`: the namespace).
    imports: Vec<(String, String, Option<String>)>,
    exports: Vec<(String, Exported)>,
    stars: Vec<String>,
    requests: Vec<String>,
    lazy: Vec<String>,
    json: Vec<String>,
    created_requires: Option<Vec<String>>,
    /// See [Dynamic].
    dynamic: Vec<Option<String>>,
    dynamic_json: Vec<String>,
    meta: bool,
    resolves: Vec<String>,
    patterns: Vec<(usize, Vec<String>)>,
    /// Of a CommonJS module, its `require`s, exports and re-exports.
    commonjs: Option<(Vec<String>, Vec<String>, Vec<String>)>,
}

#[derive(Clone, Serialize, Deserialize)]
enum Exported {
    Local(String),
    From { specifier: String, name: String },
    Namespace(String),
}

impl Declared {
    /// Of `unit`, just declared; `vars`: the program's `var` globals.
    pub(crate) fn of(unit: &Unit, dynamic: &Dynamic, vars: &[u32]) -> Self {
        let sorted = |names: &std::collections::HashSet<String>| {
            let mut names: Vec<String> = names.iter().cloned().collect();
            names.sort_unstable();
            names
        };
        let names = |list: &[(String, swc_common::Span)]| list.iter().map(|(name, _)| name.clone()).collect::<Vec<_>>();
        let mut globals: Vec<_> = unit.globals.iter().collect();
        globals.sort_unstable_by_key(|(_, global)| global.slot);
        let mut functions: Vec<String> = unit.symbols.keys().cloned().collect();
        functions.sort_unstable();
        let mut imports: Vec<_> = unit
            .imports
            .iter()
            .map(|(local, import)| {
                let name = match &import.kind {
                    ImportKind::Name(name) => Some(name.clone()),
                    ImportKind::Namespace => None,
                };
                (local.clone(), import.specifier.clone(), name)
            })
            .collect();
        imports.sort_unstable();
        let mut exports: Vec<_> = unit
            .exports
            .iter()
            .map(|(name, (export, _))| {
                let export = match export {
                    Export::Local(local) => Exported::Local(local.clone()),
                    Export::From { specifier, name } => Exported::From { specifier: specifier.clone(), name: name.clone() },
                    Export::Namespace(specifier) => Exported::Namespace(specifier.clone()),
                };
                (name.clone(), export)
            })
            .collect();
        exports.sort_unstable_by(|(a, _), (b, _)| a.cmp(b));
        let mut patterns: Vec<_> = dynamic.patterns.iter().map(|(&at, parts)| (at, parts.clone())).collect();
        patterns.sort_unstable();
        Self {
            typescript: unit.source.typescript,
            wants_prelude: unit.source.wants_prelude,
            top_level_await: unit.source.top_level_await,
            sloppy: unit.source.sloppy,
            evaluated: unit.source.evaluated,
            functions,
            globals: globals.into_iter().map(|(name, global)| (name.clone(), global.mutable, vars.contains(&global.slot))).collect(),
            reassigned: unit.reassigned_fns.iter().map(|(local, ..)| local.clone()).collect(),
            imports,
            exports,
            stars: unit.stars.clone(),
            requests: names(&unit.requests),
            lazy: sorted(&unit.lazy),
            json: sorted(&unit.json),
            created_requires: unit.created_requires.clone(),
            dynamic: dynamic.imports.iter().map(|(specifier, _)| specifier.clone()).collect(),
            dynamic_json: dynamic.json.clone(),
            meta: dynamic.meta.is_some(),
            resolves: dynamic.resolves.clone(),
            patterns,
            commonjs: unit.commonjs.as_ref().map(|info| (names(&info.requires), info.names.clone(), info.reexports.clone())),
        }
    }

    pub(crate) fn typescript(&self) -> bool {
        self.typescript
    }

    /// The module as it was when it was declared, but with no code: numbered `id`, its
    /// globals from `next_global` on.
    pub(crate) fn unit(&self, id: String, path: &Path, text: Arc<str>, file: FileId, next_global: &mut u32, vars: &mut Vec<u32>) -> (Unit, Dynamic) {
        let spanned = |names: &[String]| names.iter().map(|name| (name.clone(), DUMMY_SP)).collect::<Vec<_>>();
        let mut globals = HashMap::with_capacity(self.globals.len());
        for (name, mutable, var) in &self.globals {
            let slot = *next_global;
            *next_global += 1;
            if *var {
                vars.push(slot);
            }
            globals.insert(name.clone(), Global { slot, mutable: *mutable });
        }
        let imports = self.imports.iter().map(|(local, specifier, name)| {
            let kind = name.clone().map_or(ImportKind::Namespace, ImportKind::Name);
            (local.clone(), Import { specifier: specifier.clone(), kind, span: DUMMY_SP })
        });
        let exports = self.exports.iter().map(|(name, export)| {
            let export = match export {
                Exported::Local(local) => Export::Local(local.clone()),
                Exported::From { specifier, name } => Export::From { specifier: specifier.clone(), name: name.clone() },
                Exported::Namespace(specifier) => Export::Namespace(specifier.clone()),
            };
            (name.clone(), (export, DUMMY_SP))
        });
        let unit = Unit {
            symbols: self.functions.iter().map(|name| (name.clone(), Callee::Local(format!("{id}:{name}")))).collect(),
            reassigned_fns: self.reassigned.iter().map(|name| (name.clone(), crate::reassigned(&id, name), globals[name].slot)).collect(),
            globals,
            imports: imports.collect(),
            exports: exports.collect(),
            stars: self.stars.clone(),
            requests: spanned(&self.requests),
            lazy: self.lazy.iter().cloned().collect(),
            json: self.json.iter().cloned().collect(),
            created_requires: self.created_requires.clone(),
            commonjs: self.commonjs.as_ref().map(|(requires, names, reexports)| CommonJs {
                requires: spanned(requires),
                names: names.clone(),
                reexports: reexports.clone(),
            }),
            source: Source {
                name: path.display().to_string(),
                text: unmarked(text),
                file,
                typescript: self.typescript,
                wants_prelude: self.wants_prelude,
                commonjs: self.commonjs.is_some(),
                top_level_await: self.top_level_await,
                imports: !self.dynamic.is_empty() || self.meta,
                sloppy: self.sloppy,
                evaluated: self.evaluated,
                ..Source::default()
            },
            id,
            ..Unit::default()
        };
        let dynamic = Dynamic {
            imports: self.dynamic.iter().map(|specifier| (specifier.clone(), DUMMY_SP)).collect(),
            json: self.dynamic_json.clone(),
            meta: self.meta.then_some(DUMMY_SP),
            resolves: self.resolves.clone(),
            patterns: self.patterns.iter().cloned().collect(),
        };
        (unit, dynamic)
    }
}

/// What a name the module imports is in a program: its code differs by that, and by no more.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
enum Link {
    Function,
    Global,
    /// A host's function, and whether the module also has it as a value.
    Host { module: String, export: String, value: bool },
}

impl Link {
    fn of(unit: &Unit, local: &str) -> Option<Self> {
        match unit.symbols.get(local) {
            Some(Callee::Local(_)) => Some(Link::Function),
            Some(Callee::Host { module, export }) => Some(Link::Host {
                module: module.clone(),
                export: export.clone(),
                value: unit.globals.contains_key(&format!("%host_value:{local}")),
            }),
            None => unit.globals.contains_key(local).then_some(Link::Global),
        }
    }
}

/// A module's code, and what it was made with.
#[derive(Serialize, Deserialize)]
pub(crate) struct Kept {
    pub(crate) declared: Declared,
    links: Vec<(String, Link)>,
    /// The names of the globals its functions use.
    cells: Vec<String>,
    functions: Vec<Function>,
}

/// How a module's code is to be compiled, when it is to be kept or was.
pub(crate) enum Apart {
    /// Compiled now, and kept under this key: the last so many items of its body.
    Keep { key: cache::Key, around: u64, items: usize, declared: Box<Declared> },
    Kept(Box<Kept>),
}

/// `unit`, linked, with the names its code is kept under in place of the program's, and its
/// globals' names in the order they are numbered.
pub(crate) fn renamed(unit: &mut Unit) -> (Unit, Vec<String>) {
    let own = format!("{}:", unit.id);
    let symbols = unit.symbols.iter().map(|(local, callee)| {
        let callee = match callee {
            Callee::Local(name) => Callee::Local(match name.strip_prefix(&own) {
                Some(rest) if !unit.imports.contains_key(local) => format!("{OWN}:{rest}"),
                _ => format!("{IMPORTED}{local}"),
            }),
            host => host.clone(),
        };
        (local.clone(), callee)
    });
    let mut cells: Vec<String> = unit.globals.keys().cloned().collect();
    cells.sort_unstable();
    let globals: HashMap<String, Global> = cells
        .iter()
        .enumerate()
        .map(|(at, name)| (name.clone(), Global { slot: CELLS + at as u32, mutable: unit.globals[name].mutable }))
        .collect();
    let renamed = Unit {
        id: OWN.into(),
        symbols: symbols.collect(),
        reassigned_fns: unit
            .reassigned_fns
            .iter()
            .map(|(local, ..)| (local.clone(), crate::reassigned(OWN, local), globals[local].slot))
            .collect(),
        globals,
        source: std::mem::take(&mut unit.source),
        ..Unit::default()
    };
    (renamed, cells)
}

/// Calls `name` with each function name in `function`, and `cell` with each global.
fn each(function: &mut Function, name: &mut impl FnMut(&mut String), cell: &mut impl FnMut(&mut u32)) {
    name(&mut function.name);
    for (slot, _) in &mut function.global_names {
        cell(slot);
    }
    for instruction in function.blocks.iter_mut().flat_map(|block| &mut block.instructions) {
        match &mut instruction.op {
            Op::Call { function, .. } | Op::Closure { function, .. } => name(function),
            Op::GlobalGet(slot) | Op::GlobalSet(slot, _) | Op::GlobalInit(slot, _) => cell(slot),
            _ => {}
        }
    }
}

impl Kept {
    /// The code of `unit`, whose globals `cells` are, compiled under the names of [renamed].
    pub(crate) fn new(declared: Declared, unit: &Unit, cells: Vec<String>, mut functions: Vec<Function>) -> Self {
        // Only the globals it uses, numbered as they come.
        let mut places = HashMap::new();
        let mut used = Vec::new();
        for function in &mut functions {
            each(function, &mut |_| {}, &mut |slot| {
                if *slot >= CELLS {
                    let at = (*slot - CELLS) as usize;
                    *slot = *places.entry(at).or_insert_with(|| {
                        used.push(cells[at].clone());
                        CELLS + used.len() as u32 - 1
                    });
                }
            });
        }
        let links = declared.imports.iter().filter_map(|(local, ..)| Some((local.clone(), Link::of(unit, local)?))).collect();
        Self { declared, links, cells: used, functions }
    }

    /// Its functions in the program `unit` is linked in, said to be from `file`. `None` when its
    /// code does not fit there: a name it imports has become something else.
    pub(crate) fn functions(self, unit: &Unit, file: &str) -> Option<Vec<Function>> {
        if self.links.len() != self.declared.imports.iter().filter(|(local, ..)| Link::of(unit, local).is_some()).count()
            || self.links.iter().any(|(local, link)| Link::of(unit, local).as_ref() != Some(link))
        {
            return None;
        }
        let slots: Vec<u32> = self.cells.iter().map(|name| Some(unit.globals.get(name)?.slot)).collect::<Option<_>>()?;
        let mut fits = true;
        let mut functions = self.functions;
        let own = format!("{}:", unit.id);
        for function in &mut functions {
            let mut name = |name: &mut String| {
                if let Some(local) = name.strip_prefix(IMPORTED) {
                    match unit.symbols.get(local) {
                        Some(Callee::Local(target)) => name.clone_from(target),
                        _ => fits = false,
                    }
                } else if name.starts_with(OWN) {
                    name.replace_range(..=OWN.len(), &own);
                }
            };
            let mut missing = false;
            each(function, &mut name, &mut |slot| {
                if *slot >= CELLS {
                    match slots.get((*slot - CELLS) as usize) {
                        Some(&known) => *slot = known,
                        None => missing = true,
                    }
                }
            });
            if missing {
                return None;
            }
            if let Some(source) = &mut function.source {
                source.text = vela_ir::FileText::Shared(unit.source.text.clone());
            }
            if !function.file.is_empty() {
                file.clone_into(&mut function.file);
            }
        }
        fits.then_some(functions)
    }

    /// See [cache::moved].
    pub(crate) fn moved(&mut self, from: &str, to: &str) {
        cache::moved(&mut self.functions, from, to);
    }

    /// The function that runs the module's own code, in module `id`.
    pub(crate) fn body(id: &str) -> String {
        format!("{id}:{MODULE_BODY}")
    }
}
