//! Lints: problems the compiler can see before the code runs. A lint never changes what a
//! program does (Vela runs it as JavaScript would); it reports, like rustc's lints.
//!
//! Each lint has a level, `allow`, `warn` or `deny` (a denied lint stops the compile),
//! and belongs to groups (`pedantic`, `unused`, `strict`, `all`). Levels come from, in
//! order, each overriding the ones before:
//!
//! 1. the lint's default;
//! 2. `tsconfig.json`: TypeScript's checking flags (`strict`, `noUnusedLocals`, ...);
//! 3. `package.json`: `"vela": { "lints": { "pedantic": "warn", "unused-variable": "deny" } }`;
//! 4. the caller's settings ([`LintConfig`]: `Rt::set_lints`, the CLI's `-A`, `-W`, `-D`);
//! 5. `//! vela: warn(pedantic)` comments, for the whole file;
//! 6. `// vela: allow(unused-variable)` comments, for the statement on the next line (or
//!    the rest of the line they end).
//!
//! Within one source, groups apply before single lints. `warnings` stands for every lint
//! that would warn: `deny(warnings)` makes them errors.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use swc_common::comments::SingleThreadedComments;
use swc_common::errors::{DiagnosticBuilder, Emitter, HANDLER, Handler};
use swc_common::{BytePos, Mark, SourceMap, Span, Spanned, SyntaxContext};
use swc_ecma_ast as ast;
use swc_ecma_visit::{Visit, VisitWith};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Level {
    Allow,
    Warn,
    Deny,
}

impl Level {
    pub fn parse(text: &str) -> Option<Level> {
        Some(match text {
            "allow" | "off" => Level::Allow,
            "warn" => Level::Warn,
            "deny" | "error" => Level::Deny,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Level::Allow => "allow",
            Level::Warn => "warn",
            Level::Deny => "deny",
        }
    }
}

/// Declares every lint once: its variant, name, default level, groups, the
/// `tsconfig.json` flag that turns it on, whether only TypeScript files get it, and (as
/// its doc comment) what it reports.
macro_rules! lints {
    ($(
        #[doc = $doc:literal]
        $variant:ident = $name:literal {
            default: $default:ident,
            groups: [$($group:ident),*],
            tsconfig: $flag:expr,
            typescript_only: $ts:literal,
            swc: $swc:expr $(,)?
        }
    )*) => {
        /// A lint: one kind of problem the compiler reports.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum Lint {
            $(#[doc = $doc] $variant,)*
        }

        impl Lint {
            /// Every lint, in declaration order.
            pub const ALL: &'static [Lint] = &[$(Lint::$variant),*];

            /// Its name in settings and reports: `undeclared-name`.
            pub fn name(self) -> &'static str {
                match self { $(Lint::$variant => $name,)* }
            }

            /// Its level when nothing sets one.
            pub fn default_level(self) -> Level {
                match self { $(Lint::$variant => Level::$default,)* }
            }

            /// The groups it belongs to, besides `all`.
            pub fn groups(self) -> &'static [Group] {
                match self { $(Lint::$variant => &[$(Group::$group),*],)* }
            }

            /// The `tsconfig.json` flag that turns it on, if TypeScript has one.
            pub fn tsconfig(self) -> Option<&'static str> {
                match self { $(Lint::$variant => $flag,)* }
            }

            /// Whether only `.ts` files get it: a TypeScript check.
            pub fn typescript_only(self) -> bool {
                match self { $(Lint::$variant => $ts,)* }
            }

            /// The swc rule (by its `swc_ecma_lints` config key) that finds it, when swc
            /// does the checking.
            pub(crate) fn swc_rule(self) -> Option<&'static str> {
                match self { $(Lint::$variant => $swc,)* }
            }

            /// What it reports.
            pub fn description(self) -> &'static str {
                match self { $(Lint::$variant => $doc.trim_ascii(),)* }
            }
        }

        /// Every lint and group, as settings name them.
        const SELECTORS: &[Selector] = &[
            $(Selector::Lint(Lint::$variant),)*
            Selector::Group(Group::Pedantic),
            Selector::Group(Group::Unused),
            Selector::Group(Group::Strict),
            Selector::Group(Group::All),
            Selector::Group(Group::Warnings),
        ];
    };
}

lints! {
    /// A name nothing declares: a ReferenceError when the code runs
    UndeclaredName = "undeclared-name" {
        default: Warn, groups: [], tsconfig: None, typescript_only: false, swc: None,
    }
    /// Assigning a const, an import or an enum: a TypeError when the code runs
    ConstAssign = "const-assign" {
        default: Warn, groups: [], tsconfig: None, typescript_only: false, swc: None,
    }
    /// A let, const, class or parameter used before its declaration ran, in the same function
    UseBeforeDeclaration = "use-before-declaration" {
        default: Warn, groups: [], tsconfig: None, typescript_only: false, swc: None,
    }
    /// Calling a class declared in the file without new: a TypeError when it runs
    ClassCallWithoutNew = "class-call-without-new" {
        default: Warn, groups: [], tsconfig: None, typescript_only: false, swc: None,
    }
    /// Code after a return, throw, break or continue
    UnreachableCode = "unreachable-code" {
        default: Warn, groups: [], tsconfig: Some("allowUnreachableCode"), typescript_only: false, swc: None,
    }
    /// An object literal key given twice: the later one wins
    DuplicateKey = "duplicate-key" {
        default: Warn, groups: [], tsconfig: None, typescript_only: false, swc: None,
    }
    /// A local, function, class, enum or import that is never read
    UnusedVariable = "unused-variable" {
        default: Warn, groups: [Unused], tsconfig: Some("noUnusedLocals"), typescript_only: false, swc: None,
    }
    /// A parameter that is never read (prefix it with _ to keep it)
    UnusedParameter = "unused-parameter" {
        default: Allow, groups: [Pedantic, Unused], tsconfig: Some("noUnusedParameters"), typescript_only: false, swc: None,
    }
    /// == or != (other than against null), which convert their operands
    LooseEquality = "loose-equality" {
        default: Allow, groups: [Pedantic], tsconfig: None, typescript_only: false, swc: None,
    }
    /// var, which is function-scoped and has no dead zone
    VarDeclaration = "var-declaration" {
        default: Allow, groups: [Pedantic], tsconfig: None, typescript_only: false, swc: Some("no-var"),
    }
    /// A binding that hides one of the same name in an outer scope
    Shadowing = "shadowing" {
        default: Allow, groups: [Pedantic], tsconfig: None, typescript_only: false, swc: None,
    }
    /// A non-empty switch case that runs on into the next one
    SwitchFallthrough = "switch-fallthrough" {
        default: Allow, groups: [Pedantic], tsconfig: Some("noFallthroughCasesInSwitch"), typescript_only: false, swc: None,
    }
    /// A function that returns a value on some paths and falls off the end on others
    ImplicitReturn = "implicit-return" {
        default: Allow, groups: [Pedantic], tsconfig: Some("noImplicitReturns"), typescript_only: false, swc: None,
    }
    /// A parameter with no type annotation and nothing to infer one from
    ImplicitAny = "implicit-any" {
        default: Allow, groups: [Strict], tsconfig: Some("noImplicitAny"), typescript_only: true, swc: None,
    }
    /// this in a plain function, where its type is unknown
    ImplicitThis = "implicit-this" {
        default: Allow, groups: [Strict], tsconfig: Some("noImplicitThis"), typescript_only: true, swc: None,
    }
    /// A comparison with NaN, which is never equal to anything: use Number.isNaN
    UseIsnan = "use-isnan" {
        default: Warn, groups: [], tsconfig: None, typescript_only: false, swc: None,
    }
    /// typeof compared with a string no type has
    ValidTypeof = "valid-typeof" {
        default: Warn, groups: [], tsconfig: None, typescript_only: false, swc: Some("valid-typeof"),
    }
    /// A comparison with -0, which equals 0: use Object.is
    CompareNegZero = "compare-neg-zero" {
        default: Warn, groups: [], tsconfig: None, typescript_only: false, swc: Some("no-compare-neg-zero"),
    }
    /// A derived constructor without super(), or super() with no parent: an error when it runs
    ConstructorSuper = "constructor-super" {
        default: Warn, groups: [], tsconfig: None, typescript_only: false, swc: Some("constructor-super"),
    }
    /// Calling Math, JSON, Reflect or Atomics as a function: a TypeError
    ObjCall = "obj-call" {
        default: Warn, groups: [], tsconfig: None, typescript_only: false, swc: Some("no-obj-calls"),
    }
    /// new Symbol(): a TypeError
    NewSymbol = "new-symbol" {
        default: Warn, groups: [], tsconfig: None, typescript_only: false, swc: Some("no-new-symbol"),
    }
    /// An array literal with holes, such as [1, , 2]
    SparseArray = "sparse-array" {
        default: Warn, groups: [], tsconfig: None, typescript_only: false, swc: Some("no-sparse-arrays"),
    }
    /// An assignment where a condition is expected
    CondAssign = "cond-assign" {
        default: Allow, groups: [Pedantic], tsconfig: None, typescript_only: false, swc: Some("no-cond-assign"),
    }
    /// A let that is never reassigned: it could be a const
    PreferConst = "prefer-const" {
        default: Allow, groups: [Pedantic], tsconfig: None, typescript_only: false, swc: Some("prefer-const"),
    }
    /// A destructuring pattern that binds nothing, such as {}
    EmptyPattern = "empty-pattern" {
        default: Allow, groups: [Pedantic], tsconfig: None, typescript_only: false, swc: Some("no-empty-pattern"),
    }
    /// Throwing a value that is not an Error, so it has no stack
    ThrowLiteral = "throw-literal" {
        default: Allow, groups: [Pedantic], tsconfig: None, typescript_only: false, swc: Some("no-throw-literal"),
    }
    /// parseInt without a radix
    Radix = "radix" {
        default: Allow, groups: [Pedantic], tsconfig: None, typescript_only: false, swc: Some("radix"),
    }
    /// A parameter with a default before one without
    DefaultParamLast = "default-param-last" {
        default: Allow, groups: [Pedantic], tsconfig: None, typescript_only: false, swc: Some("default-param-last"),
    }
    /// Syntax newer than the project's Node or TypeScript: they would reject the file, but Vela runs it
    TooNewForTarget = "too-new-for-target" {
        default: Warn, groups: [], tsconfig: None, typescript_only: false, swc: None,
    }
    /// A lint setting that names no lint or group, or a malformed vela: comment
    UnknownLint = "unknown-lint" {
        default: Warn, groups: [], tsconfig: None, typescript_only: false, swc: None,
    }
}

