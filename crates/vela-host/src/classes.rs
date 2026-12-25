//! Shared metadata for ambient declarations, runtime class wrappers and their
//! Rust exports. Validate the full inheritance graph before publishing a class.
use super::*;

/// What a class member is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MemberKind {
    /// `new C(...)`: its export takes the new object first.
    Constructor,
    /// A method of the instances: its export takes `this` first.
    Method,
    /// A method of the class.
    Static,
    /// `get name()`: its export takes `this`.
    Getter,
    /// `set name(value)`: its export takes `this` and the value.
    Setter,
    Field,
    FieldSetter,
    Constant,
}

/// One member of a host class: see [Methods].
pub struct Member {
    kind: MemberKind,
    name: &'static str,
    export: Export,
    flags: Flags,
}

impl Member {
    pub fn new(kind: MemberKind, name: &'static str, export: Export) -> Member {
        Member {
            kind,
            name,
            export,
            flags: Flags::default(),
        }
    }
    #[doc(hidden)]
    pub fn modifiers(mut self, protected: bool, optional: bool, rest: bool) -> Self {
        self.flags = Flags {
            protected,
            optional,
            rest,
            ..Flags::default()
        };
        self
    }
}

/// A class as declared and as its module's source defines it.
pub(super) struct ClassInfo {
    contracts: Vec<ContractInfo>,
    base: Option<&'static str>,
    interfaces: Vec<&'static str>,
    name: String,
    doc: &'static str,
    members: Vec<MemberInfo>,
}

#[derive(Clone)]
struct MemberInfo {
    flags: Flags,
    symbolic: Symbolic,
    kind: MemberKind,
    name: &'static str,
    /// The export that does the work.
    export: String,
    /// Names of the parameters, `this` left out.
    params: Vec<String>,
    /// The parameters' types and the result's (`this` first unless static).
    signature: fn(&mut Declarations) -> (Vec<String>, String),
    asynchronous: bool,
    doc: &'static str,
}

#[derive(Default, Clone, Copy)]
struct Flags {
    protected: bool,
    optional: bool,
    rest: bool,
    overrides: bool,
}

/// A trait instantiated for one particular host type.
#[doc(hidden)]
pub struct Contract {
    pub id: &'static str,
    pub name: &'static str,
    pub doc: &'static str,
    pub base: bool,
    pub parents: Vec<Contract>,
    pub methods: Vec<ContractMethod>,
    pub arguments: Vec<TypeArgument>,
}

#[doc(hidden)]
pub struct ContractMethod {
    pub implementation: Member,
    pub default: Option<Member>,
    pub overridden: bool,
    pub symbolic: Symbolic,
}

type TypeArgument = (&'static str, fn(&mut Declarations) -> String);
type Symbolic = &'static [(usize, &'static str)];

struct ContractInfo {
    arguments: Vec<TypeArgument>,
    id: &'static str,
    name: &'static str,
    doc: &'static str,
    base: bool,
    parent: Option<&'static str>,
    interfaces: Vec<&'static str>,
    members: Vec<(MemberInfo, bool)>,
}

use MemberKind::*;

impl MemberKind {
    fn static_side(self) -> bool {
        matches!(self, Static | Constant)
    }
}

impl MemberInfo {
    fn declare(&self, out: &mut String, d: &mut Declarations, abstract_member: bool, siblings: &[Self]) {
        let name = self.name;
        if name.starts_with('#') {
            return;
        }
        let (mut types, mut result) = (self.signature)(d);
        for &(position, ty) in self.symbolic {
            if position == usize::MAX {
                result = ty.into();
            } else {
                types[position + 1] = ty.into();
            }
        }
        let types = types.iter().skip(usize::from(!self.kind.static_side()));
        let params = self
            .params
            .iter()
            .zip(types)
            .enumerate()
            .map(|(i, (n, t))| {
                let last = i + 1 == self.params.len();
                let dots = if last && self.flags.rest { "..." } else { "" };
                let optional = if last && self.flags.optional { "?" } else { "" };
                format!("{dots}{n}{optional}: {t}")
            })
            .collect::<Vec<_>>()
            .join(", ");
        let result = if self.asynchronous {
            format!("Promise<{result}>")
        } else {
            result
        };
        let access = if self.flags.protected { "protected " } else { "" };
        let modifier = if abstract_member {
            "abstract "
        } else if self.flags.overrides {
            "override "
        } else {
            ""
        };
        let line = match self.kind {
            Constructor => format!("constructor({params});"),
            Method => format!("{name}({params}): {result};"),
            Static => format!("static {name}({params}): {result};"),
            Constant => format!("static readonly {name}: {result};"),
            Getter => format!("get {name}(): {result};"),
            Setter => format!("set {name}({params});"),
            Field => match siblings.iter().find(|m| m.name == name && m.kind == FieldSetter) {
                None => format!("readonly {name}: {result};"),
                Some(setter) if (setter.signature)(d).0[1] != result => format!("get {name}(): {result};"),
                _ => format!("{name}: {result};"),
            },
            FieldSetter => {
                if siblings
                    .iter()
                    .any(|m| m.name == name && m.kind == Field && (m.signature)(d).1 == (self.signature)(d).0[1])
                {
                    return;
                }
                format!("set {name}({params});")
            }
        };
        write_doc(out, self.doc, "    ");
        writeln!(out, "    {access}{modifier}{line}").unwrap();
    }

