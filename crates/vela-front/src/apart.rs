//! A module's code apart from the program it is in, to be kept for another one (see
//! [cache](crate::lint::repl::cache)). It names its own functions, its globals and what it
//! imports by their names in the module; [Fit] gives them this program's numbers, for most
//! functions when they are first called. What else a program adds to a module (its namespace object, what its
//! `import()`s load, the guard that runs it once) is compiled for each, as its initializer, which
//! then runs the module's own code.

use crate::commonjs::CommonJs;
use crate::lint::repl::cache::{self, Blob};
use crate::modules::Dynamic;
use crate::sources::{FileId, unmarked};
use crate::{Callee, Export, Global, Import, ImportKind, MODULE_BODY, Source, Unit};
use serde::{Deserialize, Serialize};
use rustc_hash::FxHashMap as HashMap;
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
    sources: Vec<usize>,
    defers: Vec<usize>,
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
        let sorted = |names: &rustc_hash::FxHashSet<String>| {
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
        let places = |places: &rustc_hash::FxHashSet<usize>| {
            let mut places: Vec<_> = places.iter().copied().collect();
            places.sort_unstable();
            places
        };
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
            sources: places(&dynamic.sources),
            defers: places(&dynamic.defers),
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
        let mut globals = HashMap::with_capacity_and_hasher(self.globals.len(), Default::default());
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
            sources: self.sources.iter().copied().collect(),
            defers: self.defers.iter().copied().collect(),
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
    /// Read from [Kept::bytes], those with source text are stubs.
    functions: Vec<Function>,
    /// Where the code of each stub ends in `code`.
    ends: Vec<u32>,
    #[serde(skip)]
    code: Blob,
    /// The texts the functions compiled for calls of `Function` are from, by their numbers.
    made: Vec<String>,
    /// Where the file was when its code was made, and is, if that is elsewhere.
    #[serde(skip)]
    moved: Option<(String, String)>,
}

/// What a module's functions are changed by to be a program's.
struct Fit {
    /// What the names of its own functions start with.
    own: String,
    /// The functions it imports, by their names in it.
    imported: HashMap<String, String>,
    /// The numbers of [Kept::cells].
    slots: Vec<u32>,
    text: Arc<str>,
    /// See [Kept::made].
    made: Vec<Arc<str>>,
    file: String,
    moved: Option<(String, String)>,
}

impl Fit {
    /// `None` when the code does not fit the program.
    fn apply(&self, function: &mut Function) -> Option<()> {
        let mut fits = true;
        let mut name = |name: &mut String| {
            if let Some(local) = name.strip_prefix(IMPORTED) {
                match self.imported.get(local) {
                    Some(target) => name.clone_from(target),
                    None => fits = false,
                }
            } else if name.starts_with(OWN) {
                name.replace_range(..=OWN.len(), &self.own);
            }
        };
        let mut missing = false;
        each(function, &mut name, &mut |slot| {
            if *slot >= CELLS {
                match self.slots.get((*slot - CELLS) as usize) {
                    Some(&known) => *slot = known,
                    None => missing = true,
                }
            }
        });
        if let Some((from, to)) = &self.moved {
            cache::moved(std::slice::from_mut(function), from, to);
        }
        let made = crate::made::number(&function.name).filter(|&number| number < self.made.len());
        if let Some(source) = &mut function.source {
            let text = match made {
                Some(number) => &self.made[number],
                None => &self.text,
            };
            source.text = vela_ir::FileText::Shared(text.clone());
        }
        if made.is_some() {
            function.file = function.file.replacen(&format!("({OWN}:"), &format!("({}:", self.file), 1);
        } else if !function.file.is_empty() {
            self.file.clone_into(&mut function.file);
        }
        (fits && !missing).then_some(())
    }
}

/// The code of a module's functions that are stubs, read when they are first called.
pub(crate) struct Stubs {
    fit: Fit,
    code: Blob,
    places: HashMap<String, (u32, u32)>,
}

impl Stubs {
    /// The functions are said to be from `file`.
    pub(crate) fn from_file(&mut self, file: &str) {
        file.clone_into(&mut self.fit.file);
    }