impl std::fmt::Display for Lint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

/// A group of lints, set all at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Group {
    /// Stricter checks, off by default.
    Pedantic,
    /// Bindings and parameters that are never read.
    Unused,
    /// TypeScript's strict checks (strict: true in tsconfig.json).
    Strict,
    /// Every lint.
    All,
    /// Every lint that would warn: deny(warnings) makes warnings errors.
    Warnings,
}

impl Group {
    pub fn name(self) -> &'static str {
        match self {
            Group::Pedantic => "pedantic",
            Group::Unused => "unused",
            Group::Strict => "strict",
            Group::All => "all",
            Group::Warnings => "warnings",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Group::Pedantic => "Stricter checks, off by default",
            Group::Unused => "Bindings and parameters that are never read",
            Group::Strict => "TypeScript's strict checks (strict: true in tsconfig.json)",
            Group::All => "Every lint",
            Group::Warnings => "Every lint that would warn: deny(warnings) makes warnings errors",
        }
    }

    /// The lints in it; for `warnings`, every lint (which ones warn depends on levels).
    pub fn lints(self) -> impl Iterator<Item = Lint> {
        Lint::ALL.iter().copied().filter(move |lint| match self {
            Group::All | Group::Warnings => true,
            group => lint.groups().contains(&group),
        })
    }
}

/// What a lint setting names: one lint, or a group.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Selector {
    Lint(Lint),
    Group(Group),
}

impl Selector {
    /// Every lint, then every group.
    pub fn all() -> &'static [Selector] {
        SELECTORS
    }

    pub fn name(self) -> &'static str {
        match self {
            Selector::Lint(lint) => lint.name(),
            Selector::Group(group) => group.name(),
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Selector::Lint(lint) => lint.description(),
            Selector::Group(group) => group.description(),
        }
    }

    /// How wide it is: wider settings apply first within one source.
    fn rank(self) -> u8 {
        match self {
            Selector::Group(Group::All) => 0,
            Selector::Group(Group::Warnings) => 3,
            Selector::Group(_) => 1,
            Selector::Lint(_) => 2,
        }
    }
}

impl From<Lint> for Selector {
    fn from(lint: Lint) -> Self {
        Selector::Lint(lint)
    }
}

impl From<Group> for Selector {
    fn from(group: Group) -> Self {
        Selector::Group(group)
    }
}

impl std::str::FromStr for Selector {
    type Err = String;

    fn from_str(name: &str) -> Result<Self, String> {
        SELECTORS
            .iter()
            .copied()
            .find(|selector| selector.name() == name)
            .ok_or_else(|| {
                let close = similar(name, SELECTORS.iter().map(|selector| selector.name()));
                match close {
                    Some(close) => {
                        format!("unknown lint or group `{name}` (did you mean `{close}`?)")
                    }
                    None => format!("unknown lint or group `{name}`"),
                }
            })
    }
}

impl std::fmt::Display for Selector {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

/// Lint and group names as clap values: validated, listed in `--help`, and completed by
/// the shell completions clap generates.
#[cfg(feature = "clap")]
impl clap::ValueEnum for Selector {
    fn value_variants<'a>() -> &'a [Self] {
        SELECTORS
    }

    fn to_possible_value(&self) -> Option<clap::builder::PossibleValue> {
        Some(clap::builder::PossibleValue::new(self.name()).help(self.description()))
    }
}

/// Where a lint's level was set: shown in the note under it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Origin {
    Default,
    Tsconfig { path: String, flag: String },
    Package { path: String },
    Settings,
    File,
    Line,
}

/// Lint levels set by name: a lint, a group, `all` or `warnings`. Later settings win.
#[derive(Clone, Debug, Default)]
pub struct LintConfig {
    settings: Settings,
}

impl LintConfig {
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether these settings allow every lint: only a `vela:` comment can report one.
    pub(crate) fn silent(&self) -> bool {
        let all = self.settings.iter().rposition(|(selector, level)| *selector == Selector::Group(Group::All) && *level == Level::Allow);
        all.is_some_and(|all| self.settings[all..].iter().all(|(_, level)| *level == Level::Allow))
    }

    /// Sets a lint or group to `level`.
    pub fn set(&mut self, selector: impl Into<Selector>, level: Level) -> &mut Self {
        self.settings.push((selector.into(), level));
        self
    }

    /// Sets the lint or group called `name`; an unknown name is an error.
    pub fn set_named(&mut self, name: &str, level: Level) -> Result<&mut Self, String> {
        Ok(self.set(name.parse::<Selector>()?, level))
    }
}

/// Settings from one place, with where they came from.
#[derive(Clone, Debug)]
pub(crate) struct Layer {
    origin: Origin,
    settings: Settings,
}

impl Layer {
    pub(crate) fn settings(config: &LintConfig) -> Layer {
        Layer {
            origin: Origin::Settings,
            settings: config.settings.clone(),
        }
    }
}

/// Applies `settings` to `lint`'s level.
fn apply(level: &mut (Level, Origin), lint: Lint, settings: &[(Selector, Level)], origin: &Origin) {
    let mut ordered: Vec<&(Selector, Level)> = settings.iter().collect();
    ordered.sort_by_key(|(selector, _)| selector.rank());
    for &(selector, set) in ordered {
        let applies = match selector {
            Selector::Group(Group::All) => true,
            Selector::Group(Group::Warnings) => level.0 == Level::Warn,
            Selector::Group(group) => lint.groups().contains(&group),
            Selector::Lint(named) => named == lint,
        };
        if applies {
            *level = (set, origin.clone());
        }
    }
}

/// A lint that fired.
#[derive(Clone, Debug)]
pub struct Diagnostic {
    pub lint: Lint,
    /// `Warn` or `Deny`.
    pub level: Level,
    pub message: String,
    pub source: String,
    pub line: usize,
    pub column: usize,
    /// Byte offsets of the code in `text`.
    pub span: Option<Range<usize>>,
    pub text: Option<Arc<str>>,
    pub help: Option<String>,
    /// Why it has its level: "`unused-variable` is on by default", ...
    pub note: String,
}

/// Lint levels by name, in the order they were set.
type Settings = Vec<(Selector, Level)>;

/// A problem the checker found, before levels.
#[derive(Clone, Debug)]
pub(crate) struct Finding {
    pub lint: Lint,
    pub span: Span,
    pub message: String,
    pub help: Option<String>,
}

/// What one file's check produced: its findings and the lint comments in it.
#[derive(Debug, Default)]
pub(crate) struct FileLints {
    findings: Vec<Finding>,
    /// `//! vela: ...`
    file: Settings,
    /// `// vela: ...`: the byte range it covers, and its settings.
    lines: Vec<(Range<usize>, Settings)>,
}

impl FileLints {
    /// Adds findings another check made.
    pub(crate) fn extend(&mut self, findings: Vec<Finding>) {
        self.findings.extend(findings);
    }
}

/// Reads `allow(a, b) warn(c)`; `None` when malformed.
fn directive(text: &str) -> Option<Vec<(String, Level)>> {
    let mut out = Vec::new();
    let mut rest = text.trim();
    while !rest.is_empty() {
        let open = rest.find('(')?;
        let level = Level::parse(rest[..open].trim())?;
        let close = rest.find(')')?;
        for name in rest[open + 1..close].split(',') {
            let name = name.trim();
            if !name.is_empty() {
                out.push((name.to_string(), level));
            }
        }
        rest = rest[close + 1..].trim_start_matches([' ', ',']);
    }
    Some(out)
}

/// Positions in a file's text.
struct Lines {
    /// Where each line starts.
    starts: Vec<usize>,
}

impl Lines {
    fn new(text: &str) -> Lines {
        let mut starts = vec![0];
        starts.extend(text.match_indices('\n').map(|(at, _)| at + 1));
        Lines { starts }
    }

    /// The 0-based line holding byte `at`.
    fn line(&self, at: usize) -> usize {
        self.starts.partition_point(|&start| start <= at) - 1
    }

    fn range(&self, line: usize, text: &str) -> Range<usize> {
        let start = self.starts.get(line).copied().unwrap_or(text.len());
        let end = self.starts.get(line + 1).copied().unwrap_or(text.len());
        start..end
    }
}

/// Checks a parsed module. `start` is where the file starts in the spans' positions.
/// Checks a parsed module, which swc's resolver has marked with `unresolved_mark` and
/// `top_level_mark`. Call inside `swc_common::GLOBALS.set`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn check(
    module: &mut ast::Module,
    comments: &SingleThreadedComments,
    text: &str,
    start: BytePos,
    typescript: bool,
    globals: &HashSet<String>,
    map: &Arc<SourceMap>,
    (unresolved_mark, top_level_mark): (Mark, Mark),
) -> FileLints {
    let unresolved = SyntaxContext::empty().apply_mark(unresolved_mark);
    let top_level = SyntaxContext::empty().apply_mark(top_level_mark);
    let body = &module.body;
    let offset = |pos: BytePos| (pos.0.saturating_sub(start.0) as usize).min(text.len());
    let lines = Lines::new(text);
    let mut out = FileLints::default();

    // Statements by the line they start on, outermost first, for line comments.
    let mut starts = Starts::default();
    body.visit_with(&mut starts);
    let mut statement_at: HashMap<usize, Range<usize>> = HashMap::new();
    for span in starts.0 {
        let range = offset(span.lo)..offset(span.hi);
        statement_at.entry(lines.line(range.start)).or_insert(range);
    }

    let (leading, trailing) = comments.borrow_all();
    let mut seen = HashSet::new();
    let all = leading.values().chain(trailing.values()).flatten();
    for comment in all {
        if !seen.insert(comment.span.lo) {
            continue;
        }
        let body_text = comment.text.as_str().trim_start();
        let (file_wide, rest) = match body_text.strip_prefix('!') {
            Some(rest) => (true, rest.trim_start()),
            None => (false, body_text),
        };
        let Some(rest) = rest.strip_prefix("vela:") else {
            continue;
        };
        let Some(settings) = directive(rest) else {
            out.findings.push(Finding {
                lint: Lint::UnknownLint,
                span: comment.span,
                message: "this `vela:` comment is malformed".into(),
                help: Some(
                    "write it as `// vela: allow(name, ...)`, with warn or deny for allow".into(),
                ),
            });
            continue;
        };
        let mut known = Vec::new();
        for (name, level) in settings {
            match name.parse::<Selector>() {
                Ok(selector) => known.push((selector, level)),
                Err(message) => out.findings.push(Finding {
                    lint: Lint::UnknownLint,
                    span: comment.span,
                    message,
                    help: None,
                }),
            }
        }
        let settings = known;
        if file_wide {
            out.file.extend(settings);
            continue;
        }
        let at = offset(comment.span.lo);
        let line = lines.line(at);
        let before = &text[lines.range(line, text).start..at];
        let range = if !before.trim().is_empty() {
            // At the end of a line of code: that line.
            lines.range(line, text)
        } else {
            // On a line of its own: the next line with code, and the statement there.
            let mut target = line + 1;
            while target < lines.starts.len() {
                let line_text = text[lines.range(target, text)].trim();
                if !line_text.is_empty() && !line_text.starts_with("//") {
                    break;
                }
                target += 1;
            }
            statement_at
                .get(&target)
                .cloned()
                .unwrap_or_else(|| lines.range(target, text))
        };
        out.lines.push((range, settings));
    }
    drop((leading, trailing));
    // Outer ranges first, so inner comments override them.
    out.lines
        .sort_by_key(|(range, _)| std::cmp::Reverse(range.len()));

    let mut checker = Checker::new(typescript, globals, unresolved);
    checker.module(body);
    out.findings.extend(checker.findings);
    swc_rules(module, unresolved, top_level, map, &mut out.findings);
    out
}