    fn wrapper(&self) -> (String, String) {
        let args = (0..self.params.len()).map(|i| format!("a{i}")).collect::<Vec<_>>();
        let params = args
            .iter()
            .enumerate()
            .map(|(i, a)| {
                if self.flags.rest && i + 1 == args.len() {
                    format!("...{a}: unknown[]")
                } else {
                    format!("{a}?: unknown")
                }
            })
            .collect::<Vec<_>>()
            .join(", ");
        let mut call = vec![];
        if !self.kind.static_side() {
            call.push("this".to_owned());
        }
        call.extend(args);
        let name = self.name;
        let head = match self.kind {
            Constructor => format!("constructor({params})"),
            Method => format!("{name}({params})"),
            Static => format!("static {name}({params})"),
            Constant => format!("static get {name}()"),
            Getter | Field => format!("get {name}()"),
            Setter | FieldSetter => format!("set {name}(a0: unknown)"),
        };
        (head, call.join(", "))
    }
}

fn heritage(base: Option<&str>, interfaces: &[&str], interface: bool) -> String {
    let mut text = base.map(|b| format!(" extends {b}")).unwrap_or_default();
    if !interfaces.is_empty() {
        text.push_str(if interface { " extends " } else { " implements " });
        text.push_str(&interfaces.join(", "));
    }
    text
}

impl ClassInfo {
    /// Whether `name` is this class's or one of its contracts'.
    pub(super) fn declares(&self, name: &str) -> bool {
        self.name == name || self.contracts.iter().any(|contract| contract.name == name)
    }

    pub(super) fn declare(&self, out: &mut String, d: &mut Declarations) {
        write_doc(out, self.doc, "  ");
        let mut concrete = |name: &str| {
            let contract = self.contracts.iter().find(|c| c.name == name).unwrap();
            let args = contract.arguments.iter().map(|(_, ty)| ty(d)).collect::<Vec<_>>();
            if args.is_empty() {
                name.to_owned()
            } else {
                format!("{name}<{}>", args.join(", "))
            }
        };
        let base = self.base.map(&mut concrete);
        let interfaces = self.interfaces.iter().map(|name| concrete(name)).collect::<Vec<_>>();
        let interfaces = interfaces.iter().map(String::as_str).collect::<Vec<_>>();
        writeln!(
            out,
            "  export class {}{} {{",
            self.name,
            heritage(base.as_deref(), &interfaces, false)
        )
        .unwrap();
        if !self.members.iter().any(|m| m.kind == Constructor) {
            writeln!(out, "    private constructor();").unwrap();
        }
        if self.members.iter().any(|m| m.name.starts_with('#')) {
            writeln!(out, "    #private;").unwrap();
        }
        for m in &self.members {
            m.declare(out, d, false, &self.members);
        }
        writeln!(out, "  }}").unwrap();
    }
    fn template(&self) -> bool {
        self.members
            .iter()
            .any(|m| !m.kind.static_side() && (m.name.starts_with('#') || m.kind == Field))
    }