    pub(crate) fn read(&mut self, name: &str) -> Option<Function> {
        let (start, end) = self.places.remove(name)?;
        let mut function = postcard::from_bytes(self.code.get().get(start as usize..end as usize)?).ok()?;
        self.fit.apply(&mut function)?;
        Some(function)
    }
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
        made: std::mem::take(&mut unit.made)
            .into_iter()
            .enumerate()
            .map(|(number, made)| Unit { id: crate::made::id(OWN, number as u32), ..made })
            .collect(),
        reassigned_fns: unit
            .reassigned_fns
            .iter()
            .map(|(local, ..)| (local.clone(), crate::reassigned(OWN, local), globals[local].slot))
            .collect(),
        globals,
        source: {
            let mut source = std::mem::take(&mut unit.source);
            source.made.unit = OWN.into();
            source
        },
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
        let mut places = HashMap::default();
        let mut used = Vec::new();
        for function in &mut functions {
            // Which file it is, [Fit] says: a long path for each function would be much of a pack.
            // One of a `Function` text says where its call is, which has the name already.
            if !function.file.is_empty() && crate::made::number(&function.name).is_none() {
                OWN.clone_into(&mut function.file);
            }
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
        let made = unit.made.iter().map(|made| made.source.text.to_string()).collect();
        Self { declared, links, cells: used, functions, ends: Vec::new(), code: Blob::default(), made, moved: None }
    }

    /// It for another run: the length of what is read at once, that, and the code of the
    /// functions that have source text.
    pub(crate) fn bytes(&self) -> postcard::Result<Vec<u8>> {
        let (mut code, mut ends) = (Vec::new(), Vec::new());
        let mut functions = Vec::with_capacity(self.functions.len());
        for function in &self.functions {
            if function.source.is_none() {
                functions.push(function.clone());
                continue;
            }
            code = postcard::to_extend(function, code)?;
            ends.push(code.len() as u32);
            functions.push(Function {
                name: function.name.clone(),
                display: function.display.clone(),
                file: function.file.clone(),
                js_name: function.js_name.clone(),
                source: function.source.clone(),
                names: Vec::new(),
                global_names: Vec::new(),
                blocks: Vec::new(),
                type_slots: Vec::new(),
                ..*function
            });
        }
        let Self { declared, links, cells, made, .. } = self;
        let first = postcard::to_stdvec(&(declared, links, cells, functions, ends, made))?;
        Ok([&(first.len() as u32).to_le_bytes(), &first[..], &code].concat())
    }

    pub(crate) fn read(bytes: &Blob) -> Option<Self> {
        let (length, rest) = bytes.get().split_first_chunk()?;
        let length = u32::from_le_bytes(*length) as usize;
        let kept = postcard::from_bytes(rest.get(..length)?).ok()?;
        Some(Self { code: bytes.after(4 + length), ..kept })
    }

    /// Its functions in the program `unit` is linked in, said to be from `file`, and the code
    /// of those that are stubs. `None` when its code does not fit there: a name it imports has
    /// become something else.
    pub(crate) fn functions(self, unit: &Unit, file: &str) -> Option<(Vec<Function>, Option<Stubs>)> {
        if self.links.len() != self.declared.imports.iter().filter(|(local, ..)| Link::of(unit, local).is_some()).count()
            || self.links.iter().any(|(local, link)| Link::of(unit, local).as_ref() != Some(link))
        {
            return None;
        }
        let imported = self.links.iter().filter_map(|(local, _)| match unit.symbols.get(local) {
            Some(Callee::Local(target)) => Some((local.clone(), target.clone())),
            _ => None,
        });
        let fit = Fit {
            own: format!("{}:", unit.id),
            imported: imported.collect(),
            slots: self.cells.iter().map(|name| Some(unit.globals.get(name)?.slot)).collect::<Option<_>>()?,
            text: unit.source.text.clone(),
            made: self.made.iter().map(|text| text.as_str().into()).collect(),
            file: file.to_owned(),
            moved: self.moved,
        };
        let mut functions = self.functions;
        let mut places = HashMap::with_capacity_and_hasher(self.ends.len(), Default::default());
        let mut ends = self.ends.iter();
        let mut start = 0;
        for function in &mut functions {
            fit.apply(function)?;
            if function.blocks.is_empty() {
                let end = *ends.next()?;
                places.insert(function.name.clone(), (start, end));
                start = end;
            }
        }
        let stubs = (!places.is_empty()).then(|| Stubs { fit, code: self.code, places });
        Some((functions, stubs))
    }

    /// See [cache::moved].
    pub(crate) fn moved(&mut self, from: &str, to: &str) {
        self.moved = Some((from.to_owned(), to.to_owned()));
    }

    /// The function that runs the module's own code, in module `id`.
    pub(crate) fn body(id: &str) -> String {
        format!("{id}:{MODULE_BODY}")
    }
}