/// An swc rule's report in Vela's words, with help.
fn reworded(lint: Lint, message: String) -> (String, Option<String>) {
    let quoted = || message.split('\'').nth(1).unwrap_or_default().to_string();
    let (message, help) = match lint {
        Lint::VarDeclaration => (
            "`var` is scoped to the whole function and has no dead zone".into(),
            "use `let` or `const`",
        ),
        Lint::PreferConst => (
            format!("`{}` is never reassigned", quoted()),
            "declare it with `const`",
        ),
        Lint::ValidTypeof => (
            "`typeof` never gives this string".into(),
            "it gives \"undefined\", \"object\", \"boolean\", \"number\", \"bigint\", \"string\", \"symbol\" or \"function\"",
        ),
        Lint::CompareNegZero => (
            "comparing with `-0` also matches `0`".into(),
            "use `Object.is(x, -0)` to tell them apart",
        ),
        Lint::Radix => (
            "`parseInt` without a radix".into(),
            "pass one: `parseInt(text, 10)`",
        ),
        Lint::ConstructorSuper => (
            message,
            "a derived class's constructor must call `super()` before using `this`",
        ),
        Lint::ObjCall => (
            format!(
                "`{}` is not a function: calling it is a TypeError",
                quoted()
            ),
            "use its methods, such as `Math.max(...)`",
        ),
        Lint::NewSymbol => (
            "`Symbol` cannot be called with `new`: a TypeError".into(),
            "call it without `new`: `Symbol(\"name\")`",
        ),
        Lint::SparseArray => (
            "this array literal has a hole".into(),
            "write `undefined` where you mean an empty element",
        ),
        Lint::CondAssign => (
            "an assignment where a condition is expected".into(),
            "compare with `===`, or wrap the assignment in its own parentheses",
        ),
        Lint::EmptyPattern => (
            "this pattern binds nothing".into(),
            "remove it, or name what it should bind",
        ),
        Lint::ThrowLiteral => (
            "this throws a value that is not an `Error`, so it has no stack".into(),
            "throw `new Error(...)`",
        ),
        Lint::DefaultParamLast => (
            "a parameter with a default comes before one without".into(),
            "move the defaulted parameters last",
        ),
        _ => return (message, None),
    };
    (message, Some(help.to_string()))
}

/// swc's reports while `run` runs.
#[derive(Clone, Default)]
struct Captured(Arc<std::sync::Mutex<Vec<(Span, String)>>>);

impl Emitter for Captured {
    fn emit(&mut self, report: &mut DiagnosticBuilder<'_>) {
        if let (Some(span), Ok(mut reports)) = (report.span.primary_span(), self.0.lock()) {
            reports.push((span, report.message()));
        }
    }
}

/// Runs the swc rules behind Vela's lints, each on its own so its reports belong to one
/// lint. swc always adds its critical rules (duplicate bindings and the like, which Vela
/// reports as errors itself): a run with no rule on finds those, and they are dropped.
fn swc_rules(
    module: &mut ast::Module,
    unresolved: SyntaxContext,
    top_level: SyntaxContext,
    map: &Arc<SourceMap>,
    out: &mut Vec<Finding>,
) {
    use swc_ecma_lints::config::LintConfig as Rules;
    let program = ast::Program::Module(std::mem::replace(
        module,
        ast::Module {
            span: module.span,
            body: Vec::new(),
            shebang: None,
        },
    ));
    let ast::Program::Module(inner) = &program else {
        unreachable!("made a module above")
    };
    let run = |rules: &Rules| -> Vec<(Span, String)> {
        let captured = Captured::default();
        let handler = Handler::with_emitter(true, false, Box::new(captured.clone()));
        HANDLER.set(&handler, || {
            let params = swc_ecma_lints::rules::LintParams {
                program: &program,
                lint_config: rules,
                unresolved_ctxt: unresolved,
                top_level_ctxt: top_level,
                es_version: ast::EsVersion::latest(),
                source_map: map.clone(),
            };
            for mut rule in swc_ecma_lints::rules::all(params) {
                rule.lint_module(inner);
            }
        });
        let reports = captured.0.lock().map(|reports| reports.clone());
        reports.unwrap_or_default()
    };
    let baseline: HashSet<(Span, String)> = run(&Rules::default()).into_iter().collect();
    for &lint in Lint::ALL {
        let Some(rule) = lint.swc_rule() else {
            continue;
        };
        let config = serde_json::json!({ rule: ["warning"] });
        let Ok(rules) = serde_json::from_value::<Rules>(config) else {
            continue;
        };
        for (span, message) in run(&rules) {
            if !baseline.contains(&(span, message.clone())) {
                let (message, help) = reworded(lint, message);
                out.push(Finding {
                    lint,
                    span,
                    message,
                    help,
                });
            }
        }
    }
    if let ast::Program::Module(taken) = program {
        *module = taken;
    }
}

/// The spans of statements, class members and properties, outermost first.
#[derive(Default)]
struct Starts(Vec<Span>);

impl Visit for Starts {
    fn visit_stmt(&mut self, node: &ast::Stmt) {
        self.0.push(node.span());
        node.visit_children_with(self);
    }
    fn visit_module_decl(&mut self, node: &ast::ModuleDecl) {
        self.0.push(node.span());
        node.visit_children_with(self);
    }
    fn visit_class_member(&mut self, node: &ast::ClassMember) {
        self.0.push(node.span());
        node.visit_children_with(self);
    }
    fn visit_prop_or_spread(&mut self, node: &ast::PropOrSpread) {
        self.0.push(node.span());
        node.visit_children_with(self);
    }
}

/// The levels and notes for one file's findings.
pub(crate) fn resolve(
    lints: FileLints,
    layers: &[Layer],
    source: &str,
    text: &Arc<str>,
    start: BytePos,
) -> Vec<Diagnostic> {
    let offset = |pos: BytePos| (pos.0.saturating_sub(start.0) as usize).min(text.len());
    let lines = Lines::new(text);
    let mut out = Vec::new();
    for finding in lints.findings {
        let lint = finding.lint;
        let at = offset(finding.span.lo);
        let mut level = (lint.default_level(), Origin::Default);
        for layer in layers {
            apply(&mut level, lint, &layer.settings, &layer.origin);
        }
        apply(&mut level, lint, &lints.file, &Origin::File);
        for (range, settings) in &lints.lines {
            if range.contains(&at) {
                apply(&mut level, lint, settings, &Origin::Line);
            }
        }
        if level.0 == Level::Allow {
            continue;
        }
        let note = match &level.1 {
            Origin::Default => format!("`{lint}` is on by default"),
            Origin::Tsconfig { path, flag } => format!("`{flag}` is set in {path}"),
            Origin::Package { path } => format!("set by `vela.lints` in {path}"),
            Origin::Settings => "set by the lint settings (`-A`, `-W`, `-D`)".into(),
            Origin::File => "set by a `//! vela:` comment in this file".into(),
            Origin::Line => "set by the `// vela:` comment above".into(),
        };
        let line = lines.line(at);
        let column = text[lines.range(line, text).start..at].chars().count() + 1;
        let end = offset(finding.span.hi).max(at);
        out.push(Diagnostic {
            lint,
            level: level.0,
            message: finding.message,
            source: source.to_string(),
            line: line + 1,
            column,
            span: Some(at..end),
            text: Some(text.clone()),
            help: finding.help,
            note,
        });
    }
    out.sort_by_key(|diagnostic| diagnostic.span.as_ref().map_or(0, |span| span.start));
    out
}

/// The settings `tsconfig.json` and `package.json` give files under `dir`, and any
/// problems reading them.
/// `path` relative to the current directory when it is under it.
fn shown(path: &Path) -> String {
    std::env::current_dir()
        .ok()
        .and_then(|dir| path.strip_prefix(dir).ok().map(|p| p.display().to_string()))
        .unwrap_or_else(|| path.display().to_string())
}