    pub(super) fn source(&self, out: &mut String) {
        let template = self.template();
        let name = &self.name;
        let fields = self
            .members
            .iter()
            .filter(|m| m.kind == Field && !m.name.starts_with('#'))
            .collect::<Vec<_>>();
        if template {
            writeln!(out, "const ${name}$template = {{}};").unwrap();
        }
        for m in &fields {
            let field = m.name;
            let setter = self
                .members
                .iter()
                .find(|s| s.kind == FieldSetter && s.name == field)
                .map(|s| format!(", set(value: unknown) {{ {}(this, value); }}", s.export))
                .unwrap_or_default();
            writeln!(
                out,
                "const ${name}$field${field} = {{ enumerable: true, get() {{ return {}(this); }}{setter} }};",
                m.export
            )
            .unwrap();
        }
        writeln!(out, "export class {name}{} {{", heritage(self.base, &[], false)).unwrap();
        let constructor = self.members.iter().find(|m| m.kind == Constructor);
        let (head, args) = constructor
            .map(MemberInfo::wrapper)
            .unwrap_or_else(|| ("constructor()".into(), String::new()));
        writeln!(out, "  {head} {{").unwrap();
        if self.base.is_some() {
            writeln!(out, "    super($velaBase);").unwrap();
        }
        for m in fields {
            let field = m.name;
            writeln!(
                out,
                "    Object.defineProperty(this, {}, ${name}$field${field});",
                quote(field)
            )
            .unwrap();
        }
        if template {
            writeln!(out, "    if (arguments[0] === ${name}$template) return;").unwrap();
        }
        if let Some(m) = constructor {
            writeln!(out, "    {}({args});", m.export).unwrap();
        } else {
            writeln!(out, "    throw new TypeError(\"Illegal constructor\");").unwrap();
        }
        writeln!(out, "  }}").unwrap();
        for m in &self.members {
            if m.kind == Constructor || (matches!(m.kind, Field | FieldSetter) && !m.name.starts_with('#')) {
                continue;
            }
            let (head, args) = m.wrapper();
            let prefix = if matches!(m.kind, Setter | FieldSetter) {
                ""
            } else {
                "return "
            };
            writeln!(out, "  {head} {{ {prefix}{}({args}); }}", m.export).unwrap();
        }
        if template {
            writeln!(out, "}}\n${name}$init(new {name}(${name}$template));").unwrap();
        } else {
            writeln!(out, "}}\n${name}$init({name}.prototype);").unwrap();
        }
    }
}

fn unique(classes: &[ClassInfo]) -> impl Iterator<Item = &ContractInfo> {
    let mut seen = BTreeSet::new();
    classes
        .iter()
        .flat_map(|c| &c.contracts)
        .filter(move |c| seen.insert(c.id))
}

pub(super) fn contracts(out: &mut String, classes: &[ClassInfo], d: &mut Declarations) {
    for c in unique(classes) {
        write_doc(out, c.doc, "  ");
        let kind = if c.base { "abstract class" } else { "interface" };
        let args = c.arguments.iter().map(|(name, _)| *name).collect::<Vec<_>>();
        let params = if args.is_empty() {
            String::new()
        } else {
            format!("<{}>", args.join(", "))
        };
        writeln!(
            out,
            "  export {kind} {}{params}{} {{",
            c.name,
            heritage(c.parent, &c.interfaces, !c.base)
        )
        .unwrap();
        if c.base {
            writeln!(out, "    protected constructor();").unwrap();
        }
        // Abstract bases must declare the interface requirements they leave to subclasses.
        if c.base {
            let mut pending = c.interfaces.clone();
            let mut seen = BTreeSet::new();
            while let Some(name) = pending.pop() {
                if !seen.insert(name) {
                    continue;
                }
                if let Some(parent) = unique(classes).find(|p| p.name == name) {
                    pending.extend(&parent.interfaces);
                    for (m, _) in &parent.members {
                        m.declare(out, d, true, &[]);
                    }
                }
            }
        }
        for (m, default) in &c.members {
            m.declare(out, d, c.base && !default, &[]);
        }
        writeln!(out, "  }}").unwrap();
    }
}

/// Each concrete registration has a monomorphized Rust default. Keep the JS
/// method on the shared base and select the matching host receiver at call time.
pub(super) fn bases(out: &mut String, classes: &[ClassInfo]) {
    let mut first = true;
    for c in unique(classes).filter(|c| c.base) {
        if first {
            writeln!(out, "const $velaBase = {{}};").unwrap();
            first = false;
        }
        writeln!(out, "export class {}{} {{", c.name, heritage(c.parent, &[], false)).unwrap();
        let parent = if c.parent.is_some() { "super(token); " } else { "" };
        writeln!(out,"  constructor(token: unknown) {{ {parent}if (token !== $velaBase) throw new TypeError(\"Illegal constructor\"); }}").unwrap();
        for (index, (m, default)) in c.members.iter().enumerate() {
            if !default {
                continue;
            }
            let (head, args) = m.wrapper();
            writeln!(out, "  {head} {{").unwrap();
            for class in classes {
                if let Some(contract) = class.contracts.iter().find(|other| other.id == c.id) {
                    let target = &contract.members[index].0.export;
                    writeln!(out, "    if (this instanceof {}) return {target}({args});", class.name).unwrap();
                }
            }
            writeln!(out, "    throw new TypeError(\"Illegal invocation\");\n  }}").unwrap();
        }
        writeln!(out, "}}").unwrap();
    }
}