pub(crate) fn project_layers(dir: &Path) -> (Vec<Layer>, Vec<Diagnostic>) {
    let mut layers = Vec::new();
    let mut problems = Vec::new();
    let mut problem = |path: &Path, message: String| {
        problems.push(Diagnostic {
            lint: Lint::UnknownLint,
            level: Level::Warn,
            message,
            source: shown(path),
            line: 0,
            column: 0,
            span: None,
            text: None,
            help: None,
            note: "`unknown-lint` is on by default".into(),
        });
    };
    if let Some(path) = find_up(dir, "tsconfig.json") {
        match tsconfig_options(&path, 0) {
            Ok(options) => {
                let shown = shown(&path);
                let mut settings: Vec<(Selector, Level, String)> = Vec::new();
                // `strict` first: a flag set on its own overrides it.
                if let Some(strict) = options.get("strict").and_then(|value| value.as_bool()) {
                    let level = if strict { Level::Warn } else { Level::Allow };
                    settings.push((Group::Strict.into(), level, "strict".into()));
                }
                for &lint in Lint::ALL {
                    let Some(flag) = lint.tsconfig() else {
                        continue;
                    };
                    let Some(on) = options.get(flag).and_then(|value| value.as_bool()) else {
                        continue;
                    };
                    // `allowUnreachableCode` is the one flag that turns its check off.
                    let on = if flag == "allowUnreachableCode" {
                        !on
                    } else {
                        on
                    };
                    let level = if on { Level::Warn } else { Level::Allow };
                    settings.push((lint.into(), level, flag.into()));
                }
                for (name, level, flag) in settings {
                    layers.push(Layer {
                        origin: Origin::Tsconfig {
                            path: shown.clone(),
                            flag,
                        },
                        settings: vec![(name, level)],
                    });
                }
            }
            Err(message) => problem(&path, message),
        }
    }
    if let Some(path) = find_up(dir, "package.json") {
        match package_lints(&path) {
            Ok(settings) if !settings.is_empty() => {
                let mut good = Vec::new();
                for (name, value) in settings {
                    match (name.parse::<Selector>(), Level::parse(&value)) {
                        (Ok(selector), Some(level)) => good.push((selector, level)),
                        (Err(message), _) => problem(&path, format!("`vela.lints`: {message}")),
                        (Ok(_), None) => problem(
                            &path,
                            format!(
                                "`vela.lints.{name}` is `{value}`: use \"allow\", \"warn\" or \"deny\""
                            ),
                        ),
                    }
                }
                layers.push(Layer {
                    origin: Origin::Package { path: shown(&path) },
                    settings: good,
                });
            }
            Ok(_) => {}
            Err(message) => problem(&path, message),
        }
    }
    (layers, problems)
}

fn find_up(dir: &Path, name: &str) -> Option<PathBuf> {
    let mut dir = Some(dir);
    while let Some(here) = dir {
        let candidate = here.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
        dir = here.parent();
    }
    None
}

/// How JSX compiles for files under `dir`, from the nearest `tsconfig.json`'s `jsx`,
/// `jsxImportSource`, `jsxFactory` and `jsxFragmentFactory`, as TypeScript reads them.
/// Without a setting (where `tsc` would refuse JSX), the automatic runtime from
/// `react`; `preserve` and `react-native`, which leave JSX for another tool, also
/// compile with it, since Vela runs the file itself.
pub(crate) fn jsx_options(dir: &Path) -> swc_ecma_transforms_react::Options {
    use swc_ecma_transforms_react::{Options, Runtime};
    let options = find_up(dir, "tsconfig.json")
        .and_then(|path| tsconfig_options(&path, 0).ok())
        .unwrap_or_default();
    let text = |key: &str| options.get(key).and_then(|value| value.as_str()).map(str::to_owned);
    let mode = text("jsx").unwrap_or_default().to_ascii_lowercase();
    let classic = mode == "react";
    Options {
        runtime: Some(if classic { Runtime::Classic } else { Runtime::Automatic }),
        development: Some(mode == "react-jsxdev"),
        import_source: text("jsxImportSource").map(Into::into),
        pragma: text("jsxFactory").map(Into::into),
        pragma_frag: text("jsxFragmentFactory").map(Into::into),
        ..Options::default()
    }
}

/// Whether the nearest `tsconfig.json` turns on `experimentalDecorators`: TypeScript's
/// older decorators, not the standard ones.
pub(crate) fn legacy_decorators(dir: &Path) -> bool {
    find_up(dir, "tsconfig.json")
        .and_then(|path| tsconfig_options(&path, 0).ok())
        .is_some_and(|options| options.get("experimentalDecorators").and_then(|value| value.as_bool()) == Some(true))
}

/// `compilerOptions` of a `tsconfig.json`, following `extends`.
fn tsconfig_options(
    path: &Path,
    depth: u32,
) -> Result<serde_json::Map<String, serde_json::Value>, String> {
    let text = std::fs::read_to_string(path).map_err(|error| format!("cannot read it: {error}"))?;
    let value: serde_json::Value = serde_json::from_str(&strip_jsonc(&text))
        .map_err(|error| format!("cannot parse it: {error}"))?;
    let mut options = serde_json::Map::new();
    if let Some(base) = value.get("extends").and_then(|value| value.as_str())
        && depth < 8
    {
        let dir = path.parent().unwrap_or(Path::new("."));
        let mut target = if base.starts_with('.') || base.starts_with('/') {
            dir.join(base)
        } else {
            find_up(dir, "node_modules")
                .map(|modules| modules.join(base))
                .unwrap_or_else(|| dir.join(base))
        };
        if target.is_dir() {
            target = target.join("tsconfig.json");
        } else if target.extension().is_none() {
            target.set_extension("json");
        }
        if target.is_file() {
            options = tsconfig_options(&target, depth + 1)?;
        }
    }
    if let Some(own) = value
        .get("compilerOptions")
        .and_then(|value| value.as_object())
    {
        for (key, value) in own {
            options.insert(key.clone(), value.clone());
        }
    }
    Ok(options)
}

/// `vela.lints` of a `package.json`, as name and level text.
fn package_lints(path: &Path) -> Result<Vec<(String, String)>, String> {
    let text = std::fs::read_to_string(path).map_err(|error| format!("cannot read it: {error}"))?;
    let value: serde_json::Value =
        serde_json::from_str(&text).map_err(|error| format!("cannot parse it: {error}"))?;
    let Some(lints) = value.get("vela").and_then(|vela| vela.get("lints")) else {
        return Ok(Vec::new());
    };
    let lints = lints
        .as_object()
        .ok_or("`vela.lints` must be an object of lint names and levels")?;
    Ok(lints
        .iter()
        .map(|(name, level)| (name.clone(), level.as_str().unwrap_or("").to_string()))
        .collect())
}

/// JSON with comments and trailing commas (as `tsconfig.json` allows) as plain JSON.
fn strip_jsonc(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let mut in_string = false;
    while let Some(c) = chars.next() {
        if in_string {
            out.push(c);
            if c == '\\' {
                if let Some(next) = chars.next() {
                    out.push(next);
                }
            } else if c == '"' {
                in_string = false;
            }
            continue;
        }
        match c {
            '"' => {
                in_string = true;
                out.push(c);
            }
            '/' if chars.peek() == Some(&'/') => {
                for c in chars.by_ref() {
                    if c == '\n' {
                        out.push('\n');
                        break;
                    }
                }
            }
            '/' if chars.peek() == Some(&'*') => {
                chars.next();
                let mut last = ' ';
                for c in chars.by_ref() {
                    if last == '*' && c == '/' {
                        break;
                    }
                    last = c;
                }
            }
            _ => out.push(c),
        }
    }
    // Trailing commas: a comma followed only by space before } or ].
    let mut cleaned = String::with_capacity(out.len());
    let bytes: Vec<char> = out.chars().collect();
    let mut in_string = false;
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        if in_string {
            if c == '\\' && i + 1 < bytes.len() {
                cleaned.push(c);
                cleaned.push(bytes[i + 1]);
                i += 2;
                continue;
            }
            if c == '"' {
                in_string = false;
            }
        } else if c == '"' {
            in_string = true;
        } else if c == ',' {
            let next = bytes[i + 1..].iter().find(|c| !c.is_whitespace());
            if matches!(next, Some('}' | ']')) {
                i += 1;
                continue;
            }
        }
        cleaned.push(c);
        i += 1;
    }
    cleaned
}

/// A name within edit distance 2 of `name`, the closest first.
fn similar<'n>(name: &str, candidates: impl Iterator<Item = &'n str>) -> Option<&'n str> {
    let mut best: Option<(usize, &str)> = None;
    for candidate in candidates {
        if candidate == name {
            continue;
        }
        let distance = edit_distance(name, candidate);
        let limit = if name.len() <= 3 { 1 } else { 2 };
        if distance <= limit && best.is_none_or(|(d, _)| distance < d) {
            best = Some((distance, candidate));
        }
    }
    best.map(|(_, name)| name)
}

fn edit_distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut previous = row[0];
        row[0] = i;
        for j in 1..=b.len() {
            let current = row[j];
            row[j] = if a[i - 1] == b[j - 1] {
                previous
            } else {
                1 + previous.min(row[j]).min(row[j - 1])
            };
            previous = current;
        }
    }
    row[b.len()]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Var,
    Let,
    Const,
    Function,
    Class,
    /// A class's own name inside its body, or a named function expression's inside it.
    InnerName,
    Param,
    Import,
    Catch,
    Enum,
    /// `declare`d: provided by the environment.
    Ambient,
    /// `arguments`.
    Implicit,
}

struct Binding {
    name: String,
    kind: Kind,
    span: Span,
    /// The dead zone ends here (for let, const and classes).
    ready: BytePos,
    /// The function scope it belongs to.
    function: usize,
    reads: u32,
    exported: bool,
}

struct Scope {
    names: HashMap<String, usize>,
    bindings: Vec<usize>,
}

/// A function's body.
#[derive(Clone, Copy)]
enum Body<'b> {
    Block(&'b [ast::Stmt]),
    /// An arrow's expression.
    Expr(&'b ast::Expr),
    /// A declaration without one (an overload, `declare`).
    None,
}

impl<'b> Body<'b> {
    fn block(block: Option<&'b ast::FunctionBody>) -> Self {
        block.map_or(Body::None, |block| Body::Block(&block.stmts))
    }
}

/// What `this` is where the checker is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum This {
    /// A method, constructor, field or a function given a `this` parameter.
    Known,
    /// A plain function: implicitly `any` in TypeScript.
    Plain,
}

/// Globals Node's bootstrap (`node:internal/bootstrap/node`) puts on `globalThis` before
/// a program runs, which no declaration names. Without Node's modules (`node` off) they
/// are missing at run time, and these lints say nothing of it.
const HOST_GLOBALS: [&str; 2] = ["console", "global"];

struct Checker<'g> {
    typescript: bool,
    /// The scope swc's resolver gives names nothing declares.
    unresolved: SyntaxContext,
    globals: &'g HashSet<String>,
    findings: Vec<Finding>,
    bindings: Vec<Binding>,
    scopes: Vec<Scope>,
    /// Function scopes, innermost last: their ids.
    functions: Vec<usize>,
    next_function: usize,
    this: Vec<This>,
    /// Parameters the next function declares that count as used: parameter properties.
    used_params: Vec<String>,
    /// The next function has a TypeScript `this` parameter.
    this_param: bool,
}

impl<'g> Checker<'g> {
    fn new(typescript: bool, globals: &'g HashSet<String>, unresolved: SyntaxContext) -> Self {
        Checker {
            typescript,
            unresolved,
            globals,
            findings: Vec::new(),
            bindings: Vec::new(),
            scopes: Vec::new(),
            functions: vec![0],
            next_function: 1,
            this: vec![This::Known],
            used_params: Vec::new(),
            this_param: false,
        }
    }

    fn report(&mut self, lint: Lint, span: Span, message: String, help: Option<String>) {
        self.findings.push(Finding {
            lint,
            span,
            message,
            help,
        });
    }

    fn push(&mut self) {
        self.scopes.push(Scope {
            names: HashMap::new(),
            bindings: Vec::new(),
        });
    }

    /// Closes the innermost scope, reporting what it declared and nothing read.
    fn pop(&mut self) {
        let Some(scope) = self.scopes.pop() else {
            return;
        };
        for id in scope.bindings {
            let binding = &self.bindings[id];
            if binding.reads > 0 || binding.exported || binding.name.starts_with('_') {
                continue;
            }
            let (lint, message) = match binding.kind {
                Kind::Param => (
                    Lint::UnusedParameter,
                    format!("parameter `{}` is never used", binding.name),
                ),
                Kind::Import => (
                    Lint::UnusedVariable,
                    format!("`{}` is imported but never used", binding.name),
                ),
                Kind::Var | Kind::Let | Kind::Const | Kind::Function | Kind::Class | Kind::Enum => {
                    (
                        Lint::UnusedVariable,
                        format!("`{}` is declared but never used", binding.name),
                    )
                }
                _ => continue,
            };
            let help = format!(
                "prefix it with an underscore if that is on purpose: `_{}`",
                binding.name
            );
            let span = binding.span;
            self.report(lint, span, message, Some(help));
        }
    }

    fn declare(&mut self, ident: &ast::Ident, kind: Kind, ready: BytePos) {
        self.declare_exported(ident, kind, ready, false);
    }

    fn declare_exported(&mut self, ident: &ast::Ident, kind: Kind, ready: BytePos, exported: bool) {
        let name = ident.sym.to_string();
        let Some(scope) = self.scopes.last() else {
            return;
        };
        if let Some(&existing) = scope.names.get(&name) {
            // `var` and functions redeclare; parameters take a `var` of their name.
            self.bindings[existing].exported |= exported;
            return;
        }
        let outer = self.scopes[..self.scopes.len() - 1]
            .iter()
            .any(|scope| scope.names.contains_key(&name));
        if outer && !name.starts_with('_') && kind != Kind::InnerName && kind != Kind::Implicit {
            self.report(
                Lint::Shadowing,
                ident.span,
                format!("`{name}` shadows a binding of the same name in an outer scope"),
                Some("rename one of them".into()),
            );
        }
        let id = self.bindings.len();
        self.bindings.push(Binding {
            name: name.clone(),
            kind,
            span: ident.span,
            ready,
            function: *self.functions.last().unwrap_or(&0),
            reads: 0,
            exported,
        });
        let scope = self.scopes.last_mut().expect("a scope");
        scope.names.insert(name, id);
        scope.bindings.push(id);
    }

    fn resolve(&self, name: &str) -> Option<usize> {
        self.scopes
            .iter()
            .rev()
            .find_map(|scope| scope.names.get(name).copied())
    }

    /// A read of `ident`. `typeof` reads of undeclared names are fine.
    fn read(&mut self, ident: &ast::Ident, under_typeof: bool) {
        let name = ident.sym.as_str();
        match self.resolve(name) {
            Some(id) => {
                self.bindings[id].reads += 1;
                self.check_dead_zone(id, ident);
            }
            // swc's resolver has the last word on whether anything declares it.
            None if under_typeof
                || name == "undefined"
                || self.globals.contains(name)
                || HOST_GLOBALS.contains(&name)
                || ident.ctxt != self.unresolved => {}
            None => self.undeclared(ident),
        }
    }

    /// A write to `ident` (`=`, or after the read of `+=` and `++`).
    fn write(&mut self, ident: &ast::Ident) {
        let name = ident.sym.as_str();
        let Some(id) = self.resolve(name) else {
            if !self.globals.contains(name) && !HOST_GLOBALS.contains(&name) && ident.ctxt == self.unresolved {
                self.undeclared(ident);
            }
            return;
        };
        self.check_dead_zone(id, ident);
        let what = match self.bindings[id].kind {
            Kind::Const => "a constant",
            Kind::Import => "an import",
            Kind::Enum => "an enum",
            Kind::InnerName => "the name of the class or function it is in",
            _ => return,
        };
        self.report(
            Lint::ConstAssign,
            ident.span,
            format!("cannot assign to `{name}`: it is {what}, so this is a TypeError when it runs"),
            Some("declare it with `let` to reassign it".into()),
        );
    }

    fn check_dead_zone(&mut self, id: usize, ident: &ast::Ident) {
        let binding = &self.bindings[id];
        let dead = matches!(
            binding.kind,
            Kind::Let | Kind::Const | Kind::Class | Kind::Enum | Kind::Param
        ) && binding.function == *self.functions.last().unwrap_or(&0)
            && ident.span.lo < binding.ready
            // Names a transform wrote (JSX's `React.Fragment`) have no place in the text.
            && !ident.span.is_dummy();
        if dead {
            let name = binding.name.clone();
            self.report(
                Lint::UseBeforeDeclaration,
                ident.span,
                format!("`{name}` is used before its declaration: a ReferenceError when it runs"),
                Some("move the declaration above this use".into()),
            );
        }
    }

    /// Reports `ident`, which nothing declares.
    fn undeclared(&mut self, ident: &ast::Ident) {
        let name = ident.sym.as_str();
        let visible: Vec<String> = self
            .scopes
            .iter()
            .flat_map(|scope| scope.names.keys().cloned())
            .chain(self.globals.iter().cloned())
            .collect();
        let help = similar(name, visible.iter().map(String::as_str))
            .map(|close| format!("a similar name is in scope: `{close}`"));
        self.report(
            Lint::UndeclaredName,
            ident.span,
            format!("`{name}` is not declared: a ReferenceError when this runs, unless `globalThis` has it by then"),
            help.or_else(|| {
                Some("declare it with `let`, `const` or `function`, or import it".into())
            }),
        );
    }

    fn module(&mut self, body: &[ast::ModuleItem]) {
        self.push();
        let statements: Vec<&ast::Stmt> = body
            .iter()
            .filter_map(|item| match item {
                ast::ModuleItem::Stmt(statement) => Some(statement),
                _ => None,
            })
            .collect();
        self.hoist_vars(statements.iter().copied());
        for item in body {
            match item {
                ast::ModuleItem::ModuleDecl(ast::ModuleDecl::Import(import))
                    if !import.type_only =>
                {
                    for specifier in &import.specifiers {
                        let local = match specifier {
                            ast::ImportSpecifier::Named(named) if !named.is_type_only => {
                                &named.local
                            }
                            ast::ImportSpecifier::Named(_) => continue,
                            ast::ImportSpecifier::Default(default) => &default.local,
                            ast::ImportSpecifier::Namespace(namespace) => &namespace.local,
                        };
                        self.declare(local, Kind::Import, BytePos(0));
                    }
                }
                ast::ModuleItem::ModuleDecl(ast::ModuleDecl::ExportDecl(export)) => {
                    self.hoist_decl(&export.decl, true);
                }
                ast::ModuleItem::Stmt(ast::Stmt::Decl(decl)) => self.hoist_decl(decl, false),
                _ => {}
            }
        }
        self.statements(&statements);
        for item in body {
            match item {
                ast::ModuleItem::ModuleDecl(ast::ModuleDecl::ExportDecl(export)) => {
                    export.decl.visit_with(self);
                }
                ast::ModuleItem::ModuleDecl(ast::ModuleDecl::ExportNamed(named))
                    if named.src.is_none() =>
                {
                    for specifier in &named.specifiers {
                        if let ast::ExportSpecifier::Named(named) = specifier
                            && let ast::ModuleExportName::Ident(ident) = &named.orig
                            && let Some(id) = self.resolve(&ident.sym)
                        {
                            self.bindings[id].reads += 1;
                            self.bindings[id].exported = true;
                        }
                    }
                }
                ast::ModuleItem::ModuleDecl(ast::ModuleDecl::ExportDefaultExpr(export)) => {
                    export.expr.visit_with(self);
                }
                ast::ModuleItem::ModuleDecl(ast::ModuleDecl::ExportDefaultDecl(export)) => {
                    export.decl.visit_with(self);
                }
                _ => {}
            }
        }
        self.pop();
    }

    /// Declares a statement list's `let`, `const`, classes, functions and enums.
    fn hoist_decl(&mut self, decl: &ast::Decl, exported: bool) {
        match decl {
            ast::Decl::Fn(function) if function.declare => {
                self.declare_exported(&function.ident, Kind::Ambient, BytePos(0), exported);
            }
            ast::Decl::Fn(function) => {
                self.declare_exported(&function.ident, Kind::Function, BytePos(0), exported);
            }
            ast::Decl::Class(class) if class.declare => {
                self.declare_exported(&class.ident, Kind::Ambient, BytePos(0), exported);
            }
            ast::Decl::Class(class) => {
                self.declare_exported(&class.ident, Kind::Class, class.class.span.hi, exported);
            }
            ast::Decl::Var(declaration) if declaration.kind != ast::VarDeclKind::Var => {
                let kind = match (declaration.declare, declaration.kind) {
                    (true, _) => Kind::Ambient,
                    (_, ast::VarDeclKind::Const) => Kind::Const,
                    _ => Kind::Let,
                };
                for declarator in &declaration.decls {
                    let ready = if kind == Kind::Ambient {
                        BytePos(0)
                    } else {
                        declarator.span.hi
                    };
                    for ident in pattern_names(&declarator.name) {
                        self.declare_exported(ident, kind, ready, exported);
                    }
                }
            }
            ast::Decl::Var(declaration) if declaration.declare => {
                for declarator in &declaration.decls {
                    for ident in pattern_names(&declarator.name) {
                        self.declare_exported(ident, Kind::Ambient, BytePos(0), exported);
                    }
                }
            }
            ast::Decl::TsEnum(enumeration) => {
                let kind = if enumeration.declare {
                    Kind::Ambient
                } else {
                    Kind::Enum
                };
                self.declare_exported(&enumeration.id, kind, enumeration.span.hi, exported);
            }
            _ => {}
        }
    }