pub(super) fn validate_binding(name: &str) -> Result<(), RegistrationError> {
    validate(name)?;
    if matches!(
        name,
        "Object"
            | "TypeError"
            | "arguments"
            | "eval"
            | "await"
            | "break"
            | "case"
            | "catch"
            | "class"
            | "const"
            | "continue"
            | "debugger"
            | "default"
            | "delete"
            | "do"
            | "else"
            | "enum"
            | "export"
            | "extends"
            | "false"
            | "finally"
            | "for"
            | "function"
            | "if"
            | "implements"
            | "import"
            | "in"
            | "instanceof"
            | "interface"
            | "let"
            | "new"
            | "null"
            | "package"
            | "private"
            | "protected"
            | "public"
            | "return"
            | "static"
            | "super"
            | "switch"
            | "this"
            | "throw"
            | "true"
            | "try"
            | "typeof"
            | "var"
            | "void"
            | "while"
            | "with"
            | "yield"
    ) {
        return Err(RegistrationError(format!("reserved class or contract name {name}")));
    }
    Ok(())
}

fn validate(name: &str) -> Result<(), RegistrationError> {
    if !is_identifier(name) || name == "$velaBase" {
        return Err(RegistrationError(format!(
            "invalid class or member identifier {name:?}"
        )));
    }
    Ok(())
}

impl ClassInfo {
    fn bind(&self, mut m: Member, exports: &mut Vec<Export>) -> MemberInfo {
        let name = format!("${}$member{}", self.name, exports.len());
        m.export.name = name.clone();
        let info = MemberInfo {
            symbolic: &[],
            flags: m.flags,
            kind: m.kind,
            name: m.name,
            export: name,
            params: m
                .export
                .names
                .iter()
                .skip(usize::from(!m.kind.static_side()))
                .map(|s| s.to_string())
                .collect(),
            signature: m.export.signature,
            asynchronous: matches!(m.export.call, Call::Async(_)),
            doc: m.export.doc,
        };
        exports.push(m.export.hidden());
        info
    }

    fn collect(&mut self, contract: Contract, exports: &mut Vec<Export>) -> Result<(), RegistrationError> {
        if self.contracts.iter().any(|c| c.id == contract.id) {
            return Ok(());
        }
        validate_binding(contract.name)?;
        let mut parent = None;
        let mut interfaces = vec![];
        for p in contract.parents {
            if !p.arguments.is_empty() {
                return Err(RegistrationError(format!(
                    "generic parent {} requires explicit type forwarding",
                    p.name
                )));
            }
            if p.base {
                if !contract.base || parent.replace(p.name).is_some() {
                    return Err(RegistrationError("expected a single abstract parent".into()));
                }
            } else {
                interfaces.push(p.name);
            }
            self.collect(p, exports)?;
        }
        let mut members = vec![];
        for ContractMethod {
            mut implementation,
            default,
            overridden,
            symbolic,
        } in contract.methods
        {
            if let Some(body) = default {
                let mut info = self.bind(body, exports);
                info.symbolic = symbolic;
                members.push((info, true));
                if overridden {
                    implementation.flags.overrides = true;
                    let info = self.bind(implementation, exports);
                    self.members.push(info);
                }
            } else {
                let info = self.bind(implementation, exports);
                members.push((
                    MemberInfo {
                        symbolic,
                        ..info.clone()
                    },
                    false,
                ));
                self.members.push(info);
            }
        }
        self.contracts.push(ContractInfo {
            arguments: contract.arguments,
            id: contract.id,
            name: contract.name,
            doc: contract.doc,
            base: contract.base,
            parent,
            interfaces,
            members,
        });
        Ok(())
    }