    /// Declares the `var`s of a function or module body, wherever they are in it, and marks
    /// exported ones.
    fn hoist_vars<'s>(&mut self, statements: impl Iterator<Item = &'s ast::Stmt>) {
        let mut vars = Vars::default();
        for statement in statements {
            statement.visit_with(&mut vars);
        }
        for (ident, declare) in vars.0 {
            let kind = if declare { Kind::Ambient } else { Kind::Var };
            self.declare(&ident, kind, BytePos(0));
        }
    }

    /// A block's statements, in a scope the caller opened.
    fn statements(&mut self, statements: &[&ast::Stmt]) {
        for statement in statements {
            if let ast::Stmt::Decl(decl) = statement {
                self.hoist_decl(decl, false);
            }
        }
        self.unreachable(statements);
        for statement in statements {
            statement.visit_with(self);
        }
    }

    fn unreachable(&mut self, statements: &[&ast::Stmt]) {
        let Some(stop) = statements
            .iter()
            .position(|statement| !completes(statement))
        else {
            return;
        };
        let dead: Vec<&&ast::Stmt> = statements[stop + 1..]
            .iter()
            .filter(|statement| {
                !matches!(
                    statement,
                    ast::Stmt::Decl(ast::Decl::Fn(_))
                        | ast::Stmt::Empty(_)
                        | ast::Stmt::Decl(ast::Decl::TsInterface(_) | ast::Decl::TsTypeAlias(_))
                )
            })
            .collect();
        if let (Some(first), Some(last)) = (dead.first(), dead.last()) {
            let span = Span::new(first.span().lo, last.span().hi);
            self.report(
                Lint::UnreachableCode,
                span,
                "this code never runs".into(),
                Some("everything before it returns, throws, breaks or continues".into()),
            );
        }
    }

    /// A function's parameters and body, in a new function scope.
    #[allow(clippy::too_many_arguments)]
    fn function(
        &mut self,
        name: Option<&ast::Ident>,
        params: &[&ast::Pat],
        body: Body<'_>,
        this: Option<This>,
        typed_return: Option<&ast::TsTypeAnn>,
        check_any: bool,
        span: Span,
    ) {
        let arrow = this.is_none();
        let used = std::mem::take(&mut self.used_params);
        self.push();
        self.functions.push(self.next_function);
        self.next_function += 1;
        if let Some(this) = this {
            // A TypeScript `this` parameter gives `this` a type.
            let typed = std::mem::take(&mut self.this_param);
            self.this.push(if typed { This::Known } else { this });
            let arguments = ast::Ident::new_no_ctxt("arguments".into(), swc_common::DUMMY_SP);
            self.declare(&arguments, Kind::Implicit, BytePos(0));
        }
        for param in params {
            if check_any && self.typescript {
                self.implicit_any(param);
            }
            for ident in pattern_names(param) {
                self.declare(ident, Kind::Param, param.span().hi);
                if used.iter().any(|name| *name == *ident.sym)
                    && let Some(id) = self.resolve(&ident.sym)
                {
                    self.bindings[id].reads += 1;
                }
            }
        }
        for param in params {
            param.visit_with(self);
        }
        if let Body::Expr(expression) = body {
            expression.visit_with(self);
        }
        if let Body::Block(body) = body {
            let statements: Vec<&ast::Stmt> = body.iter().collect();
            self.hoist_vars(statements.iter().copied());
            self.statements(&statements);
            if returns_value(body) && completes_all(&statements) && !void_return(typed_return) {
                let at = name.map_or(Span::new(span.lo, span.lo + BytePos(1)), |name| name.span);
                self.report(
                    Lint::ImplicitReturn,
                    at,
                    "not every path through this function returns a value".into(),
                    Some("end it with a `return`, or make every `return` return nothing".into()),
                );
            }
        }
        self.pop();
        self.functions.pop();
        if !arrow {
            self.this.pop();
        }
    }

    fn implicit_any(&mut self, param: &ast::Pat) {
        let (annotated, name) = match param {
            ast::Pat::Ident(binding) => {
                (binding.type_ann.is_some(), Some(binding.id.sym.to_string()))
            }
            ast::Pat::Rest(rest) => (rest.type_ann.is_some(), None),
            ast::Pat::Array(array) => (array.type_ann.is_some(), None),
            ast::Pat::Object(object) => (object.type_ann.is_some(), None),
            // A default gives the type.
            _ => return,
        };
        if annotated {
            return;
        }
        let message = match &name {
            Some(name) => format!("parameter `{name}` implicitly has type `any`"),
            None => "this parameter implicitly has type `any`".into(),
        };
        self.report(
            Lint::ImplicitAny,
            param.span(),
            message,
            Some("give it a type annotation, such as `: number`".into()),
        );
    }

    fn assign_target(&mut self, target: &ast::AssignTarget, compound: bool) {
        match target {
            ast::AssignTarget::Simple(ast::SimpleAssignTarget::Ident(binding)) => {
                if compound {
                    self.read(&binding.id, false);
                }
                self.write(&binding.id);
            }
            ast::AssignTarget::Simple(simple) => simple.visit_with(self),
            ast::AssignTarget::Pat(pattern) => match pattern {
                ast::AssignTargetPat::Array(array) => {
                    for element in array.elems.iter().flatten() {
                        self.assign_pattern(element);
                    }
                }
                ast::AssignTargetPat::Object(object) => self.assign_object(object),
                ast::AssignTargetPat::Invalid(_) => {}
            },
        }
    }

    fn assign_object(&mut self, object: &ast::ObjectPat) {
        for prop in &object.props {
            match prop {
                ast::ObjectPatProp::KeyValue(pair) => {
                    pair.key.visit_with(self);
                    self.assign_pattern(&pair.value);
                }
                ast::ObjectPatProp::Assign(assign) => {
                    self.write(&assign.key.id);
                    if let Some(value) = &assign.value {
                        value.visit_with(self);
                    }
                }
                ast::ObjectPatProp::Rest(rest) => self.assign_pattern(&rest.arg),
            }
        }
    }

    fn assign_pattern(&mut self, pattern: &ast::Pat) {
        match pattern {
            ast::Pat::Ident(binding) => self.write(&binding.id),
            ast::Pat::Array(array) => {
                for element in array.elems.iter().flatten() {
                    self.assign_pattern(element);
                }
            }
            ast::Pat::Object(object) => self.assign_object(object),
            ast::Pat::Rest(rest) => self.assign_pattern(&rest.arg),
            ast::Pat::Assign(assign) => {
                self.assign_pattern(&assign.left);
                assign.right.visit_with(self);
            }
            ast::Pat::Expr(expr) => expr.visit_with(self),
            ast::Pat::Invalid(_) => {}
        }
    }

    fn duplicate_keys(&mut self, object: &ast::ObjectLit) {
        let mut seen: HashMap<String, &'static str> = HashMap::new();
        for prop in &object.props {
            let ast::PropOrSpread::Prop(prop) = prop else {
                // A spread may bring any key: later keys legitimately override it.
                seen.clear();
                continue;
            };
            let (key, kind, span) = match &**prop {
                ast::Prop::Shorthand(ident) => (Some(ident.sym.to_string()), "value", ident.span),
                ast::Prop::KeyValue(pair) => (static_key(&pair.key), "value", pair.key.span()),
                ast::Prop::Method(method) => (static_key(&method.key), "value", method.key.span()),
                ast::Prop::Getter(getter) => (static_key(&getter.key), "get", getter.key.span()),
                ast::Prop::Setter(setter) => (static_key(&setter.key), "set", setter.key.span()),
                ast::Prop::Assign(_) => (None, "value", object.span),
            };
            let Some(key) = key else {
                continue;
            };
            match seen.get(&key) {
                // A getter and a setter make one property.
                Some(&previous)
                    if (previous, kind) == ("get", "set") || (previous, kind) == ("set", "get") =>
                {
                    seen.insert(key, "pair");
                }
                Some(_) => {
                    self.report(
                        Lint::DuplicateKey,
                        span,
                        format!("the key `{key}` is given twice: the later one wins"),
                        Some("remove one of them".into()),
                    );
                }
                None => {
                    seen.insert(key, kind);
                }
            }
        }
    }
}

/// A property name known at compile time.
fn static_key(key: &ast::PropName) -> Option<String> {
    Some(match key {
        ast::PropName::Ident(name) => name.sym.to_string(),
        ast::PropName::Str(name) => name.value.to_string_lossy().into_owned(),
        ast::PropName::Num(number) => {
            let value = number.value;
            if value.fract() == 0.0 && value.abs() < 1e21 {
                format!("{value:.0}")
            } else {
                value.to_string()
            }
        }
        _ => return None,
    })
}

/// A return type that allows falling off the end.
fn void_return(annotation: Option<&ast::TsTypeAnn>) -> bool {
    let Some(annotation) = annotation else {
        return false;
    };
    match &*annotation.type_ann {
        ast::TsType::TsKeywordType(keyword) => matches!(
            keyword.kind,
            ast::TsKeywordTypeKind::TsVoidKeyword
                | ast::TsKeywordTypeKind::TsUndefinedKeyword
                | ast::TsKeywordTypeKind::TsAnyKeyword
                | ast::TsKeywordTypeKind::TsUnknownKeyword
        ),
        ast::TsType::TsUnionOrIntersectionType(ast::TsUnionOrIntersectionType::TsUnionType(union)) => {
            union.types.iter().any(|ty| {
                matches!(&**ty, ast::TsType::TsKeywordType(keyword)
                    if matches!(keyword.kind, ast::TsKeywordTypeKind::TsVoidKeyword | ast::TsKeywordTypeKind::TsUndefinedKeyword))
            })
        }
        _ => false,
    }
}

/// The names a binding pattern declares.
fn pattern_names(pattern: &ast::Pat) -> Vec<&ast::Ident> {
    let mut out = Vec::new();
    collect_names(pattern, &mut out);
    out
}

fn collect_names<'p>(pattern: &'p ast::Pat, out: &mut Vec<&'p ast::Ident>) {
    match pattern {
        ast::Pat::Ident(binding) => out.push(&binding.id),
        ast::Pat::Array(array) => {
            for element in array.elems.iter().flatten() {
                collect_names(element, out);
            }
        }
        ast::Pat::Object(object) => {
            for prop in &object.props {
                match prop {
                    ast::ObjectPatProp::KeyValue(pair) => collect_names(&pair.value, out),
                    ast::ObjectPatProp::Assign(assign) => out.push(&assign.key.id),
                    ast::ObjectPatProp::Rest(rest) => collect_names(&rest.arg, out),
                }
            }
        }
        ast::Pat::Rest(rest) => collect_names(&rest.arg, out),
        ast::Pat::Assign(assign) => collect_names(&assign.left, out),
        ast::Pat::Expr(_) | ast::Pat::Invalid(_) => {}
    }
}

/// The `var` names in statements, not inside nested functions; with whether each is
/// `declare`d.
#[derive(Default)]
struct Vars(Vec<(ast::Ident, bool)>);

impl Visit for Vars {
    fn visit_var_decl(&mut self, declaration: &ast::VarDecl) {
        if declaration.kind == ast::VarDeclKind::Var {
            for declarator in &declaration.decls {
                for ident in pattern_names(&declarator.name) {
                    self.0.push((ident.clone(), declaration.declare));
                }
            }
        }
        declaration.visit_children_with(self);
    }
    fn visit_function(&mut self, _: &ast::Function) {}
    fn visit_arrow_expr(&mut self, _: &ast::ArrowExpr) {}
    fn visit_class(&mut self, _: &ast::Class) {}
}

/// Whether a function body has a `return` with a value (not in nested functions).
fn returns_value(statements: &[ast::Stmt]) -> bool {
    #[derive(Default)]
    struct Finder(bool);
    impl Visit for Finder {
        fn visit_return_stmt(&mut self, statement: &ast::ReturnStmt) {
            self.0 |= statement.arg.is_some();
        }
        fn visit_function(&mut self, _: &ast::Function) {}
        fn visit_arrow_expr(&mut self, _: &ast::ArrowExpr) {}
        fn visit_class(&mut self, _: &ast::Class) {}
    }
    let mut finder = Finder::default();
    for statement in statements {
        statement.visit_with(&mut finder);
    }
    finder.0
}

/// Whether `statement` can finish and let the next one run (a conservative yes).
fn completes(statement: &ast::Stmt) -> bool {
    match statement {
        ast::Stmt::Return(_)
        | ast::Stmt::Throw(_)
        | ast::Stmt::Break(_)
        | ast::Stmt::Continue(_) => false,
        ast::Stmt::Block(block) => completes_all(&block.stmts.iter().collect::<Vec<_>>()),
        ast::Stmt::If(statement) => {
            completes(&statement.cons) || statement.alt.as_ref().is_none_or(|alt| completes(alt))
        }
        ast::Stmt::Try(statement) => {
            let finally = statement
                .finalizer
                .as_ref()
                .is_none_or(|block| completes_all(&block.stmts.iter().collect::<Vec<_>>()));
            let body = completes_all(&statement.block.stmts.iter().collect::<Vec<_>>());
            let handler = statement.handler.as_ref().is_some_and(|handler| {
                completes_all(&handler.body.stmts.iter().collect::<Vec<_>>())
            });
            finally && (body || handler)
        }
        _ => true,
    }
}

fn completes_all(statements: &[&ast::Stmt]) -> bool {
    statements.iter().all(|statement| completes(statement))
}

impl Visit for Checker<'_> {
    // Types are not code.
    fn visit_ts_type(&mut self, _: &ast::TsType) {}
    fn visit_ts_type_ann(&mut self, _: &ast::TsTypeAnn) {}
    fn visit_ts_type_param_decl(&mut self, _: &ast::TsTypeParamDecl) {}
    fn visit_ts_type_param_instantiation(&mut self, _: &ast::TsTypeParamInstantiation) {}
    fn visit_ts_interface_decl(&mut self, _: &ast::TsInterfaceDecl) {}
    fn visit_ts_type_alias_decl(&mut self, _: &ast::TsTypeAliasDecl) {}
    fn visit_ts_module_decl(&mut self, _: &ast::TsModuleDecl) {}
    /// Member initializers read the names around them; members name each other too.
    fn visit_ts_enum_decl(&mut self, declaration: &ast::TsEnumDecl) {
        if declaration.declare {
            return;
        }
        self.push();
        for member in &declaration.members {
            if let ast::TsEnumMemberId::Ident(name) = &member.id {
                self.declare(name, Kind::InnerName, BytePos(0));
            }
        }
        for member in &declaration.members {
            if let Some(init) = &member.init {
                init.visit_with(self);
            }
        }
        self.scopes.pop();
    }
    // A decorator reads its expression (`@logged` uses `logged`).
    fn visit_decorator(&mut self, decorator: &ast::Decorator) {
        decorator.expr.visit_with(self);
    }

    fn visit_block_stmt(&mut self, block: &ast::BlockStmt) {
        self.push();
        let statements: Vec<&ast::Stmt> = block.stmts.iter().collect();
        self.statements(&statements);
        self.pop();
    }

    fn visit_var_decl(&mut self, declaration: &ast::VarDecl) {
        if declaration.declare {
            return;
        }
        for declarator in &declaration.decls {
            declarator.name.visit_with(self);
            let Some(init) = &declarator.init else {
                continue;
            };
            // `const f = (x) => ...`: nothing types `x` unless the binding is annotated.
            let annotated =
                matches!(&declarator.name, ast::Pat::Ident(binding) if binding.type_ann.is_some());
            match &**init {
                ast::Expr::Arrow(arrow) if !annotated => self.arrow(arrow, true),
                ast::Expr::Fn(function) if !annotated => {
                    self.function_expr(function, true, This::Plain)
                }
                _ => init.visit_with(self),
            }
        }
    }

    fn visit_for_stmt(&mut self, statement: &ast::ForStmt) {
        self.push();
        if let Some(ast::VarDeclOrExpr::VarDecl(declaration)) = &statement.init {
            self.hoist_decl(&ast::Decl::Var(declaration.clone()), false);
        }
        statement.visit_children_with(self);
        self.pop();
    }

    fn visit_for_of_stmt(&mut self, statement: &ast::ForOfStmt) {
        self.for_each(&statement.left, &statement.right, &statement.body);
    }

    fn visit_for_in_stmt(&mut self, statement: &ast::ForInStmt) {
        self.for_each(&statement.left, &statement.right, &statement.body);
    }

    fn visit_catch_clause(&mut self, clause: &ast::CatchClause) {
        self.push();
        if let Some(param) = &clause.param {
            for ident in pattern_names(param) {
                self.declare(ident, Kind::Catch, BytePos(0));
            }
            param.visit_with(self);
        }
        clause.body.visit_with(self);
        self.pop();
    }

    fn visit_switch_stmt(&mut self, statement: &ast::SwitchStmt) {
        statement.discriminant.visit_with(self);
        self.push();
        for case in &statement.cases {
            for item in &case.cons {
                if let ast::Stmt::Decl(decl) = item {
                    self.hoist_decl(decl, false);
                }
            }
        }
        let last = statement.cases.len().saturating_sub(1);
        for (i, case) in statement.cases.iter().enumerate() {
            if let Some(test) = &case.test {
                test.visit_with(self);
            }
            let statements: Vec<&ast::Stmt> = case.cons.iter().collect();
            self.unreachable(&statements);
            for item in &statements {
                item.visit_with(self);
            }
            if i < last && !statements.is_empty() && completes_all(&statements) {
                let at = case.test.as_ref().map_or(case.span, |test| test.span());
                self.report(
                    Lint::SwitchFallthrough,
                    at,
                    "this case runs on into the next one".into(),
                    Some("end it with `break`, `return` or `throw`".into()),
                );
            }
        }
        self.pop();
    }

    fn visit_fn_decl(&mut self, declaration: &ast::FnDecl) {
        if declaration.declare {
            return;
        }
        let function = &declaration.function;
        let params: Vec<&ast::Pat> = function.params.iter().map(|param| &param.pat).collect();
        self.this_param = function.this_param.is_some();
        self.function(
            Some(&declaration.ident),
            &params,
            Body::block(function.body.as_ref()),
            Some(This::Plain),
            function.return_type.as_deref(),
            function.body.is_some(),
            function.span,
        );
    }

    fn visit_class(&mut self, class: &ast::Class) {
        // Decorators first, as they evaluate: the class's, then its members'.
        struct Decorators<'a>(Vec<&'a ast::Expr>);
        impl<'a> Decorators<'a> {
            fn of(class: &'a ast::Class) -> Vec<&'a ast::Expr> {
                let mut found = Decorators(class.decorators.iter().map(|d| &*d.expr).collect());
                for member in &class.body {
                    let list: &[ast::Decorator] = match member {
                        ast::ClassMember::Method(method) => &method.function.decorators,
                        ast::ClassMember::PrivateMethod(method) => &method.function.decorators,
                        ast::ClassMember::ClassProp(prop) => &prop.decorators,
                        ast::ClassMember::PrivateProp(prop) => &prop.decorators,
                        ast::ClassMember::AutoAccessor(accessor) => &accessor.decorators,
                        _ => &[],
                    };
                    found.0.extend(list.iter().map(|d| &*d.expr));
                }
                found.0
            }
        }
        for decorator in Decorators::of(class) {
            decorator.visit_with(self);
        }
        if let Some(parent) = &class.super_class {
            parent.visit_with(self);
        }
        for member in &class.body {
            match member {
                ast::ClassMember::Constructor(ctor) => {
                    let mut used = Vec::new();
                    let params: Vec<ast::Pat> = ctor
                        .params
                        .iter()
                        .map(|param| match param {
                            ast::ParamOrTsParamProp::Param(param) => param.pat.clone(),
                            // A parameter property is used: it becomes a field.
                            ast::ParamOrTsParamProp::TsParamProp(prop) => {
                                let pattern = match &prop.param {
                                    ast::TsParamPropParam::Ident(binding) => {
                                        ast::Pat::Ident(binding.clone())
                                    }
                                    ast::TsParamPropParam::Assign(assign) => {
                                        ast::Pat::Assign(assign.clone())
                                    }
                                };
                                used.extend(
                                    pattern_names(&pattern)
                                        .iter()
                                        .map(|ident| ident.sym.to_string()),
                                );
                                pattern
                            }
                        })
                        .collect();
                    let params: Vec<&ast::Pat> = params.iter().collect();
                    self.used_params = used;
                    self.function(
                        None,
                        &params,
                        Body::block(ctor.body.as_ref()),
                        Some(This::Known),
                        None,
                        ctor.body.is_some(),
                        ctor.span,
                    );
                }
                ast::ClassMember::Method(method) => {
                    method.key.visit_with(self);
                    let function = &method.function;
                    let params: Vec<&ast::Pat> =
                        function.params.iter().map(|param| &param.pat).collect();
                    self.function(
                        None,
                        &params,
                        Body::block(function.body.as_ref()),
                        Some(This::Known),
                        function.return_type.as_deref(),
                        function.body.is_some(),
                        function.span,
                    );
                }
                ast::ClassMember::PrivateMethod(method) => {
                    let function = &method.function;
                    let params: Vec<&ast::Pat> =
                        function.params.iter().map(|param| &param.pat).collect();
                    self.function(
                        None,
                        &params,
                        Body::block(function.body.as_ref()),
                        Some(This::Known),
                        function.return_type.as_deref(),
                        function.body.is_some(),
                        function.span,
                    );
                }
                ast::ClassMember::ClassProp(prop) => {
                    prop.key.visit_with(self);
                    if let Some(value) = &prop.value {
                        self.this.push(This::Known);
                        self.functions.push(self.next_function);
                        self.next_function += 1;
                        value.visit_with(self);
                        self.functions.pop();
                        self.this.pop();
                    }
                }
                ast::ClassMember::PrivateProp(prop) => {
                    if let Some(value) = &prop.value {
                        self.this.push(This::Known);
                        self.functions.push(self.next_function);
                        self.next_function += 1;
                        value.visit_with(self);
                        self.functions.pop();
                        self.this.pop();
                    }
                }
                ast::ClassMember::StaticBlock(block) => {
                    self.this.push(This::Known);
                    self.functions.push(self.next_function);
                    self.next_function += 1;
                    block.body.visit_with(self);
                    self.functions.pop();
                    self.this.pop();
                }
                _ => {}
            }
        }
    }

    fn visit_class_decl(&mut self, declaration: &ast::ClassDecl) {
        if declaration.declare {
            return;
        }
        self.push();
        self.declare(&declaration.ident, Kind::InnerName, BytePos(0));
        // The inner name counts as a use only when the class uses it.
        declaration.class.visit_with(self);
        self.scopes.pop();
    }

    fn visit_class_expr(&mut self, expression: &ast::ClassExpr) {
        self.push();
        if let Some(ident) = &expression.ident {
            self.declare(ident, Kind::InnerName, BytePos(0));
        }
        expression.class.visit_with(self);
        self.scopes.pop();
    }

    fn visit_arrow_expr(&mut self, arrow: &ast::ArrowExpr) {
        self.arrow(arrow, false);
    }

    fn visit_fn_expr(&mut self, expression: &ast::FnExpr) {
        self.function_expr(expression, false, This::Plain);
    }

    fn visit_prop(&mut self, prop: &ast::Prop) {
        match prop {
            ast::Prop::Shorthand(ident) => self.read(ident, false),
            ast::Prop::Method(method) => {
                method.key.visit_with(self);
                let function = &method.function;
                let params: Vec<&ast::Pat> =
                    function.params.iter().map(|param| &param.pat).collect();
                self.function(
                    None,
                    &params,
                    Body::block(function.body.as_ref()),
                    Some(This::Known),
                    function.return_type.as_deref(),
                    false,
                    function.span,
                );
            }
            ast::Prop::Getter(getter) => {
                getter.key.visit_with(self);
                self.function(
                    None,
                    &[],
                    Body::block(getter.function.body.as_ref()),
                    Some(This::Known),
                    getter.function.return_type.as_deref(),
                    false,
                    getter.span,
                );
            }
            ast::Prop::Setter(setter) => {
                setter.key.visit_with(self);
                let params: Vec<&ast::Pat> = setter
                    .function
                    .params
                    .iter()
                    .map(|param| &param.pat)
                    .collect();
                self.function(
                    None,
                    &params,
                    Body::block(setter.function.body.as_ref()),
                    Some(This::Known),
                    None,
                    false,
                    setter.span,
                );
            }
            ast::Prop::KeyValue(pair) => {
                pair.key.visit_with(self);
                // `{ m: function () { this } }`: `this` is the object.
                match &*pair.value {
                    ast::Expr::Fn(function) => self.function_expr(function, false, This::Known),
                    value => value.visit_with(self),
                }
            }
            _ => prop.visit_children_with(self),
        }
    }

    fn visit_expr(&mut self, expression: &ast::Expr) {
        match expression {
            ast::Expr::Ident(ident) => self.read(ident, false),
            ast::Expr::Unary(unary) if unary.op == ast::UnaryOp::TypeOf => match &*unary.arg {
                ast::Expr::Ident(ident) => self.read(ident, true),
                arg => arg.visit_with(self),
            },
            ast::Expr::Assign(assign) => {
                self.assign_target(&assign.left, assign.op != ast::AssignOp::Assign);
                assign.right.visit_with(self);
            }
            ast::Expr::Update(update) => match &*update.arg {
                ast::Expr::Ident(ident) => {
                    self.read(ident, false);
                    self.write(ident);
                }
                arg => arg.visit_with(self),
            },
            ast::Expr::Call(call) => {
                if let ast::Callee::Expr(callee) = &call.callee
                    && let ast::Expr::Ident(ident) = &**callee
                    && let Some(id) = self.resolve(&ident.sym)
                    && matches!(self.bindings[id].kind, Kind::Class | Kind::InnerName)
                    && self.bindings[id].ready != BytePos(0)
                {
                    let name = ident.sym.to_string();
                    self.report(
                        Lint::ClassCallWithoutNew,
                        ident.span,
                        format!("`{name}` is a class: calling it without `new` is a TypeError"),
                        Some(format!("create one with `new {name}(...)`")),
                    );
                }
                call.visit_children_with(self);
            }
            ast::Expr::Bin(binary)
                if matches!(
                    binary.op,
                    ast::BinaryOp::EqEqEq
                        | ast::BinaryOp::NotEqEq
                        | ast::BinaryOp::Lt
                        | ast::BinaryOp::LtEq
                        | ast::BinaryOp::Gt
                        | ast::BinaryOp::GtEq
                ) && (self.is_nan(&binary.left) || self.is_nan(&binary.right)) =>
            {
                self.report_nan(binary);
                binary.visit_children_with(self);
            }
            ast::Expr::Bin(binary)
                if matches!(binary.op, ast::BinaryOp::EqEq | ast::BinaryOp::NotEq) =>
            {
                if self.is_nan(&binary.left) || self.is_nan(&binary.right) {
                    self.report_nan(binary);
                }
                let null = |expr: &ast::Expr| matches!(expr, ast::Expr::Lit(ast::Lit::Null(_)));
                if !null(&binary.left) && !null(&binary.right) {
                    let op = if binary.op == ast::BinaryOp::EqEq {
                        "=="
                    } else {
                        "!="
                    };
                    let strict = if binary.op == ast::BinaryOp::EqEq {
                        "==="
                    } else {
                        "!=="
                    };
                    self.report(
                        Lint::LooseEquality,
                        binary.span,
                        format!("`{op}` converts its operands before comparing"),
                        Some(format!("use `{strict}`")),
                    );
                }
                binary.visit_children_with(self);
            }
            ast::Expr::This(this) => {
                if self.typescript && self.this.last() == Some(&This::Plain) {
                    self.report(
                        Lint::ImplicitThis,
                        this.span,
                        "`this` implicitly has type `any` in a plain function".into(),
                        Some(
                            "add a `this: Type` parameter, or use a method or an arrow function"
                                .into(),
                        ),
                    );
                }
            }
            ast::Expr::Object(object) => {
                self.duplicate_keys(object);
                object.visit_children_with(self);
            }
            _ => expression.visit_children_with(self),
        }
    }
}