    fn finish(&mut self, others: &[ClassInfo]) -> Result<(), RegistrationError> {
        let mut names = BTreeSet::from([self.name.as_str()]);
        for c in &self.contracts {
            if !names.insert(c.name)
                || others
                    .iter()
                    .any(|o| o.name == c.name || o.contracts.iter().any(|p| p.name == c.name && p.id != c.id))
            {
                return Err(RegistrationError(format!("conflicting contract {}", c.name)));
            }
            if !self
                .contracts
                .iter()
                .any(|other| other.parent == Some(c.name) || other.interfaces.contains(&c.name))
            {
                if c.base {
                    if self.base.replace(c.name).is_some() {
                        return Err(RegistrationError("multiple abstract bases".into()));
                    }
                } else {
                    self.interfaces.push(c.name);
                }
            }
        }
        let mut used = BTreeMap::new();
        for m in self.members.iter().filter(|m| !m.flags.overrides).chain(
            self.contracts
                .iter()
                .flat_map(|c| c.members.iter().filter(|(_, default)| *default).map(|(m, _)| m)),
        ) {
            let name = if m.kind == Constructor { "constructor" } else { m.name };
            validate(name.strip_prefix('#').unwrap_or(name))?;
            if (m.kind != Constructor && matches!(name, "constructor" | "#constructor"))
                || (m.kind.static_side() && name == "prototype")
            {
                return Err(RegistrationError(format!("reserved member {name}")));
            }
            let key = (m.kind.static_side() && !name.starts_with('#'), name);
            if m.params.iter().collect::<BTreeSet<_>>().len() != m.params.len() {
                return Err(RegistrationError(format!(
                    "duplicate parameter in {}.{name}",
                    self.name
                )));
            }
            if let Some((prev, protected, static_side)) =
                used.insert(key, (m.kind, m.flags.protected, m.kind.static_side()))
            {
                if static_side != m.kind.static_side()
                    || protected != m.flags.protected
                    || !matches!(
                        (prev, m.kind),
                        (Getter, Setter) | (Setter, Getter) | (Field, FieldSetter)
                    )
                {
                    return Err(RegistrationError(format!("conflicting member {}.{name}", self.name)));
                }
                used.insert(key, (Constructor, false, false));
            }
        }
        Ok(())
    }
}

impl Module<'_> {
    /// Register a Rust host class and its reachable contracts.
    pub fn class<T: Methods>(&mut self) -> Result<&mut Self, RegistrationError> {
        self.class_as::<T>(T::NAME)
    }

    /// Register a concrete instantiation under a distinct JavaScript name.
    pub fn class_as<T: Methods>(&mut self, name: &str) -> Result<&mut Self, RegistrationError> {
        validate_binding(name)?;
        if self.names.contains_key(name)
            || self.classes.iter().any(|class| class.declares(name))
            || self.constants.iter().any(|constant| constant.name == name)
        {
            return Err(RegistrationError(format!("host class {name} already registered")));
        }
        let mut class = ClassInfo {
            name: name.to_owned(),
            doc: T::DOC,
            contracts: vec![],
            base: None,
            interfaces: vec![],
            members: vec![],
        };
        let mut exports = Vec::new();
        for m in T::fields().into_iter().chain(T::members()) {
            let info = class.bind(m, &mut exports);
            class.members.push(info);
        }
        for c in T::contracts() {
            class.collect(c, &mut exports)?;
        }
        class.finish(self.classes)?;
        if let Some(contract) = class.contracts.iter().find(|c| self.names.contains_key(c.name)) {
            return Err(RegistrationError(format!(
                "contract {} conflicts with a host export",
                contract.name
            )));
        }
        let template = class.template();
        exports.push(
            Export::new(format!("${name}$init"), move |cx: &mut Cx<'_>, obj: Object| {
                if template {
                    cx.set_class_template::<T>(obj)
                } else {
                    cx.set_class::<T>(obj)
                }
            })
            .hidden(),
        );
        if let Some(export) = exports.iter().find(|e| self.names.contains_key(&e.name)) {
            return Err(RegistrationError(format!(
                "host export {} already registered",
                export.name
            )));
        }
        self.declarations
            .classes
            .insert(std::any::TypeId::of::<T>(), name.to_owned());
        // Keep the fallback arg names for hand-written Member implementations.
        for m in &mut class.members {
            let count = (m.signature)(self.declarations).0.len();
            let skip = usize::from(!m.kind.static_side());
            for i in m.params.len() + skip..count {
                m.params.push(format!("arg{i}"));
            }
        }
        for export in exports {
            self.add(export)?;
        }
        self.classes.push(class);
        Ok(self)
    }
}