impl Checker<'_> {
    /// `NaN` or `Number.NaN`, when nothing in the file declares those names.
    fn is_nan(&self, expr: &ast::Expr) -> bool {
        match expr.unwrap_parens() {
            ast::Expr::Ident(ident) => ident.sym == "NaN" && self.resolve("NaN").is_none(),
            ast::Expr::Member(member) => {
                matches!(&*member.obj, ast::Expr::Ident(object) if object.sym == "Number" && self.resolve("Number").is_none())
                    && matches!(&member.prop, ast::MemberProp::Ident(prop) if prop.sym == "NaN")
            }
            _ => false,
        }
    }

    fn report_nan(&mut self, binary: &ast::BinExpr) {
        let always = match binary.op {
            ast::BinaryOp::NotEq | ast::BinaryOp::NotEqEq => "true",
            _ => "false",
        };
        self.report(
            Lint::UseIsnan,
            binary.span,
            format!("this comparison with `NaN` is always {always}: `NaN` equals nothing, itself included"),
            Some("use `Number.isNaN(x)`".into()),
        );
    }

    fn for_each(&mut self, left: &ast::ForHead, right: &ast::Expr, body: &ast::Stmt) {
        self.push();
        match left {
            ast::ForHead::VarDecl(declaration) => {
                if declaration.kind != ast::VarDeclKind::Var {
                    let kind = if declaration.kind == ast::VarDeclKind::Const {
                        Kind::Const
                    } else {
                        Kind::Let
                    };
                    for declarator in &declaration.decls {
                        for ident in pattern_names(&declarator.name) {
                            // Ready from the start of each iteration: the right side ran.
                            self.declare(ident, kind, right.span().hi);
                        }
                    }
                }
                declaration.visit_with(self);
            }
            ast::ForHead::Pat(pattern) => self.assign_pattern(pattern),
            ast::ForHead::UsingDecl(declaration) => declaration.visit_with(self),
        }
        right.visit_with(self);
        body.visit_with(self);
        self.pop();
    }

    fn arrow(&mut self, arrow: &ast::ArrowExpr, check_any: bool) {
        let params: Vec<&ast::Pat> = arrow.params.iter().collect();
        let body = match &*arrow.body {
            ast::ArrowFunctionBody::FunctionBody(block) => Body::Block(&block.stmts),
            ast::ArrowFunctionBody::Expr(expression) => Body::Expr(expression),
        };
        self.function(
            None,
            &params,
            body,
            None,
            arrow.return_type.as_deref(),
            check_any,
            arrow.span,
        );
    }

    fn function_expr(&mut self, expression: &ast::FnExpr, check_any: bool, this: This) {
        self.push();
        if let Some(ident) = &expression.ident {
            self.declare(ident, Kind::InnerName, BytePos(0));
        }
        let function = &expression.function;
        let params: Vec<&ast::Pat> = function.params.iter().map(|param| &param.pat).collect();
        self.this_param = function.this_param.is_some();
        self.function(
            expression.ident.as_ref(),
            &params,
            Body::block(function.body.as_ref()),
            Some(this),
            function.return_type.as_deref(),
            check_any,
            function.span,
        );
        self.scopes.pop();
    }
}

#[cfg(feature = "clap")]
pub mod repl;
