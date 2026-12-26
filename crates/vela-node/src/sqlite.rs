//! Node's `internalBinding('sqlite')`, its `src/node_sqlite.cc`: databases, their statements,
//! tag stores and sessions, over [vela_sys::sqlite].
//!
//! SQLite calls JavaScript back: functions of SQL's, tables, the authorizer. A call of SQLite
//! that can do so is made in [inside], and what it calls back runs in [script]. What JavaScript
//! throws there waits in [PENDING] until SQLite has returned, and is thrown on whatever SQLite
//! made of it.

use crate::calls::Calls;
use crate::handles::Handles;
use crate::permission::{self, Scope};
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::ffi::{CStr, CString};
use std::rc::{Rc, Weak};
use vela_host::{ErrorKind, Persistent, Registry, Resolver, Threads, coded_error};
use vela_sys::sqlite::{self as sys, Backup, Connection, Context, Datum, Setting, Stopped};
use vela_vm::{Arguments, Cx, Function, Invocation, JsValue, Kind, Object, RunError, Throw, WeakRoot};

type Answer = Result<JsValue, Throw>;

thread_local! {
    static CALLS: Calls = const { Calls::new() };
    /// Whether there is something in [PENDING].
    static THREW: Cell<bool> = const { Cell::new(false) };
    /// What JavaScript threw in the innermost call of SQLite.
    static PENDING: RefCell<Option<Pending>> = const { RefCell::new(None) };
    /// Every database that has not been collected.
    static DATABASES: RefCell<Vec<Weak<Database>>> = const { RefCell::new(Vec::new()) };
    /// Weak roots of databases that are gone.
    static LAPSED: RefCell<Vec<WeakRoot>> = const { RefCell::new(Vec::new()) };
    static BACKUPS: RefCell<Handles<Backup>> = const { RefCell::new(Handles::new()) };
    static BINDING: RefCell<Option<Rc<Binding>>> = const { RefCell::new(None) };
    /// Whether somebody listens to the channel `sqlite.db.query`.
    static TRACED: Cell<bool> = const { Cell::new(false) };
}

enum Pending {
    Value(Persistent<JsValue>),
    /// Of what a table's iterator did when it was ended: an error of SQLite's outranks it.
    Cleanup(Persistent<JsValue>),
    /// Not for JavaScript to catch, as `process.exit()` is.
    Vm(RunError),
}

/// What a call of SQLite came to.
trait Outcome {
    fn is_error(&self) -> bool;
}

impl Outcome for () {
    fn is_error(&self) -> bool {
        false
    }
}

impl Outcome for i32 {
    fn is_error(&self) -> bool {
        !matches!(*self, sys::SQLITE_OK | sys::SQLITE_ROW | sys::SQLITE_DONE)
    }
}

impl<T, E> Outcome for Result<T, E> {
    fn is_error(&self) -> bool {
        self.is_err()
    }
}

impl<T: Outcome> Outcome for Option<T> {
    fn is_error(&self) -> bool {
        self.as_ref().is_some_and(T::is_error)
    }
}

/// What the module's JavaScript gives, and objects to make others like.
struct Binding {
    /// `{ changes, lastInsertRowid }`
    run: Persistent<JsValue>,
    /// `{ done, value }`
    step: Persistent<JsValue>,
    column: Persistent<JsValue>,
    /// `Object.keys`
    keys: Persistent<Function>,
    /// `Object.hasOwn`
    has_own: Persistent<Function>,
    /// The `limits` of a database.
    limits: Persistent<Function>,
    /// Tells the channel's subscribers.
    publish: Persistent<Function>,
}

fn binding() -> Rc<Binding> {
    BINDING.with_borrow(Clone::clone).expect("the module makes the classes only once it has set this")
}

// Errors.

fn state(cx: &mut Cx, message: &str) -> Throw {
    coded_error(cx, ErrorKind::Error, message, "ERR_INVALID_STATE")
}

fn arg_type(cx: &mut Cx, message: &str) -> Throw {
    coded_error(cx, ErrorKind::TypeError, message, "ERR_INVALID_ARG_TYPE")
}

fn arg_value(cx: &mut Cx, message: &str) -> Throw {
    coded_error(cx, ErrorKind::TypeError, message, "ERR_INVALID_ARG_VALUE")
}

fn out_of_range(cx: &mut Cx, message: &str) -> Throw {
    coded_error(cx, ErrorKind::RangeError, message, "ERR_OUT_OF_RANGE")
}

/// An error of SQLite's: its message, and its code and what that means when they are known.
fn sqlite_error(cx: &mut Cx, message: &str, code: Option<i32>, meaning: Option<&str>) -> Result<Object, Throw> {
    // It can have all of a statement in it.
    fits(cx, message.len())?;
    let error = cx.new_error(ErrorKind::Error, message)?;
    let name = cx.string("ERR_SQLITE_ERROR")?;
    cx.set(error, "code", name)?;
    if let Some(code) = code {
        cx.set(error, "errcode", cx.number(code.into()))?;
    }
    if let Some(meaning) = meaning {
        let meaning = cx.string(meaning)?;
        cx.set(error, "errstr", meaning)?;
    }
    Ok(error)
}

fn failure_object(cx: &mut Cx, failure: &sys::Failure) -> Result<Object, Throw> {
    sqlite_error(cx, &failure.message, Some(failure.code), Some(&sys::describe(failure.code)))
}

fn failed(cx: &mut Cx, failure: &sys::Failure) -> Throw {
    failure_object(cx, failure).map_or_else(|thrown| thrown, |error| Throw::Value(error.value()))
}

#[inline]
fn check(cx: &mut Cx, connection: &Connection, code: i32) -> Result<(), Throw> {
    if code == sys::SQLITE_OK { Ok(()) } else { Err(failed(cx, &connection.failure())) }
}

// Calls of SQLite and of JavaScript, one inside the other.

/// Runs `f`, SQLite's work, which can call JavaScript. That spends every handle made before.
fn inside<R: Outcome>(cx: &mut Cx, f: impl FnOnce() -> R) -> Result<R, Throw> {
    let outer = if THREW.replace(false) { PENDING.take() } else { None };
    let result = CALLS.with(|calls| calls.enter(cx, f));
    if !THREW.replace(outer.is_some()) {
        if outer.is_some() {
            PENDING.set(outer);
        }
        return Ok(result);
    }
    match PENDING.replace(outer) {
        None => Ok(result),
        Some(Pending::Cleanup(_)) if result.is_error() => Ok(result),
        Some(Pending::Value(value) | Pending::Cleanup(value)) => Err(Throw::Value(value.get(cx)?)),
        Some(Pending::Vm(error)) => Err(Throw::Vm(error)),
    }
}

/// Runs `f`, which calls JavaScript, inside a call of SQLite. None when it may not, as when
/// something was thrown already, or threw itself.
fn script<R>(f: impl FnOnce(&mut Cx) -> Result<R, Throw>) -> Option<R> {
    if THREW.get() {
        return None;
    }
    let run = |cx: &mut Cx<'_>| {
        let handles = cx.handles_len();
        let result = f(cx);
        cx.truncate_handles(handles);
        let thrown = match result {
            Ok(result) => return Some(result),
            Err(thrown) => cx.catch(thrown).and_then(|value| Persistent::new(cx, value)),
        };
        THREW.set(true);
        PENDING.set(Some(match thrown {
            Ok(value) => Pending::Value(value),
            Err(Throw::Vm(error)) => Pending::Vm(error),
            Err(_) => unreachable!("[Cx::catch] and roots fail with the VM's errors"),
        }));
        None
    };
    CALLS.try_with(|calls| calls.with(run)).ok()??
}

/// Counts for as long as it lives.
struct During<'a>(&'a Cell<u32>);

impl<'a> During<'a> {
    fn new(count: &'a Cell<u32>) -> Self {
        count.set(count.get() + 1);
        Self(count)
    }
}

impl Drop for During<'_> {
    fn drop(&mut self) {
        self.0.set(self.0.get() - 1);
    }
}

// Values.

/// `text` up to its first NUL, where C takes it to end.
fn c_string(text: impl Into<Vec<u8>>) -> CString {
    let mut bytes = text.into();
    if let Some(end) = bytes.iter().position(|byte| *byte == 0) {
        bytes.truncate(end);
    }
    CString::new(bytes).unwrap_or_default()
}

fn text(cx: &Cx, value: JsValue) -> Result<Option<String>, Throw> {
    match cx.as_string(value)? {
        Some(string) => cx.to_rust_string(string).map(Some),
        None => Ok(None),
    }
}

/// Whether it is an object, arrays and functions among them.
fn is_object(cx: &Cx, value: JsValue) -> Result<bool, Throw> {
    Ok(matches!(cx.kind(value)?, Kind::Object | Kind::Array | Kind::Function))
}

/// V8's `IsInt32`, which -0 is not.
fn int32(cx: &Cx, value: JsValue) -> Result<Option<i32>, Throw> {
    Ok(cx.as_number(value)?.filter(|number| f64::from(*number as i32).to_bits() == number.to_bits()).map(|number| number as i32))
}

/// Whether `if (value)` holds.
fn truthy(cx: &Cx, value: JsValue) -> Result<bool, Throw> {
    Ok(match cx.kind(value)? {
        Kind::Undefined | Kind::Null => false,
        Kind::Boolean => cx.as_bool(value)? == Some(true),
        Kind::Number => cx.as_number(value)?.is_some_and(|number| number != 0.0 && !number.is_nan()),
        Kind::String => match cx.as_string(value)? {
            Some(string) => cx.utf8_len(string)? > 0,
            None => false,
        },
        Kind::BigInt => cx.as_bigint(value)?.is_some_and(|number| number != 0.into()),
        _ => true,
    })
}

fn integer(cx: &mut Cx, value: i64, big: bool) -> Answer {
    const MAX_SAFE: i64 = (1 << 53) - 1;
    if big {
        return Ok(cx.bigint_from(value));
    }
    if !(-MAX_SAFE..=MAX_SAFE).contains(&value) {
        return Err(out_of_range(cx, &format!("Value is too large to be represented as a JavaScript number: {value}")));
    }
    Ok(cx.number(value as f64))
}

/// Refuses what is longer than V8's longest string.
fn fits(cx: &mut Cx, length: usize) -> Result<(), Throw> {
    const LONGEST: usize = 0x1fff_ffe8;
    if length <= LONGEST {
        return Ok(());
    }
    let message = format!("Cannot create a string longer than 0x{LONGEST:x} characters");
    Err(coded_error(cx, ErrorKind::Error, &message, "ERR_STRING_TOO_LONG"))
}

fn string(cx: &mut Cx, bytes: &[u8]) -> Answer {
    fits(cx, bytes.len())?;
    let text = match std::str::from_utf8(bytes) {
        Ok(text) => cx.string(text)?,
        Err(_) => cx.string(&String::from_utf8_lossy(bytes))?,
    };
    Ok(text.value())
}

fn nullable(cx: &mut Cx, text: Option<&[u8]>) -> Answer {
    text.map_or(Ok(cx.null()), |text| string(cx, text))
}

/// A value of SQLite's in JavaScript, integers as BigInts if `big`.
fn from_datum(cx: &mut Cx, datum: Datum<'_>, big: bool) -> Answer {
    match datum {
        Datum::Null => Ok(cx.null()),
        Datum::Integer(value) => integer(cx, value, big),
        Datum::Real(value) => Ok(cx.number(value)),
        Datum::Text(bytes) => string(cx, bytes),
        Datum::Blob(bytes) => Ok(cx.new_typed_array(bytes)?.value()),
    }
}

/// Why a value is none of SQLite's.
enum Unfit {
    LargeBigInt,
    Other,
}

/// Runs `f` with `value` as SQLite takes it.
fn with_datum<R>(cx: &Cx, value: JsValue, f: impl FnOnce(Datum<'_>) -> R) -> Result<Result<R, Unfit>, Throw> {
    let datum = match cx.kind(value)? {
        Kind::Undefined | Kind::Null => Datum::Null,
        Kind::Number => Datum::Real(cx.as_number(value)?.unwrap_or_default()),
        Kind::Boolean => Datum::Integer((cx.as_bool(value)? == Some(true)).into()),
        Kind::BigInt => match cx.as_bigint(value)?.map(i64::try_from) {
            Some(Ok(value)) => Datum::Integer(value),
            _ => return Ok(Err(Unfit::LargeBigInt)),
        },
        Kind::String => {
            let Some(string) = cx.as_string(value)? else { return Ok(Err(Unfit::Other)) };
            let mut f = Some(f);
            let run = |text: &str| f.take().map(|f| f(Datum::Text(text.as_bytes())));
            if let Some(Some(result)) = cx.with_str(string, run)? {
                return Ok(Ok(result));
            }
            // It has lone surrogates.
            let text = cx.to_rust_string(string)?;
            return Ok(f.take().map(|f| f(Datum::Text(text.as_bytes()))).ok_or(Unfit::Other));
        }
        _ => {
            if let Some(buffer) = cx.as_array_buffer(value)? {
                Datum::Blob(cx.bytes(buffer)?)
            } else if let Some(view) = cx.as_view(value)? {
                let length = view.length * view.kind.map_or(1, |kind| kind.size());
                Datum::Blob(cx.bytes(view.buffer)?.get(view.offset..view.offset + length).unwrap_or_default())
            } else {
                return Ok(Err(Unfit::Other));
            }
        }
    };
    Ok(Ok(f(datum)))
}

/// Gives SQLite what a function of JavaScript's returned.
fn give(cx: &Cx, context: &Context, value: JsValue) -> Result<(), Throw> {
    let unfit = if cx.kind(value)? == Kind::Boolean {
        Err(Unfit::Other)
    } else {
        with_datum(cx, value, |datum| context.result(datum))?
    };
    match unfit {
        Ok(()) => {}
        Err(Unfit::LargeBigInt) => context.error("BigInt value is too large for SQLite"),
        Err(Unfit::Other) if cx.is_promise(value)? => context.error("Asynchronous user-defined functions are not supported"),
        Err(Unfit::Other) => context.error("Returned JavaScript value cannot be converted to a SQLite value"),
    }
    Ok(())
}

// Arguments and options.

/// Property `name` of argument `at`, an object. Getting it can run JavaScript.
fn option(cx: &mut Cx, args: Arguments, at: usize, name: &str) -> Answer {
    let key = cx.string(name)?;
    let options = cx.argument(args, at)?;
    cx.get_value(options, key)
}

fn is_undefined(cx: &Cx, value: JsValue) -> Result<bool, Throw> {
    Ok(cx.kind(value)? == Kind::Undefined)
}

fn bool_option(cx: &mut Cx, args: Arguments, at: usize, name: &str) -> Result<Option<bool>, Throw> {
    let value = option(cx, args, at, name)?;
    match cx.as_bool(value)? {
        None if !is_undefined(cx, value)? => Err(arg_type(cx, &format!("The \"options.{name}\" argument must be a boolean."))),
        value => Ok(value),
    }
}

/// Whether argument `at`, an object of options, is given. `undefined` counts as not given if `optional`.
fn has_options(cx: &mut Cx, args: Arguments, at: usize, optional: bool) -> Result<bool, Throw> {
    let value = cx.argument(args, at)?;
    if at >= args.len() || (optional && is_undefined(cx, value)?) {
        return Ok(false);
    }
    if is_object(cx, value)? { Ok(true) } else { Err(arg_type(cx, "The \"options\" argument must be an object.")) }
}

/// Argument `at`, a string by the name `name`.
fn string_argument(cx: &mut Cx, args: Arguments, at: usize, name: &str) -> Result<String, Throw> {
    let value = cx.argument(args, at)?;
    text(cx, value)?.ok_or_else(|| arg_type(cx, &format!("The \"{name}\" argument must be a string.")))
}

fn bool_argument(cx: &mut Cx, args: Arguments, name: &str) -> Result<bool, Throw> {
    let value = cx.argument(args, 0)?;
    cx.as_bool(value)?.ok_or_else(|| arg_type(cx, &format!("The \"{name}\" argument must be a boolean.")))
}

/// The database that argument 0 names, "main" without one.
fn database_name(cx: &mut Cx, args: Arguments) -> Result<CString, Throw> {
    let value = cx.argument(args, 0)?;
    if is_undefined(cx, value)? { Ok(c"main".into()) } else { string_argument(cx, args, 0, "dbName").map(c_string) }
}

/// The length of a function of JavaScript's, that says how many arguments SQL gives it.
fn length_of(cx: &mut Cx, function: &Persistent<Function>, name: &str) -> Result<i32, Throw> {
    let (key, function) = (cx.string("length")?, function.get(cx)?);
    let length = cx.get_value(function, key)?;
    int32(cx, length)?.ok_or_else(|| arg_type(cx, &format!("The \"{name}.length\" property must be an integer.")))
}

/// A file's path, or its URL, as SQLite takes both.
fn location(cx: &mut Cx, args: Arguments, at: usize) -> Result<CString, Throw> {
    let value = cx.argument(args, at)?;
    let bytes = if let Some(path) = text(cx, value)? {
        Some(path.into_bytes())
    } else if let Some(path) = cx.as_typed_array::<u8>(value)? {
        Some(cx.slice(path)?.to_vec())
    } else if is_object(cx, value)? {
        let href = option(cx, args, at, "href")?;
        match text(cx, href)? {
            Some(href) if !href.contains('\0') => {
                if !crate::url::can_parse(&href) {
                    return Err(coded_error(cx, ErrorKind::TypeError, "Invalid URL", "ERR_INVALID_URL"));
                }
                if !href.starts_with("file:") {
                    return Err(coded_error(cx, ErrorKind::TypeError, "The URL must be of scheme file:", "ERR_INVALID_URL_SCHEME"));
                }
                Some(href.into_bytes())
            }
            _ => None,
        }
    } else {
        None
    };
    bytes
        .and_then(|bytes| CString::new(bytes).ok())
        .ok_or_else(|| arg_type(cx, "The \"path\" argument must be a string, Uint8Array, or URL without null bytes."))
}

// Databases.

struct Config {
    location: CString,
    read_only: bool,
    foreign_keys: bool,
    quoted: bool,
    defensive: Cell<bool>,
    /// Whether extensions can ever be loaded.
    extensions: bool,
    timeout: i32,
    big: bool,
    arrays: bool,
    bare: bool,
    unknown: bool,
    limits: [Cell<Option<i32>>; sys::LIMITS.len()],
}

struct Database {
    config: Config,
    /// None while it is closed.
    connection: RefCell<Option<Rc<Connection>>>,
    /// Its object, which keeps the authorizer. What of the database JavaScript can reach keeps it.
    object: Cell<Option<WeakRoot>>,
    /// Those not collected, by their address: closing the database finalizes them.
    statements: RefCell<HashMap<usize, Weak<Statement>>>,
    is_authorized: Cell<bool>,
    extensions: Cell<bool>,
    /// How many callbacks run, and how many of them are the authorizer's.
    callbacks: Cell<u32>,
    authorizing: Cell<u32>,
    /// Statements are being finalized: nobody is told of them.
    quiet: Cell<u32>,
}

impl Database {
    fn is_open(&self) -> bool {
        self.connection.borrow().is_some()
    }

    fn connection(&self, cx: &mut Cx) -> Result<Rc<Connection>, Throw> {
        let connection = self.connection.borrow().clone();
        connection.ok_or_else(|| state(cx, "database is not open"))
    }

    /// Its connection, unless its authorizer runs: SQLite forbids that to use it.
    fn usable(&self, cx: &mut Cx) -> Result<Rc<Connection>, Throw> {
        let connection = self.connection(cx)?;
        self.not_authorizing(cx)?;
        Ok(connection)
    }

    fn not_authorizing(&self, cx: &mut Cx) -> Result<(), Throw> {
        if self.authorizing.get() > 0 {
            return Err(state(cx, "database cannot be accessed from an authorizer callback"));
        }
        Ok(())
    }

    fn open(self: &Rc<Self>, cx: &mut Cx) -> Result<(), Throw> {
        if self.is_open() {
            return Err(state(cx, "database is already open"));
        }
        let config = &self.config;
        let connection = match inside(cx, || Connection::open(&config.location, config.read_only))? {
            Ok(connection) => connection,
            Err(failure) => return Err(failed(cx, &failure)),
        };
        let settings = [
            (Setting::QuotedData, config.quoted),
            (Setting::QuotedSchema, config.quoted),
            (Setting::ForeignKeys, config.foreign_keys),
            (Setting::Defensive, config.defensive.get()),
        ];
        for (setting, on) in settings {
            let code = connection.set(setting, on);
            check(cx, &connection, code)?;
        }
        connection.set_busy_timeout(config.timeout);
        for (at, limit) in config.limits.iter().enumerate() {
            if let Some(limit) = limit.get() {
                connection.limit(at, limit);
            }
        }
        if self.extensions.get() {
            if permission::enabled() {
                let message = "Cannot load SQLite extensions when the permission model is enabled.";
                return Err(coded_error(cx, ErrorKind::Error, message, "ERR_LOAD_SQLITE_EXTENSION"));
            }
            let code = connection.set(Setting::LoadExtension, true);
            check(cx, &connection, code)?;
        }
        if TRACED.get() {
            connection.set_trace(Some(self.trace()));
        }
        if self.is_authorized.get() {
            let code = connection.set_authorizer(Some(self.ask()));
            check(cx, &connection, code)?;
        }
        *self.connection.borrow_mut() = Some(Rc::new(connection));
        Ok(())
    }

    fn finalize_statements(&self) {
        let statements = self.statements.take();
        let _quiet = During::new(&self.quiet);
        for statement in statements.into_values().filter_map(|statement| statement.upgrade()) {
            statement.raw.finalize();
            statement.names.take();
        }
    }

    fn close(&self) {
        self.finalize_statements();
        if let Some(connection) = self.connection.take() {
            connection.close();
        }
    }

    /// Its object, or `undefined` when that is being collected.
    fn object(&self, cx: &Cx) -> JsValue {
        self.object.get().and_then(|root| cx.weak_rooted(root)).unwrap_or(cx.undefined())
    }

    /// Runs a callback of the database's.
    fn call_back<R>(database: &Weak<Self>, f: impl FnOnce(&mut Cx, &Rc<Self>) -> Result<R, Throw>) -> Option<R> {
        let database = database.upgrade()?;
        let _during = During::new(&database.callbacks);
        script(|cx| f(cx, &database))
    }

    fn trace(self: &Rc<Self>) -> Rc<sys::Trace> {
        let database = Rc::downgrade(self);
        Rc::new(move |sql, nanoseconds| {
            Self::call_back(&database, |cx, database| {
                if database.quiet.get() > 0 || !TRACED.get() {
                    return Ok(());
                }
                let message = cx.new_object_from(cx.null())?;
                let sql = cx.string(sql)?;
                cx.set(message, "sql", sql)?;
                cx.set(message, "database", database.object(cx))?;
                cx.set(message, "duration", cx.number(nanoseconds as f64))?;
                let publish = binding().publish.get(cx)?;
                cx.call(publish, cx.undefined(), &[message.value()])?;
                Ok(())
            });
        })
    }

    /// What asks the authorizer.
    fn ask(self: &Rc<Self>) -> Rc<sys::Authorizer> {
        let database = Rc::downgrade(self);
        Rc::new(move |action, names| {
            let answer = Self::call_back(&database, |cx, database| {
                let _during = During::new(&database.authorizing);
                let mut args = [cx.number(action.into()); 5];
                for (arg, name) in args[1..].iter_mut().zip(names) {
                    *arg = nullable(cx, name.map(CStr::to_bytes))?;
                }
                let authorizer = cx.kept(database.object(cx))?;
                let answer = cx.call(authorizer, cx.undefined(), &args)?;
                match int32(cx, answer)? {
                    None => Err(Throw::type_error("Authorizer callback must return an integer authorization code")),
                    Some(answer @ (sys::SQLITE_OK | sys::SQLITE_DENY | sys::SQLITE_IGNORE)) => Ok(answer),
                    Some(_) => Err(Throw::range_error("Authorizer callback returned a invalid authorization code")),
                }
            });
            answer.unwrap_or(sys::SQLITE_DENY)
        })
    }

    /// Compiles `sql`.
    fn prepare(self: &Rc<Self>, cx: &mut Cx, connection: &Rc<Connection>, sql: &str, kept: bool) -> Result<Rc<Statement>, Throw> {
        let raw = match inside(cx, || sys::Statement::new(connection, sql, kept))? {
            Ok(Some(raw)) => raw,
            Ok(None) => return Err(arg_value(cx, "The SQL query contains no statements.")),
            Err(_) => return Err(failed(cx, &connection.failure())),
        };
        let config = &self.config;
        let statement = Rc::new(Statement {
            raw,
            connection: connection.clone(),
            database: self.clone(),
            big: Cell::new(config.big),
            arrays: Cell::new(config.arrays),
            bare: Cell::new(config.bare),
            unknown: Cell::new(config.unknown),
            bare_names: RefCell::default(),
            names: RefCell::default(),
            resets: Cell::new(0),
            is_stepped: Cell::new(false),
            is_bound: Cell::new(false),
            running: Cell::new(0),
        });
        self.statements.borrow_mut().insert(Rc::as_ptr(&statement).addr(), Rc::downgrade(&statement));
        Ok(statement)
    }
}

impl Drop for Database {
    fn drop(&mut self) {
        // Nothing here runs JavaScript: see [Calls::with].
        self.close();
        let _ = DATABASES.try_with(|databases| databases.borrow_mut().retain(|database| database.strong_count() > 0));
        if let Some(root) = self.object.get() {
            let _ = LAPSED.try_with(|lapsed| lapsed.borrow_mut().push(root));
        }
    }
}

/// The program is over. As in Node, the databases still open are closed when it ended `by_itself`:
/// SQLite then leaves no files of its own beside theirs. Otherwise they are left as they are.
pub fn end(by_itself: bool) {
    let databases = DATABASES.with_borrow(Clone::clone);
    for database in databases.iter().filter_map(Weak::upgrade) {
        if by_itself {
            database.close();
        } else {
            // One that is never let go of is never closed.
            std::mem::forget(database.connection.take());
        }
    }
}

/// Somebody listens to the channel `sqlite.db.query`, or nobody any more.
pub(crate) fn set_traced(on: bool) {
    TRACED.set(on);
    let databases = DATABASES.with_borrow(Clone::clone);
    for database in databases.iter().filter_map(Weak::upgrade) {
        if let Some(connection) = &*database.connection.borrow() {
            connection.set_trace(on.then(|| database.trace()));
        }
    }
}

/// The `T` that a method was called on.
fn receiver<T: Any>(cx: &Cx, value: JsValue) -> Result<Rc<T>, Throw> {
    cx.hosted::<Rc<T>>(value).cloned().ok_or_else(|| Throw::type_error("Illegal invocation"))
}

fn new_database(cx: &mut Cx, call: Invocation) -> Answer {
    if is_undefined(cx, call.new_target)? {
        return Err(coded_error(cx, ErrorKind::TypeError, "Cannot call constructor without `new`", "ERR_CONSTRUCT_CALL_REQUIRED"));
    }
    let args = call.args;
    let this = cx.push_handle(call.this)?;
    let getters = cx.push_handle(call.held)?;
    let mut config = Config {
        location: location(cx, args, 0)?,
        read_only: false,
        foreign_keys: true,
        quoted: false,
        defensive: Cell::new(true),
        extensions: false,
        timeout: 0,
        big: false,
        arrays: false,
        bare: true,
        unknown: false,
        limits: Default::default(),
    };
    let mut open = true;
    if has_options(cx, args, 1, false)? {
        let read = |cx: &mut Cx, name: &str, place: &mut bool| -> Result<(), Throw> {
            if let Some(value) = bool_option(cx, args, 1, name)? {
                *place = value;
            }
            Ok(())
        };
        read(cx, "open", &mut open)?;
        read(cx, "readOnly", &mut config.read_only)?;
        read(cx, "enableForeignKeyConstraints", &mut config.foreign_keys)?;
        read(cx, "enableDoubleQuotedStringLiterals", &mut config.quoted)?;
        read(cx, "allowExtension", &mut config.extensions)?;
        let timeout = option(cx, args, 1, "timeout")?;
        if !is_undefined(cx, timeout)? {
            config.timeout =
                int32(cx, timeout)?.ok_or_else(|| arg_type(cx, "The \"options.timeout\" argument must be an integer."))?;
        }
        read(cx, "readBigInts", &mut config.big)?;
        read(cx, "returnArrays", &mut config.arrays)?;
        read(cx, "allowBareNamedParameters", &mut config.bare)?;
        read(cx, "allowUnknownNamedParameters", &mut config.unknown)?;
        read(cx, "defensive", config.defensive.get_mut())?;
        let limits = option(cx, args, 1, "limits")?;
        if !is_undefined(cx, limits)? {
            if !is_object(cx, limits)? {
                return Err(arg_type(cx, "The \"options.limits\" argument must be an object."));
            }
            let limits = cx.push_handle(limits)?;
            for (name, limit) in sys::LIMITS.iter().zip(&config.limits) {
                let (key, limits) = (cx.string(name)?, cx.handle_at(limits)?);
                let value = cx.get_value(limits, key)?;
                if is_undefined(cx, value)? {
                    continue;
                }
                match int32(cx, value)? {
                    None => return Err(arg_type(cx, &format!("The \"options.limits.{name}\" argument must be an integer."))),
                    Some(..0) => return Err(out_of_range(cx, &format!("The \"options.limits.{name}\" argument must be non-negative."))),
                    value => limit.set(value),
                }
            }
        }
    }
    let database = Rc::new(Database {
        extensions: Cell::new(config.extensions),
        config,
        connection: RefCell::default(),
        object: Cell::default(),
        statements: RefCell::default(),
        is_authorized: Cell::default(),
        callbacks: Cell::default(),
        authorizing: Cell::default(),
        quiet: Cell::default(),
    });
    DATABASES.with_borrow_mut(|databases| databases.push(Rc::downgrade(&database)));
    let object = cx.handle_at(this)?;
    cx.attach(object, database.clone())?;
    for root in LAPSED.take() {
        cx.weak_unroot(root);
    }
    database.object.set(Some(cx.weak_root(object)?));
    let getters = cx.handle_at(getters)?;
    define_database(cx, object, getters)?;
    if open {
        database.open(cx)?;
    }
    cx.handle_at(this)
}

/// Gives `object`, a database, its own properties: `shared` has the three getters, the last key and
/// its value.
fn define_database(cx: &mut Cx, object: JsValue, shared: JsValue) -> Result<(), Throw> {
    let Some(shared) = cx.as_array(shared)? else { return Ok(()) };
    for (at, name) in ["isOpen", "isTransaction", "limits"].into_iter().enumerate() {
        let (key, getter) = (cx.string(name)?, cx.index(shared, at)?);
        if let Some(getter) = cx.as_function(getter)? {
            cx.define_getter(object, key, getter)?;
        }
    }
    let (key, value) = (cx.index(shared, 3)?, cx.index(shared, 4)?);
    cx.set_value(object, key, value)
}

fn database_open(cx: &mut Cx, call: Invocation) -> Answer {
    receiver::<Database>(cx, call.this)?.open(cx)?;
    Ok(cx.undefined())
}

fn close_database(cx: &mut Cx, call: &Invocation) -> Result<(), Throw> {
    let database = receiver::<Database>(cx, call.this)?;
    database.connection(cx)?;
    if database.callbacks.get() > 0 {
        return Err(state(cx, "database cannot be closed while in a callback"));
    }
    inside(cx, || database.close())
}

fn database_close(cx: &mut Cx, call: Invocation) -> Answer {
    close_database(cx, &call)?;
    Ok(cx.undefined())
}

fn database_dispose(cx: &mut Cx, call: Invocation) -> Answer {
    match close_database(cx, &call) {
        Err(Throw::Vm(error)) => Err(Throw::Vm(error)),
        _ => Ok(cx.undefined()),
    }
}

fn database_is_open(cx: &mut Cx, call: Invocation) -> Answer {
    let is_open = receiver::<Database>(cx, call.this)?.is_open();
    Ok(cx.boolean(is_open))
}

fn database_is_transaction(cx: &mut Cx, call: Invocation) -> Answer {
    let connection = receiver::<Database>(cx, call.this)?.connection(cx)?;
    Ok(cx.boolean(connection.in_transaction()))
}

fn database_limits(cx: &mut Cx, call: Invocation) -> Answer {
    receiver::<Database>(cx, call.this)?;
    let limits = binding().limits.get(cx)?;
    cx.call(limits, cx.undefined(), &[call.this])
}

/// `limit(database, index)`, or with a value for it.
fn limit(cx: &mut Cx, call: Invocation) -> Answer {
    let database = cx.argument(call.args, 0)?;
    let database = receiver::<Database>(cx, database)?;
    let connection = database.connection(cx)?;
    let index = cx.argument(call.args, 1)?;
    let index = int32(cx, index)?.unwrap_or_default() as usize;
    let mut limit = -1;
    if call.args.len() > 2 {
        database.not_authorizing(cx)?;
        let value = cx.argument(call.args, 2)?;
        limit = match cx.as_number(value)? {
            Some(f64::INFINITY) => i32::MAX,
            _ => int32(cx, value)?.ok_or_else(|| arg_type(cx, "Limit value must be a non-negative integer or Infinity."))?,
        };
        if limit < 0 {
            return Err(out_of_range(cx, "Limit value must be non-negative."));
        }
        if let Some(place) = database.config.limits.get(index) {
            place.set(Some(limit));
        }
    }
    Ok(cx.number(connection.limit(index, limit).into()))
}

fn database_prepare(cx: &mut Cx, call: Invocation) -> Answer {
    let database = receiver::<Database>(cx, call.this)?;
    database.usable(cx)?;
    let args = call.args;
    let sql = string_argument(cx, args, 0, "sql")?;
    let [mut arrays, mut big, mut bare, mut unknown, mut kept] = [None; 5];
    if has_options(cx, args, 1, true)? {
        arrays = bool_option(cx, args, 1, "returnArrays")?;
        big = bool_option(cx, args, 1, "readBigInts")?;
        bare = bool_option(cx, args, 1, "allowBareNamedParameters")?;
        unknown = bool_option(cx, args, 1, "allowUnknownNamedParameters")?;
        kept = bool_option(cx, args, 1, "persistent")?;
    }
    // A getter among the options can have closed it.
    let connection = database.connection(cx)?;
    let statement = database.prepare(cx, &connection, &sql, kept == Some(true))?;
    for (place, value) in [(&statement.arrays, arrays), (&statement.big, big), (&statement.bare, bare), (&statement.unknown, unknown)] {
        if let Some(value) = value {
            place.set(value);
        }
    }
    let this = cx.receiver(args)?;
    made(cx, statement, this)
}

/// The object of what was made of `owner`, which it keeps.
fn made<T: Any>(cx: &mut Cx, value: Rc<T>, owner: JsValue) -> Answer {
    let object = cx.new_hosted(value)?;
    cx.keep(object, owner)?;
    Ok(object.value())
}

fn database_exec(cx: &mut Cx, call: Invocation) -> Answer {
    let connection = receiver::<Database>(cx, call.this)?.usable(cx)?;
    let sql = c_string(string_argument(cx, call.args, 0, "sql")?);
    let code = inside(cx, || connection.execute(&sql))?;
    check(cx, &connection, code)?;
    Ok(cx.undefined())
}

fn database_function(cx: &mut Cx, call: Invocation) -> Answer {
    let database = receiver::<Database>(cx, call.this)?;
    database.usable(cx)?;
    let args = call.args;
    let name = c_string(string_argument(cx, args, 0, "name")?);
    let at = if args.len() < 3 { 1 } else { 2 };
    let (mut big, mut variadic, mut flags) = (false, false, 0);
    if at > 1 {
        has_options(cx, args, 1, false)?;
        big = bool_option(cx, args, 1, "useBigIntArguments")? == Some(true);
        variadic = bool_option(cx, args, 1, "varargs")? == Some(true);
        if bool_option(cx, args, 1, "deterministic")? == Some(true) {
            flags |= sys::SQLITE_DETERMINISTIC;
        }
        if bool_option(cx, args, 1, "directOnly")? == Some(true) {
            flags |= sys::SQLITE_DIRECTONLY;
        }
    }
    let function = cx.argument(args, at)?;
    let Some(function) = cx.as_function(function)? else {
        return Err(arg_type(cx, "The \"function\" argument must be a function."));
    };
    let function = Persistent::new(cx, function)?;
    let arity = if variadic { -1 } else { length_of(cx, &function, "function")? };
    let connection = database.connection(cx)?;
    let weak = Rc::downgrade(&database);
    let scalar = move |context: &Context, given: sys::Arguments<'_>| {
        let called = Database::call_back(&weak, |cx, _| {
            let args = arguments(cx, None, given, big)?;
            let function = function.get(cx)?;
            let value = cx.call(function, cx.undefined(), &args)?;
            give(cx, context, value)
        });
        if called.is_none() {
            context.error("");
        }
    };
    let code = inside(cx, || connection.create_function(&name, arity, flags, Rc::new(scalar)))?;
    check(cx, &connection, code)?;
    Ok(cx.undefined())
}

/// What SQL gives a function, after `first`.
fn arguments(cx: &mut Cx, first: Option<JsValue>, given: sys::Arguments<'_>, big: bool) -> Result<Vec<JsValue>, Throw> {
    let mut args = Vec::with_capacity(given.len() + 1);
    args.extend(first);
    for at in 0..given.len() {
        args.push(from_datum(cx, given.get(at), big)?);
    }
    Ok(args)
}

struct Aggregate {
    database: Weak<Database>,
    big: bool,
    start: Persistent<JsValue>,
    step: Persistent<Function>,
    inverse: Option<Persistent<Function>>,
    result: Option<Persistent<Function>>,
}

/// What an aggregate has of the rows of a group so far.
struct Group {
    value: Persistent<JsValue>,
    is_window: bool,
}

impl Aggregate {
    fn group(&self, cx: &mut Cx) -> Result<Box<Group>, Throw> {
        let mut value = self.start.get(cx)?;
        if cx.kind(value)? == Kind::Function {
            value = cx.call(value, cx.null(), &[])?;
        }
        Ok(Box::new(Group { value: Persistent::new(cx, value)?, is_window: false }))
    }

    /// Runs `f` with the state, a [Group] that is made if there is none, and gives it back whatever `f` did.
    fn with(&self, state: sys::State, context: &Context, f: impl FnOnce(&mut Cx, &mut Group) -> Result<(), Throw>) -> sys::State {
        let mut group = state.and_then(|state| state.downcast::<Group>().ok());
        let called = Database::call_back(&self.database, |cx, _| {
            let group = match &mut group {
                Some(group) => group,
                group => group.insert(self.group(cx)?),
            };
            f(cx, group)
        });
        if called.is_none() {
            context.error("");
        }
        group.map(|group| group as Box<dyn Any>)
    }
}

impl sys::Aggregate for Aggregate {
    fn step(&self, state: sys::State, context: &Context, given: sys::Arguments<'_>, inverse: bool) -> sys::State {
        self.with(state, context, |cx, group| {
            let function = if inverse { self.inverse.as_ref() } else { Some(&self.step) };
            let Some(function) = function else { return Ok(()) };
            let first = group.value.get(cx)?;
            let args = arguments(cx, Some(first), given, self.big)?;
            let function = function.get(cx)?;
            let value = cx.call(function, cx.undefined(), &args)?;
            group.value = Persistent::new(cx, value)?;
            Ok(())
        })
    }

    fn value(&self, state: sys::State, context: &Context, last: bool) -> sys::State {
        self.with(state, context, |cx, group| {
            if !last {
                group.is_window = true;
            } else if group.is_window {
                return Ok(());
            }
            let mut value = group.value.get(cx)?;
            if let Some(result) = &self.result {
                let result = result.get(cx)?;
                value = cx.call(result, cx.null(), &[value])?;
            }
            give(cx, context, value)
        })
    }
}

fn database_aggregate(cx: &mut Cx, call: Invocation) -> Answer {
    let database = receiver::<Database>(cx, call.this)?;
    database.usable(cx)?;
    let args = call.args;
    let name = c_string(string_argument(cx, args, 0, "name")?);
    if !has_options(cx, args, 1, false)? {
        return Err(arg_type(cx, "The \"options\" argument must be an object."));
    }
    let start = option(cx, args, 1, "start")?;
    if is_undefined(cx, start)? {
        return Err(arg_type(cx, "The \"options.start\" argument must be a function or a primitive value."));
    }
    let start = Persistent::new(cx, start)?;
    let step = option(cx, args, 1, "step")?;
    let Some(step) = cx.as_function(step)? else {
        return Err(arg_type(cx, "The \"options.step\" argument must be a function."));
    };
    let step = Persistent::new(cx, step)?;
    let result = option(cx, args, 1, "result")?;
    let result = cx.as_function(result)?.map(|result| Persistent::new(cx, result)).transpose()?;
    let big = bool_option(cx, args, 1, "useBigIntArguments")? == Some(true);
    let variadic = bool_option(cx, args, 1, "varargs")? == Some(true);
    let direct_only = bool_option(cx, args, 1, "directOnly")? == Some(true);
    let inverse = option(cx, args, 1, "inverse")?;
    let inverse = match cx.as_function(inverse)? {
        Some(inverse) => Some(Persistent::new(cx, inverse)?),
        None if is_undefined(cx, inverse)? => None,
        None => return Err(arg_type(cx, "The \"options.inverse\" argument must be a function.")),
    };
    let mut arity = -1;
    if !variadic {
        // The value so far is not one that SQL gives.
        arity = length_of(cx, &step, "options.step")? - 1;
        if let Some(inverse) = &inverse {
            arity = arity.max(length_of(cx, inverse, "options.inverse")? - 1);
        }
        arity = arity.max(0);
    }
    let connection = database.connection(cx)?;
    let flags = if direct_only { sys::SQLITE_DIRECTONLY } else { 0 };
    let is_window = inverse.is_some();
    let aggregate = Rc::new(Aggregate { database: Rc::downgrade(&database), big, start, step, inverse, result });
    let code = inside(cx, || connection.create_aggregate(&name, arity, flags, is_window, aggregate))?;
    check(cx, &connection, code)?;
    Ok(cx.undefined())
}

fn database_location(cx: &mut Cx, call: Invocation) -> Answer {
    let connection = receiver::<Database>(cx, call.this)?.connection(cx)?;
    let name = database_name(cx, call.args)?;
    nullable(cx, connection.file_name(&name).as_deref().map(str::as_bytes))
}

fn database_serialize(cx: &mut Cx, call: Invocation) -> Answer {
    let connection = receiver::<Database>(cx, call.this)?.usable(cx)?;
    let name = database_name(cx, call.args)?;
    let bytes = match inside(cx, || connection.serialize(&name))? {
        Ok(bytes) => bytes,
        Err(true) => Vec::new(),
        Err(false) => return Err(failed(cx, &connection.failure())),
    };
    Ok(cx.new_typed_array(&bytes)?.value())
}

fn database_deserialize(cx: &mut Cx, call: Invocation) -> Answer {
    let database = receiver::<Database>(cx, call.this)?;
    database.connection(cx)?;
    if database.callbacks.get() > 0 {
        return Err(state(cx, "database cannot be deserialized while in a callback"));
    }
    let args = call.args;
    let content = |cx: &Cx| -> Result<Option<Vec<u8>>, Throw> {
        let value = cx.argument(args, 0)?;
        cx.as_typed_array::<u8>(value)?.map(|bytes| cx.slice(bytes).map(<[u8]>::to_vec)).transpose()
    };
    let Some(mut bytes) = content(cx)? else {
        return Err(arg_type(cx, "The \"buffer\" argument must be a Uint8Array."));
    };
    if bytes.is_empty() {
        return Err(arg_value(cx, "The \"buffer\" argument must not be empty."));
    }
    let mut name = c"main".into();
    if has_options(cx, args, 1, true)? {
        let value = option(cx, args, 1, "dbName")?;
        if !is_undefined(cx, value)? {
            let Some(value) = text(cx, value)? else {
                return Err(arg_type(cx, "The \"options.dbName\" argument must be a string."));
            };
            name = c_string(value);
        }
        // What a getter among them did to it counts.
        let now = content(cx)?.unwrap_or_default();
        if now.len() < bytes.len() {
            database.connection(cx)?;
            return Err(state(cx, "The \"buffer\" argument was resized while reading \"options\""));
        }
        let length = bytes.len();
        bytes = now;
        bytes.truncate(length);
    }
    let connection = database.connection(cx)?;
    inside(cx, || database.finalize_statements())?;
    let code = inside(cx, || connection.deserialize(&name, &bytes))?;
    check(cx, &connection, code)?;
    Ok(cx.undefined())
}

fn database_enable_load_extension(cx: &mut Cx, call: Invocation) -> Answer {
    let database = receiver::<Database>(cx, call.this)?;
    let connection = database.usable(cx)?;
    let on = bool_argument(cx, call.args, "allow")?;
    if on && !database.config.extensions {
        return Err(state(cx, "Cannot enable extension loading because it was disabled at database creation."));
    }
    database.extensions.set(on);
    let code = connection.set(Setting::LoadExtension, on);
    check(cx, &connection, code)?;
    Ok(cx.undefined())
}

fn database_enable_defensive(cx: &mut Cx, call: Invocation) -> Answer {
    let database = receiver::<Database>(cx, call.this)?;
    let connection = database.usable(cx)?;
    let on = bool_argument(cx, call.args, "active")?;
    let code = connection.set(Setting::Defensive, on);
    check(cx, &connection, code)?;
    database.config.defensive.set(on);
    Ok(cx.undefined())
}

fn database_load_extension(cx: &mut Cx, call: Invocation) -> Answer {
    let database = receiver::<Database>(cx, call.this)?;
    let connection = database.connection(cx)?;
    if !database.config.extensions || !database.extensions.get() {
        return Err(state(cx, "extension loading is not allowed"));
    }
    database.not_authorizing(cx)?;
    let path = string_argument(cx, call.args, 0, "path")?;
    let entry = cx.argument(call.args, 1)?;
    let entry = text(cx, entry)?.map(c_string);
    permission::check(cx, Scope::FileSystemRead, &path)?;
    let path = c_string(path);
    if let Err(message) = inside(cx, || connection.load_extension(&path, entry.as_deref()))? {
        return Err(coded_error(cx, ErrorKind::Error, &message, "ERR_LOAD_SQLITE_EXTENSION"));
    }
    Ok(cx.undefined())
}

fn database_set_authorizer(cx: &mut Cx, call: Invocation) -> Answer {
    let database = receiver::<Database>(cx, call.this)?;
    let connection = database.usable(cx)?;
    let authorizer = cx.argument(call.args, 0)?;
    if cx.kind(authorizer)? == Kind::Null {
        connection.set_authorizer(None);
        database.is_authorized.set(false);
        cx.keep(call.this, authorizer)?;
        return Ok(cx.undefined());
    }
    if cx.as_function(authorizer)?.is_none() {
        return Err(arg_type(cx, "The \"callback\" argument must be a function or null."));
    }
    cx.keep(call.this, authorizer)?;
    database.is_authorized.set(true);
    let code = connection.set_authorizer(Some(database.ask()));
    check(cx, &connection, code)?;
    Ok(cx.undefined())
}

// Virtual tables.

struct Table {
    database: Weak<Database>,
    rows: Rc<Persistent<Function>>,
    schema: CString,
    hidden: Vec<bool>,
    big: bool,
    direct_only: bool,
}

struct Rows {
    database: Weak<Database>,
    rows: Rc<Persistent<Function>>,
    /// How many parameters there are.
    parameters: usize,
    big: bool,
    iterator: RefCell<Option<Rc<Persistent<JsValue>>>>,
    row: RefCell<Option<Rc<Persistent<JsValue>>>>,
}

impl sys::Table for Table {
    fn schema(&self) -> &CStr {
        &self.schema
    }

    fn hidden(&self) -> &[bool] {
        &self.hidden
    }

    fn direct_only(&self) -> bool {
        self.direct_only
    }

    fn open(&self) -> Box<dyn sys::Cursor> {
        Box::new(Rows {
            database: self.database.clone(),
            rows: self.rows.clone(),
            parameters: self.hidden.iter().filter(|hidden| **hidden).count(),
            big: self.big,
            iterator: RefCell::default(),
            row: RefCell::default(),
        })
    }
}

/// What a callback of a table's came to, for SQLite. Of what was thrown it is told nothing.
fn stopped<R>(called: Option<Result<R, &str>>) -> Result<R, Stopped> {
    match called {
        Some(Ok(result)) => Ok(result),
        Some(Err(message)) => Err(Some(message.into())),
        None => Err(None),
    }
}

/// `object[name]`, as a function if it is one.
fn method(cx: &mut Cx, object: JsValue, name: &str) -> Result<Option<Function>, Throw> {
    let key = cx.string(name)?;
    let method = cx.get_value(object, key)?;
    cx.as_function(method)
}

impl Rows {
    /// Ends the walk early: a generator's `finally` runs.
    fn finish(&self) -> Option<()> {
        self.row.take();
        let Some(iterator) = self.iterator.take() else { return Some(()) };
        Database::call_back(&self.database, |cx, _| {
            let object = iterator.get(cx)?;
            if let Some(end) = method(cx, object, "return")? {
                let object = iterator.get(cx)?;
                cx.call(end, object, &[])?;
            }
            Ok(())
        })
    }
}

impl sys::Cursor for Rows {
    fn filter(&self, given: &[(usize, Datum<'_>)]) -> Result<(), Stopped> {
        self.finish().ok_or(None)?;
        let begun = Database::call_back(&self.database, |cx, _| {
            let mut args = vec![cx.null(); self.parameters];
            for (at, value) in given {
                args[*at] = from_datum(cx, *value, self.big)?;
            }
            let rows = self.rows.get(cx)?;
            let rows = cx.call(rows, cx.undefined(), &args)?;
            if !is_object(cx, rows)? {
                return Ok(Err("The \"options.rows\" function must return an iterable object"));
            }
            let kept = cx.push_handle(rows)?;
            let iterate = binding_symbol(cx)?;
            let iterate = cx.get_value(rows, iterate)?;
            let mut iterator = cx.handle_at(kept)?;
            // Without that method it is an iterator already.
            if let Some(iterate) = cx.as_function(iterate)? {
                iterator = cx.call(iterate, iterator, &[])?;
                if !is_object(cx, iterator)? {
                    return Ok(Err("The \"options.rows\" iterable's Symbol.iterator method must return an object"));
                }
            }
            self.iterator.replace(Some(Rc::new(Persistent::new(cx, iterator)?)));
            Ok(Ok(()))
        });
        stopped(begun)?;
        self.next()
    }

    fn next(&self) -> Result<(), Stopped> {
        let Some(iterator) = self.iterator.borrow().clone() else { return Err(None) };
        stopped(Database::call_back(&self.database, |cx, _| {
            let object = iterator.get(cx)?;
            let Some(next) = method(cx, object, "next")? else {
                return Ok(Err("The \"options.rows\" iterator must have a next() method"));
            };
            let object = iterator.get(cx)?;
            let step = cx.call(next, object, &[])?;
            if !is_object(cx, step)? {
                return Ok(Err("The \"options.rows\" iterator's next() method must return an object"));
            }
            let kept = cx.push_handle(step)?;
            let key = cx.string("done")?;
            let done = cx.get_value(step, key)?;
            let mut row = None;
            if !truthy(cx, done)? {
                let (key, step) = (cx.string("value")?, cx.handle_at(kept)?);
                let value = cx.get_value(step, key)?;
                row = Some(Rc::new(Persistent::new(cx, value)?));
            }
            self.row.replace(row);
            Ok(Ok(()))
        }))
    }

    fn done(&self) -> bool {
        self.row.borrow().is_none()
    }

    fn column(&self, index: usize, context: &Context) -> Result<(), Stopped> {
        let Some(row) = self.row.borrow().clone() else {
            context.result(Datum::Null);
            return Ok(());
        };
        let called = Database::call_back(&self.database, |cx, _| {
            let row = row.get(cx)?;
            if !is_object(cx, row)? {
                context.result(Datum::Null);
                return Ok(());
            }
            let value = cx.get_value(row, cx.number(index as f64))?;
            give(cx, context, value)
        });
        called.ok_or_else(|| {
            context.error("");
            None
        })
    }
}

impl Drop for Rows {
    fn drop(&mut self) {
        let threw = THREW.get();
        self.finish();
        if !threw && THREW.get() {
            PENDING.with_borrow_mut(|pending| {
                *pending = pending.take().map(|pending| match pending {
                    Pending::Value(value) => Pending::Cleanup(value),
                    pending => pending,
                });
            });
        }
    }
}

fn database_create_module(cx: &mut Cx, call: Invocation) -> Answer {
    let database = receiver::<Database>(cx, call.this)?;
    database.usable(cx)?;
    let args = call.args;
    let name = c_string(string_argument(cx, args, 0, "name")?);
    if !has_options(cx, args, 1, false)? {
        return Err(arg_type(cx, "The \"options\" argument must be an object."));
    }
    let columns = option(cx, args, 1, "columns")?;
    let Some(array) = cx.as_array(columns)? else {
        return Err(arg_type(cx, "The \"options.columns\" argument must be an array."));
    };
    let count = cx.len(array)?;
    let columns = cx.push_handle(columns)?;
    if count == 0 {
        return Err(arg_value(cx, "The \"options.columns\" array must not be empty."));
    }
    let rows = option(cx, args, 1, "rows")?;
    let Some(rows) = cx.as_function(rows)? else {
        return Err(arg_type(cx, "The \"options.rows\" argument must be a function."));
    };
    let rows = Rc::new(Persistent::new(cx, rows)?);
    let direct_only = bool_option(cx, args, 1, "directOnly")? == Some(true);
    let big = bool_option(cx, args, 1, "useBigIntArguments")? == Some(true);
    let mut schema = String::from("CREATE TABLE x(");
    let mut hidden = Vec::with_capacity(count);
    for at in 0..count {
        let columns = cx.handle_at(columns)?;
        let column = cx.get_value(columns, cx.number(at as f64))?;
        if !is_object(cx, column)? {
            return Err(arg_type(cx, "Each column in \"options.columns\" must be an object."));
        }
        let column = cx.push_handle(column)?;
        let property = |cx: &mut Cx, name: &str| {
            let (key, column) = (cx.string(name)?, cx.handle_at(column)?);
            cx.get_value(column, key)
        };
        let name = property(cx, "name")?;
        let Some(name) = text(cx, name)? else {
            return Err(arg_type(cx, "The column \"name\" property must be a string."));
        };
        let kind = property(cx, "type")?;
        let Some(kind) = text(cx, kind)? else {
            return Err(arg_type(cx, "The column \"type\" property must be a string."));
        };
        let is_hidden = property(cx, "hidden")?;
        let is_hidden = match cx.as_bool(is_hidden)? {
            None if !is_undefined(cx, is_hidden)? => {
                return Err(arg_type(cx, "The column \"hidden\" property must be a boolean."));
            }
            is_hidden => is_hidden == Some(true),
        };
        if !matches!(kind.as_str(), "INTEGER" | "TEXT" | "REAL" | "BLOB" | "ANY") {
            let message = "The column \"type\" property must be one of 'INTEGER', 'TEXT', 'REAL', 'BLOB', or 'ANY'.";
            return Err(arg_value(cx, message));
        }
        let separator = if at > 0 { ", " } else { "" };
        let suffix = if is_hidden { " HIDDEN" } else { "" };
        schema += &format!("{separator}\"{}\" {kind}{suffix}", name.replace('"', "\"\""));
        hidden.push(is_hidden);
    }
    schema.push(')');
    let connection = database.connection(cx)?;
    let table = Rc::new(Table { database: Rc::downgrade(&database), rows, schema: c_string(schema), hidden, big, direct_only });
    let code = inside(cx, || connection.create_module(&name, table))?;
    check(cx, &connection, code)?;
    Ok(cx.undefined())
}

// Sessions.

struct Session {
    raw: RefCell<Option<sys::Session>>,
    database: Rc<Database>,
    /// How many calls make its changeset.
    generating: Cell<u32>,
}

impl Session {
    fn is_open(&self) -> bool {
        self.raw.borrow().as_ref().is_some_and(sys::Session::is_open)
    }

    fn close(&self, cx: &mut Cx) -> Answer {
        if self.generating.get() > 0 {
            return Err(state(cx, "session is currently in use"));
        }
        if self.database.callbacks.get() > 0 {
            return Err(state(cx, "session cannot be closed while in a callback"));
        }
        self.raw.take();
        Ok(cx.undefined())
    }

    fn changes(cx: &mut Cx, call: &Invocation, patch: bool) -> Answer {
        let session = receiver::<Session>(cx, call.this)?;
        let connection = session.database.connection(cx)?;
        if !session.is_open() {
            return Err(state(cx, "session is not open"));
        }
        session.database.not_authorizing(cx)?;
        let changes = {
            let _during = During::new(&session.generating);
            inside(cx, || session.raw.borrow().as_ref().map(|raw| raw.changes(patch)))?
        };
        match changes {
            Some(Ok(bytes)) => Ok(cx.new_typed_array(&bytes)?.value()),
            _ => Err(failed(cx, &connection.failure())),
        }
    }
}

/// Whether argument 0 has a property `name` of its own: that, a string.
fn own_string_option(cx: &mut Cx, args: Arguments, name: &str) -> Result<Option<CString>, Throw> {
    if !has_own(cx, args, 0, name)? {
        return Ok(None);
    }
    let value = option(cx, args, 0, name)?;
    match text(cx, value)? {
        Some(value) => Ok(Some(c_string(value))),
        None => Err(arg_type(cx, &format!("The \"options.{name}\" argument must be a string."))),
    }
}

fn has_own(cx: &mut Cx, args: Arguments, at: usize, name: &str) -> Result<bool, Throw> {
    let has_own = binding().has_own.get(cx)?;
    let (object, key) = (cx.argument(args, at)?, cx.string(name)?);
    let has = cx.call(has_own, cx.undefined(), &[object, key.value()])?;
    Ok(cx.as_bool(has)? == Some(true))
}

fn database_create_session(cx: &mut Cx, call: Invocation) -> Answer {
    let database = receiver::<Database>(cx, call.this)?;
    database.usable(cx)?;
    let (mut table, mut name) = (None, None);
    if has_options(cx, call.args, 0, false)? {
        table = own_string_option(cx, call.args, "table")?.filter(|table| !table.is_empty());
        name = own_string_option(cx, call.args, "db")?;
    }
    let connection = database.connection(cx)?;
    let name = name.as_deref().unwrap_or(c"main");
    match inside(cx, || sys::Session::new(&connection, name, table.as_deref()))? {
        Ok(raw) => {
            let session = Session { raw: RefCell::new(Some(raw)), database, generating: Cell::new(0) };
            let this = cx.receiver(call.args)?;
            made(cx, Rc::new(session), this)
        }
        Err(_) => Err(failed(cx, &connection.failure())),
    }
}

fn session_changeset(cx: &mut Cx, call: Invocation) -> Answer {
    Session::changes(cx, &call, false)
}

fn session_patchset(cx: &mut Cx, call: Invocation) -> Answer {
    Session::changes(cx, &call, true)
}

fn session_close(cx: &mut Cx, call: Invocation) -> Answer {
    let session = receiver::<Session>(cx, call.this)?;
    session.database.connection(cx)?;
    if !session.is_open() {
        return Err(state(cx, "session is not open"));
    }
    session.close(cx)
}

fn session_dispose(cx: &mut Cx, call: Invocation) -> Answer {
    let session = receiver::<Session>(cx, call.this)?;
    if session.is_open() { session.close(cx) } else { Ok(cx.undefined()) }
}

fn database_apply_changeset(cx: &mut Cx, call: Invocation) -> Answer {
    let database = receiver::<Database>(cx, call.this)?;
    database.usable(cx)?;
    let args = call.args;
    let changes = cx.argument(args, 0)?;
    if cx.as_typed_array::<u8>(changes)?.is_none() {
        return Err(arg_type(cx, "The \"changeset\" argument must be a Uint8Array."));
    }
    let (mut conflict, mut filter) = (None, None);
    if has_options(cx, args, 1, true)? {
        let value = option(cx, args, 1, "onConflict")?;
        conflict = cx.as_function(value)?.map(|value| Persistent::new(cx, value)).transpose()?;
        if conflict.is_none() && !is_undefined(cx, value)? {
            return Err(arg_type(cx, "The \"options.onConflict\" argument must be a function."));
        }
        if has_own(cx, args, 1, "filter")? {
            let value = option(cx, args, 1, "filter")?;
            let Some(value) = cx.as_function(value)? else {
                return Err(arg_type(cx, "The \"options.filter\" argument must be a function."));
            };
            filter = Some(Persistent::new(cx, value)?);
        }
    }
    let connection = database.connection(cx)?;
    let changes = cx.argument(args, 0)?;
    let mut changes = match cx.as_typed_array::<u8>(changes)? {
        Some(changes) => cx.slice(changes)?.to_vec(),
        None => Vec::new(),
    };
    if i32::try_from(changes.len()).is_err() {
        return Err(out_of_range(cx, "The changeset is too large."));
    }
    let resolve = |kind: i32| {
        let Some(conflict) = &conflict else { return sys::SQLITE_CHANGESET_ABORT };
        let answer = script(|cx| {
            let conflict = conflict.get(cx)?;
            let answer = cx.call(conflict, cx.null(), &[cx.number(kind.into())])?;
            // -1 is no answer: SQLite says so.
            Ok(int32(cx, answer)?.unwrap_or(-1))
        });
        answer.unwrap_or(sys::SQLITE_CHANGESET_ABORT)
    };
    let filter = filter.map(|filter| {
        move |table: &CStr| {
            let wanted = script(|cx| {
                let (filter, table) = (filter.get(cx)?, string(cx, table.to_bytes())?);
                let wanted = cx.call(filter, cx.null(), &[table])?;
                truthy(cx, wanted)
            });
            wanted == Some(true)
        }
    });
    let filter = filter.as_ref().map(|filter| filter as &dyn Fn(&CStr) -> bool);
    let _during = During::new(&database.callbacks);
    match inside(cx, || connection.apply_changeset(&mut changes, filter, &resolve))? {
        sys::SQLITE_OK => Ok(cx.boolean(true)),
        sys::SQLITE_ABORT => Ok(cx.boolean(false)),
        code => Err(Throw::Value(sqlite_error(cx, &sys::describe(code), Some(code), None)?.value())),
    }
}

// Statements.

/// The names of a statement's columns, and an object with them to make the rows like.
struct Names {
    /// SQLite had compiled the statement again so often.
    recompiled: i32,
    names: Vec<String>,
    /// None when two are the same.
    like: Option<Persistent<JsValue>>,
}

struct Statement {
    raw: sys::Statement,
    connection: Rc<Connection>,
    database: Rc<Database>,
    big: Cell<bool>,
    arrays: Cell<bool>,
    /// Whether parameters can be named without their prefix.
    bare: Cell<bool>,
    /// Whether names that it has no parameter for are let pass.
    unknown: Cell<bool>,
    /// The parameters by their names without the prefix.
    bare_names: RefCell<Option<HashMap<String, i32>>>,
    names: RefCell<Option<Rc<Names>>>,
    /// Counts the resets: they end iterators.
    resets: Cell<u32>,
    /// Whether it was stepped, or bound, since SQLite reset it, or cleared its parameters.
    is_stepped: Cell<bool>,
    is_bound: Cell<bool>,
    running: Cell<u32>,
}

impl Statement {
    fn usable(&self, cx: &mut Cx) -> Result<(), Throw> {
        self.not_finalized(cx)?;
        self.database.not_authorizing(cx)?;
        self.not_running(cx)
    }

    fn not_finalized(&self, cx: &mut Cx) -> Result<(), Throw> {
        if self.raw.is_finalized() { Err(state(cx, "statement has been finalized")) } else { Ok(()) }
    }

    fn not_running(&self, cx: &mut Cx) -> Result<(), Throw> {
        if self.running.get() > 0 { Err(state(cx, "statement is already being executed")) } else { Ok(()) }
    }

    fn check(&self, cx: &mut Cx, code: i32) -> Result<(), Throw> {
        check(cx, &self.connection, code)
    }

    fn reset(&self, cx: &mut Cx) -> Result<(), Throw> {
        self.resets.set(self.resets.get().wrapping_add(1));
        let code = self.rewind(cx)?;
        self.check(cx, code)?;
        if !self.is_bound.replace(false) {
            return Ok(());
        }
        let code = self.raw.clear_bindings();
        self.check(cx, code)
    }

    /// Has SQLite reset it, unless there is nothing to reset.
    fn rewind(&self, cx: &mut Cx) -> Result<i32, Throw> {
        if self.is_stepped.replace(false) { inside(cx, || self.raw.reset()) } else { Ok(sys::SQLITE_OK) }
    }

    fn bind(&self, cx: &mut Cx, index: i32, value: JsValue) -> Result<(), Throw> {
        self.is_bound.set(true);
        match with_datum(cx, value, |datum| self.raw.bind(index, datum))? {
            Ok(code) => self.check(cx, code),
            Err(Unfit::LargeBigInt) => Err(arg_value(cx, "BigInt value is too large to bind.")),
            Err(Unfit::Other) => Err(arg_type(cx, &format!("Provided value cannot be bound to SQLite parameter {index}."))),
        }
    }

    /// Binds a call's arguments: the first can be an object with values by name.
    fn bind_all(&self, cx: &mut Cx, args: Arguments) -> Result<(), Throw> {
        let mut first = 0;
        if !args.is_empty() {
            let value = cx.argument(args, 0)?;
            if is_object(cx, value)? && cx.as_view(value)?.is_none() && cx.as_array_buffer(value)?.is_none() {
                self.bind_named(cx, args)?;
                first = 1;
            }
        }
        let mut index = 1;
        for at in first..args.len() {
            while !self.raw.is_positional(index) {
                index += 1;
            }
            let value = cx.argument(args, at)?;
            self.bind(cx, index, value)?;
            index += 1;
        }
        Ok(())
    }

    fn bind_named(&self, cx: &mut Cx, args: Arguments) -> Result<(), Throw> {
        let object = cx.argument(args, 0)?;
        let keys = match cx.as_object(object)? {
            Some(object) if !cx.is_proxy(object)? => cx.keys(object)?,
            _ => {
                let keys = binding().keys.get(cx)?;
                let keys = cx.call(keys, cx.undefined(), &[object])?;
                let Some(array) = cx.as_array(keys)? else { return Ok(()) };
                let mut names = Vec::new();
                for at in 0..cx.len(array)? {
                    let key = cx.index(array, at)?;
                    names.extend(text(cx, key)?);
                }
                names
            }
        };
        if self.bare.get() && self.bare_names.borrow().is_none() {
            let names = self.name_parameters();
            // Tried once, as in Node: later binds go without the names after it.
            let conflict = names.1;
            self.bare_names.replace(Some(names.0));
            if let Some(message) = conflict {
                return Err(state(cx, &message));
            }
        }
        for key in keys {
            let mut index = 0;
            if key.starts_with([':', '@', '$', '?']) {
                index = self.raw.parameter(&c_string(key.as_str()));
            }
            if index == 0 && self.bare.get() {
                index = self.bare_names.borrow().as_ref().and_then(|names| names.get(&key).copied()).unwrap_or_default();
            }
            if index == 0 {
                if self.unknown.get() {
                    continue;
                }
                return Err(state(cx, &format!("Unknown named parameter '{key}'")));
            }
            let value = option(cx, args, 0, &key)?;
            self.bind(cx, index, value)?;
        }
        Ok(())
    }

    /// Its parameters by their names without the prefix, up to two that differ only in that.
    fn name_parameters(&self) -> (HashMap<String, i32>, Option<String>) {
        let mut names = HashMap::new();
        for index in 1..=self.raw.parameters() {
            let Some(name) = self.raw.parameter_name(index) else { continue };
            // The prefix is one byte.
            let bare = &name[1..];
            match names.get(bare).and_then(|other| self.raw.parameter_name(*other)) {
                Some(other) if other != name => {
                    let conflict =
                        format!("Cannot create bare named parameter '{bare}' because of conflicting names '{other}' and '{name}'.");
                    return (names, Some(conflict));
                }
                Some(_) => {}
                None => {
                    names.insert(bare.to_owned(), index);
                }
            }
        }
        (names, None)
    }

    fn column_name(&self, cx: &mut Cx, index: i32) -> Result<String, Throw> {
        self.raw.column_name(index).ok_or_else(|| state(cx, &format!("Cannot get name of column {index}")))
    }

    fn names(&self, cx: &mut Cx) -> Result<Rc<Names>, Throw> {
        let recompiled = self.raw.counter(sys::REPREPARE, false);
        if let Some(names) = self.names.borrow().as_ref().filter(|names| names.recompiled == recompiled) {
            return Ok(names.clone());
        }
        let names = (0..self.raw.columns()).map(|index| self.column_name(cx, index)).collect::<Result<Vec<_>, _>>()?;
        let values = vec![cx.null(); names.len()];
        let object = name_values(cx, &names, &values)?;
        let is_like = cx.new_object_like(object, &values)?.is_some();
        let like = is_like.then(|| Persistent::new(cx, object.value())).transpose()?;
        let names = Rc::new(Names { recompiled, names, like });
        self.names.replace(Some(names.clone()));
        Ok(names)
    }

    /// The row it is at; `values` is room for its columns.
    fn row(&self, cx: &mut Cx, names: Option<&Names>, values: &mut Vec<JsValue>) -> Answer {
        values.clear();
        let big = self.big.get();
        for index in 0..self.raw.columns() {
            values.push(self.raw.column(index, |datum| from_datum(cx, datum, big))?);
        }
        let Some(names) = names else { return Ok(cx.array_of(values)?.value()) };
        if let Some(like) = &names.like {
            let like = like.get(cx)?;
            if let Some(row) = cx.new_object_like(like, values)? {
                return Ok(row.value());
            }
        }
        Ok(name_values(cx, &names.names, values)?.value())
    }

    /// The names of the rows it gives, unless they are arrays.
    fn row_names(&self, cx: &mut Cx) -> Result<Option<Rc<Names>>, Throw> {
        if self.arrays.get() { Ok(None) } else { self.names(cx).map(Some) }
    }

    fn step(&self, cx: &mut Cx) -> Result<bool, Throw> {
        self.is_stepped.set(true);
        match inside(cx, || self.raw.step())? {
            sys::SQLITE_ROW => Ok(true),
            sys::SQLITE_DONE => Ok(false),
            _ => Err(failed(cx, &self.connection.failure())),
        }
    }

    /// Runs `f`, which steps it, and resets it: what SQLite says then is an error too. After one of
    /// `f`'s nothing more is heard, or run.
    fn execute(&self, cx: &mut Cx, f: impl FnOnce(&mut Cx) -> Answer) -> Answer {
        let _during = During::new(&self.running);
        let handles = cx.handles_len();
        let result = f(cx);
        if result.is_err() {
            cx.truncate_handles(handles);
            self.is_stepped.set(false);
            self.raw.reset();
            return result;
        }
        let kept = cx.push_handle(result?)?;
        let code = self.rewind(cx);
        let result = cx.handle_at(kept);
        cx.truncate_handles(handles);
        let code = code?;
        self.check(cx, code)?;
        result
    }

    fn all(&self, cx: &mut Cx) -> Answer {
        self.execute(cx, |cx| {
            // Stepping can run JavaScript, which spends other handles than these.
            let rows = cx.handles_len();
            let mut names = None;
            let mut values = Vec::new();
            while self.step(cx)? {
                if names.is_none() {
                    names = Some(self.row_names(cx)?);
                }
                let row = self.row(cx, names.as_ref().and_then(Option::as_deref), &mut values)?;
                cx.push_handle(row)?;
            }
            Ok(cx.array_of_handles(rows)?.value())
        })
    }

    fn get(&self, cx: &mut Cx) -> Answer {
        self.execute(cx, |cx| {
            if !self.step(cx)? || self.raw.columns() == 0 {
                return Ok(cx.undefined());
            }
            let names = self.row_names(cx)?;
            self.row(cx, names.as_deref(), &mut Vec::new())
        })
    }

    fn run(&self, cx: &mut Cx) -> Answer {
        self.execute(cx, |cx| {
            self.step(cx)?;
            Ok(cx.undefined())
        })?;
        let (rowid, changes) = (self.connection.last_insert_rowid(), self.connection.changes());
        let rowid = integer(cx, rowid, self.big.get())?;
        let changes = integer(cx, changes, self.big.get())?;
        alike(cx, &binding().run, &[changes, rowid])
    }

    fn iterate(self: Rc<Self>, cx: &mut Cx, owner: JsValue) -> Answer {
        let resets = self.resets.get();
        made(cx, Rc::new(Iterator { statement: self, resets, is_done: Cell::new(false) }), owner)
    }

    /// What each method that runs it does first.
    fn begin(cx: &mut Cx, call: &Invocation) -> Result<Rc<Self>, Throw> {
        let statement = receiver::<Self>(cx, call.this)?;
        statement.usable(cx)?;
        {
            let _during = During::new(&statement.running);
            statement.reset(cx)?;
            statement.bind_all(cx, call.args)?;
        }
        Ok(statement)
    }

    fn close(&self, cx: &mut Cx) -> Answer {
        self.not_running(cx)?;
        if self.raw.is_busy() {
            self.database.not_authorizing(cx)?;
        }
        self.untrack();
        inside(cx, || {
            let _quiet = During::new(&self.database.quiet);
            self.raw.finalize();
        })?;
        self.names.take();
        Ok(cx.undefined())
    }

    fn untrack(&self) {
        self.database.statements.borrow_mut().remove(&std::ptr::from_ref(self).addr());
    }
}

impl Drop for Statement {
    fn drop(&mut self) {
        self.untrack();
        let _quiet = During::new(&self.database.quiet);
        self.raw.finalize();
    }
}

/// An object without a prototype of `values` by `names`, the last of those with the same name.
fn name_values(cx: &mut Cx, names: &[String], values: &[JsValue]) -> Result<Object, Throw> {
    let object = cx.new_object_from(cx.null())?;
    for (name, value) in names.iter().zip(values) {
        cx.set(object, name, *value)?;
    }
    Ok(object)
}

/// An object like `like` with those values.
fn alike(cx: &mut Cx, like: &Persistent<JsValue>, values: &[JsValue]) -> Answer {
    let like = like.get(cx)?;
    Ok(cx.new_object_like(like, values)?.ok_or_else(|| Throw::error("made with other properties"))?.value())
}

fn statement_all(cx: &mut Cx, call: Invocation) -> Answer {
    Statement::begin(cx, &call)?.all(cx)
}

fn statement_get(cx: &mut Cx, call: Invocation) -> Answer {
    Statement::begin(cx, &call)?.get(cx)
}

fn statement_run(cx: &mut Cx, call: Invocation) -> Answer {
    Statement::begin(cx, &call)?.run(cx)
}

fn statement_iterate(cx: &mut Cx, call: Invocation) -> Answer {
    let statement = Statement::begin(cx, &call)?;
    let this = cx.receiver(call.args)?;
    statement.iterate(cx, this)
}

/// The statement a method was called on, not finalized.
fn statement(cx: &mut Cx, call: &Invocation) -> Result<Rc<Statement>, Throw> {
    let statement = receiver::<Statement>(cx, call.this)?;
    statement.not_finalized(cx)?;
    Ok(statement)
}

fn statement_columns(cx: &mut Cx, call: Invocation) -> Answer {
    let statement = statement(cx, &call)?;
    let mut columns = Vec::new();
    for index in 0..statement.raw.columns() {
        let [column, database, table, kind] = statement.raw.column_origin(index);
        let name = Some(statement.column_name(cx, index)?);
        let mut values = [cx.null(); 5];
        for (value, text) in values.iter_mut().zip([column, database, name, table, kind]) {
            *value = nullable(cx, text.as_deref().map(str::as_bytes))?;
        }
        columns.push(alike(cx, &binding().column, &values)?);
    }
    Ok(cx.array_of(&columns)?.value())
}

fn statement_source_sql(cx: &mut Cx, call: Invocation) -> Answer {
    let sql = statement(cx, &call)?.raw.sql().unwrap_or_default();
    string(cx, sql.as_bytes())
}

fn statement_expanded_sql(cx: &mut Cx, call: Invocation) -> Answer {
    match statement(cx, &call)?.raw.expanded_sql() {
        Some(sql) => string(cx, sql.as_bytes()),
        None => {
            let error = sqlite_error(cx, "Expanded SQL text would exceed configured limits", None, None)?;
            Err(Throw::Value(error.value()))
        }
    }
}

fn statement_stat(cx: &mut Cx, call: Invocation) -> Answer {
    let statement = statement(cx, &call)?;
    let name = string_argument(cx, call.args, 0, "counter")?;
    match sys::COUNTERS.iter().find(|(counter, _)| *counter == name) {
        Some((_, counter)) => Ok(cx.number(statement.raw.counter(*counter, false).into())),
        None => Err(arg_value(cx, "The \"counter\" argument is not a valid statistic name.")),
    }
}

fn statement_reset_stats(cx: &mut Cx, call: Invocation) -> Answer {
    let statement = statement(cx, &call)?;
    for (_, counter) in sys::COUNTERS.iter().filter(|(_, counter)| *counter != sys::MEMORY_USED) {
        statement.raw.counter(*counter, true);
    }
    // One of them tells whether the names are still right.
    statement.names.take();
    Ok(cx.undefined())
}

fn statement_set(cx: &mut Cx, call: &Invocation, name: &str, place: fn(&Statement) -> &Cell<bool>) -> Answer {
    let statement = statement(cx, call)?;
    let on = bool_argument(cx, call.args, name)?;
    place(&statement).set(on);
    Ok(cx.undefined())
}

fn statement_set_bare(cx: &mut Cx, call: Invocation) -> Answer {
    statement_set(cx, &call, "allowBareNamedParameters", |statement| &statement.bare)
}

fn statement_set_unknown(cx: &mut Cx, call: Invocation) -> Answer {
    statement_set(cx, &call, "enabled", |statement| &statement.unknown)
}

fn statement_set_big(cx: &mut Cx, call: Invocation) -> Answer {
    statement_set(cx, &call, "readBigInts", |statement| &statement.big)
}

fn statement_set_arrays(cx: &mut Cx, call: Invocation) -> Answer {
    statement_set(cx, &call, "returnArrays", |statement| &statement.arrays)
}

fn statement_close(cx: &mut Cx, call: Invocation) -> Answer {
    statement(cx, &call)?.close(cx)
}

fn statement_dispose(cx: &mut Cx, call: Invocation) -> Answer {
    let statement = receiver::<Statement>(cx, call.this)?;
    if statement.raw.is_finalized() { Ok(cx.undefined()) } else { statement.close(cx) }
}

struct Iterator {
    statement: Rc<Statement>,
    /// How often the statement had been reset when it began.
    resets: u32,
    is_done: Cell<bool>,
}

fn iterator(cx: &mut Cx, call: &Invocation) -> Result<Rc<Iterator>, Throw> {
    let iterator = receiver::<Iterator>(cx, call.this)?;
    iterator.statement.not_finalized(cx)?;
    Ok(iterator)
}

fn iterator_end(cx: &mut Cx) -> Answer {
    alike(cx, &binding().step, &[cx.boolean(true), cx.null()])
}

fn iterator_next(cx: &mut Cx, call: Invocation) -> Answer {
    let iterator = iterator(cx, &call)?;
    if iterator.is_done.get() {
        return iterator_end(cx);
    }
    let statement = &iterator.statement;
    statement.usable(cx)?;
    if iterator.resets != statement.resets.get() {
        return Err(state(cx, "iterator was invalidated"));
    }
    let _during = During::new(&statement.running);
    if !statement.step(cx)? {
        iterator.is_done.set(true);
        let code = statement.rewind(cx)?;
        statement.check(cx, code)?;
        return iterator_end(cx);
    }
    let names = statement.row_names(cx)?;
    let row = statement.row(cx, names.as_deref(), &mut Vec::new())?;
    alike(cx, &binding().step, &[cx.boolean(false), row])
}

fn iterator_return(cx: &mut Cx, call: Invocation) -> Answer {
    let iterator = iterator(cx, &call)?;
    if !iterator.is_done.get() {
        iterator.statement.database.not_authorizing(cx)?;
        iterator.statement.not_running(cx)?;
        // What SQLite says of it is not heard: whoever leaves the loop may be throwing.
        iterator.statement.rewind(cx)?;
    }
    iterator.is_done.set(true);
    iterator_end(cx)
}

// Tag stores.

/// Statements by their text, those not used for the longest time gone.
struct TagStore {
    database: Rc<Database>,
    capacity: usize,
    kept: RefCell<Kept>,
}

#[derive(Default)]
struct Kept {
    /// Counts the uses.
    now: u64,
    by_text: HashMap<Rc<str>, (u64, Rc<Statement>)>,
    by_use: BTreeMap<u64, Rc<str>>,
}

impl Kept {
    fn get(&mut self, sql: &str) -> Option<Rc<Statement>> {
        let (used, statement) = self.by_text.get_mut(sql)?;
        let text = self.by_use.remove(used)?;
        if statement.raw.is_finalized() {
            self.by_text.remove(sql);
            return None;
        }
        self.now += 1;
        *used = self.now;
        self.by_use.insert(self.now, text);
        Some(statement.clone())
    }

    fn put(&mut self, sql: &str, statement: Rc<Statement>, capacity: usize) {
        if self.by_text.len() >= capacity
            && let Some((_, oldest)) = self.by_use.pop_first()
        {
            self.by_text.remove(&oldest);
        }
        let text: Rc<str> = sql.into();
        self.now += 1;
        self.by_use.insert(self.now, text.clone());
        self.by_text.insert(text, (self.now, statement));
    }
}

impl TagStore {
    /// The statement of a template literal, its values bound.
    fn begin(cx: &mut Cx, call: &Invocation) -> Result<Rc<Statement>, Throw> {
        let store = receiver::<Self>(cx, call.this)?;
        let connection = store.database.usable(cx)?;
        let args = call.args;
        let strings = cx.argument(args, 0)?;
        if cx.as_array(strings)?.is_none() {
            return Err(arg_type(cx, "First argument must be an array of strings (template literal)."));
        }
        let count = args.len() - 1;
        let mut sql = String::new();
        let mut at = 0;
        loop {
            let strings = cx.argument(args, 0)?;
            let Some(array) = cx.as_array(strings)?.filter(|array| cx.len(*array).is_ok_and(|length| at < length)) else { break };
            let part = cx.get_value(array, cx.number(at as f64))?;
            let Some(part) = text(cx, part)? else {
                return Err(arg_type(cx, "Template literal parts must be strings."));
            };
            sql += &part;
            if at < count {
                sql.push('?');
            }
            at += 1;
        }
        let kept = store.kept.borrow_mut().get(&sql);
        let statement = match kept {
            Some(statement) => statement,
            None => {
                let statement = store.database.prepare(cx, &connection, &sql, true)?;
                store.kept.borrow_mut().put(&sql, statement.clone(), store.capacity);
                statement
            }
        };
        statement.not_running(cx)?;
        let _during = During::new(&statement.running);
        statement.reset(cx)?;
        if statement.raw.parameters() as usize != count {
            return Err(arg_value(cx, "SQLite parameters must be bound using template literal placeholders."));
        }
        for at in 1..=count {
            let value = cx.argument(args, at)?;
            statement.bind(cx, at as i32, value)?;
        }
        drop(_during);
        Ok(statement)
    }
}

fn database_create_tag_store(cx: &mut Cx, call: Invocation) -> Answer {
    let database = receiver::<Database>(cx, call.this)?;
    database.usable(cx)?;
    let mut capacity = 1000;
    let value = cx.argument(call.args, 0)?;
    if !is_undefined(cx, value)? {
        const MESSAGE: &str = "The \"maxSize\" argument must be a positive integer.";
        let Some(size) = cx.as_number(value)? else { return Err(arg_type(cx, MESSAGE)) };
        if size.floor() != size || size <= 0.0 || size > f64::from(i32::MAX) {
            return Err(out_of_range(cx, MESSAGE));
        }
        capacity = size as usize;
    }
    let store = made(cx, Rc::new(TagStore { database, capacity, kept: RefCell::default() }), call.this)?;
    let capacity = cx.new_method("", 0, |cx, call| {
        let capacity = receiver::<TagStore>(cx, call.this)?.capacity;
        Ok(cx.number(capacity as f64))
    })?;
    let database = cx.new_method("", 0, |cx, call| {
        receiver::<TagStore>(cx, call.this)?;
        cx.kept(call.this)
    })?;
    let size = cx.new_method("", 0, |cx, call| {
        let size = receiver::<TagStore>(cx, call.this)?.kept.borrow().by_text.len();
        Ok(cx.number(size as f64))
    })?;
    for (name, getter) in [("capacity", capacity), ("db", database), ("size", size)] {
        let key = cx.string(name)?;
        cx.define_getter(store, key, getter)?;
    }
    Ok(store)
}

fn store_all(cx: &mut Cx, call: Invocation) -> Answer {
    TagStore::begin(cx, &call)?.all(cx)
}

fn store_get(cx: &mut Cx, call: Invocation) -> Answer {
    TagStore::begin(cx, &call)?.get(cx)
}

fn store_run(cx: &mut Cx, call: Invocation) -> Answer {
    TagStore::begin(cx, &call)?.run(cx)
}

fn store_iterate(cx: &mut Cx, call: Invocation) -> Answer {
    let statement = TagStore::begin(cx, &call)?;
    let this = cx.receiver(call.args)?;
    statement.iterate(cx, this)
}

fn store_clear(cx: &mut Cx, call: Invocation) -> Answer {
    // Dropped once nothing borrows the store.
    let kept = receiver::<TagStore>(cx, call.this)?.kept.take();
    drop(kept);
    Ok(cx.undefined())
}

// Backups.

/// Begins the backup that the arguments ask for: its id, how many pages to copy at once and whom to
/// tell of the progress; or why it cannot be made.
fn start_backup(cx: &mut Cx, call: Invocation) -> Answer {
    let args = call.args;
    let source = cx.argument(args, 0)?;
    if !is_object(cx, source)? {
        return Err(arg_type(cx, "The \"sourceDb\" argument must be an object."));
    }
    let database = receiver::<Database>(cx, source)?;
    database.connection(cx)?;
    let path = location(cx, args, 1)?;
    let (mut rate, mut names) = (100, [CString::from(c"main"), CString::from(c"main")]);
    let mut progress = None;
    if has_options(cx, args, 2, false)? {
        let value = option(cx, args, 2, "rate")?;
        if !is_undefined(cx, value)? {
            rate = int32(cx, value)?.ok_or_else(|| arg_type(cx, "The \"options.rate\" argument must be an integer."))?;
            if rate <= 0 {
                return Err(out_of_range(cx, "The \"options.rate\" argument must be a positive integer."));
            }
        }
        for (name, place) in ["source", "target"].into_iter().zip(&mut names) {
            let value = option(cx, args, 2, name)?;
            if !is_undefined(cx, value)? {
                let Some(value) = text(cx, value)? else {
                    return Err(arg_type(cx, &format!("The \"options.{name}\" argument must be a string.")));
                };
                *place = c_string(value);
            }
        }
        let value = option(cx, args, 2, "progress")?;
        if !is_undefined(cx, value)? {
            if cx.as_function(value)?.is_none() {
                return Err(arg_type(cx, "The \"options.progress\" argument must be a function."));
            }
            progress = Some(cx.push_handle(value)?);
        }
    }
    let connection = database.connection(cx)?;
    let [source, target] = &names;
    let mut values = [cx.undefined(); 4];
    match Backup::new(&connection, source, &path, target) {
        Ok(backup) => values[0] = cx.number(BACKUPS.with_borrow_mut(|backups| backups.insert(backup)).into()),
        Err(failure) => values[3] = failure_object(cx, &failure)?.value(),
    }
    values[1] = cx.number(rate.into());
    if let Some(progress) = progress {
        values[2] = cx.handle_at(progress)?;
    }
    Ok(cx.array_of(&values)?.value())
}

/// Copies some pages: what came of it, how many there are and how many are left.
fn step_backup(id: f64, pages: f64, resolver: Resolver<'_, Vec<f64>>) {
    let id = id as u32;
    let Some(mut backup) = BACKUPS.with_borrow_mut(|backups| backups.take(id)) else {
        return resolver.reject("the backup has ended");
    };
    let copy = move || {
        let code = backup.step(pages as i32);
        (backup, code)
    };
    resolver.spawn_blocking_map(Threads::Many, copy, move |(backup, code)| {
        let (total, left) = backup.progress();
        BACKUPS.with_borrow_mut(|backups| backups.put(id, backup));
        vec![code.into(), total.into(), left.into()]
    });
}

// The classes.

type Native = fn(&mut Cx<'_>, Invocation) -> Answer;

fn illegal_constructor(cx: &mut Cx, _: Invocation) -> Answer {
    Err(coded_error(cx, ErrorKind::Error, "Illegal constructor", "ERR_ILLEGAL_CONSTRUCTOR"))
}

/// Gives the prototype of `class` its methods; the one without a name goes by `dispose`.
fn prototype(cx: &mut Cx, class: Function, dispose: JsValue, methods: &[(&str, Native)]) -> Answer {
    let prototype = cx.get(class, "prototype")?;
    for (name, body) in methods {
        let method = cx.new_method(name, 0, *body)?;
        if name.is_empty() {
            cx.set_value(prototype, dispose, method)?;
        } else {
            cx.set(prototype, name, method)?;
        }
    }
    Ok(prototype)
}

thread_local! {
    /// `Symbol.iterator`
    static ITERATOR: RefCell<Option<Persistent<JsValue>>> = const { RefCell::new(None) };
}

fn binding_symbol(cx: &mut Cx) -> Answer {
    ITERATOR.with_borrow(|symbol| symbol.as_ref().map_or(Ok(cx.undefined()), |symbol| symbol.get(cx)))
}

/// Makes the module of what its JavaScript gives: `Object.keys`, `Object.hasOwn`, what makes the
/// limits of a database, what tells the channel's subscribers, `Symbol.iterator`, `Symbol.dispose`,
/// `Symbol.for('sqlite-type')` and `Iterator.prototype`. It runs no JavaScript.
fn setup(cx: &mut Cx, call: Invocation) -> Answer {
    let mut given = [cx.undefined(); 8];
    for (at, place) in given.iter_mut().enumerate() {
        *place = cx.argument(call.args, at)?;
    }
    let [keys, has_own, limits, publish, iterate, dispose, kind, iterators] = given;
    ITERATOR.set(Some(Persistent::new(cx, iterate)?));
    let function = |cx: &mut Cx, value: JsValue| -> Result<Persistent<Function>, Throw> {
        let function = cx.as_function(value)?.ok_or_else(|| Throw::type_error("expected a function"))?;
        Persistent::new(cx, function)
    };
    let like = |cx: &mut Cx, prototype: JsValue, names: &[&str]| -> Result<Persistent<JsValue>, Throw> {
        let object = cx.new_object_from(prototype)?;
        for name in names {
            cx.set(object, name, cx.undefined())?;
        }
        Persistent::new(cx, object.value())
    };
    let plain = cx.new_object()?;
    for name in ["changes", "lastInsertRowid"] {
        cx.set(plain, name, cx.undefined())?;
    }
    let nothing = cx.null();
    let binding = Binding {
        run: Persistent::new(cx, plain.value())?,
        step: like(cx, nothing, &["done", "value"])?,
        column: like(cx, nothing, &["column", "database", "name", "table", "type"])?,
        keys: function(cx, keys)?,
        has_own: function(cx, has_own)?,
        limits: function(cx, limits)?,
        publish: function(cx, publish)?,
    };
    BINDING.set(Some(Rc::new(binding)));

    let mut shared = Vec::with_capacity(5);
    for getter in [database_is_open as Native, database_is_transaction, database_limits] {
        shared.push(cx.new_method("", 0, getter)?.value());
    }
    shared.push(kind);
    shared.push(cx.string("node:sqlite")?.value());
    let shared = cx.array_of(&shared)?.value();
    let database = cx.new_function_with("Database", 0, shared, new_database)?;
    let methods: &[(&str, Native)] = &[
        ("open", database_open),
        ("close", database_close),
        ("", database_dispose),
        ("prepare", database_prepare),
        ("exec", database_exec),
        ("function", database_function),
        ("createTagStore", database_create_tag_store),
        ("location", database_location),
        ("aggregate", database_aggregate),
        ("createSession", database_create_session),
        ("applyChangeset", database_apply_changeset),
        ("enableLoadExtension", database_enable_load_extension),
        ("enableDefensive", database_enable_defensive),
        ("loadExtension", database_load_extension),
        ("serialize", database_serialize),
        ("deserialize", database_deserialize),
        ("setAuthorizer", database_set_authorizer),
        ("createModule", database_create_module),
    ];
    let object = prototype(cx, database, dispose, methods)?;
    let template = cx.new_object_from(object)?;
    define_database(cx, template.value(), shared)?;
    cx.set_class_template::<Rc<Database>>(template)?;

    let statement = cx.new_function("Statement", 0, illegal_constructor)?;
    let methods: &[(&str, Native)] = &[
        ("iterate", statement_iterate),
        ("all", statement_all),
        ("get", statement_get),
        ("run", statement_run),
        ("columns", statement_columns),
        ("stat", statement_stat),
        ("resetStats", statement_reset_stats),
        ("setAllowBareNamedParameters", statement_set_bare),
        ("setAllowUnknownNamedParameters", statement_set_unknown),
        ("setReadBigInts", statement_set_big),
        ("setReturnArrays", statement_set_arrays),
        ("close", statement_close),
        ("", statement_dispose),
    ];
    let object = prototype(cx, statement, dispose, methods)?;
    let template = cx.new_object_from(object)?;
    for (name, getter) in [("sourceSQL", statement_source_sql as Native), ("expandedSQL", statement_expanded_sql)] {
        let (key, getter) = (cx.string(name)?, cx.new_method("", 0, getter)?);
        cx.define_getter(template, key, getter)?;
    }
    cx.set_class_template::<Rc<Statement>>(template)?;

    let iterator = cx.new_function("StatementIterator", 0, illegal_constructor)?;
    let object = prototype(cx, iterator, dispose, &[("next", iterator_next), ("return", iterator_return)])?;
    cx.set_prototype(object, iterators)?;
    cx.set_class::<Rc<Iterator>>(object)?;

    let store = cx.new_function("SQLTagStore", 0, illegal_constructor)?;
    let methods: &[(&str, Native)] =
        &[("get", store_get), ("all", store_all), ("iterate", store_iterate), ("run", store_run), ("clear", store_clear)];
    let object = prototype(cx, store, dispose, methods)?;
    cx.set_class::<Rc<TagStore>>(object)?;

    let session = cx.new_function("Session", 0, illegal_constructor)?;
    let methods: &[(&str, Native)] =
        &[("changeset", session_changeset), ("patchset", session_patchset), ("close", session_close), ("", session_dispose)];
    let object = prototype(cx, session, dispose, methods)?;
    cx.set_class::<Rc<Session>>(object)?;

    let constants = cx.new_object_with(sys::CONSTANTS.len())?;
    for (name, value) in sys::CONSTANTS {
        cx.set(constants, name, cx.number((*value).into()))?;
    }
    let mut names = Vec::with_capacity(sys::LIMITS.len());
    for name in sys::LIMITS {
        names.push(cx.string(name)?.value());
    }
    let exports = cx.new_object()?;
    let limit_names = cx.array_of(&names)?.value();
    let (limit, start) = (cx.new_method("limit", 0, limit)?, cx.new_method("backup", 0, start_backup)?);
    for (name, value) in [
        ("Database", database.value()),
        ("Statement", statement.value()),
        ("Session", session.value()),
        ("constants", constants.value()),
        ("limitNames", limit_names),
        ("limit", limit.value()),
        ("startBackup", start.value()),
    ] {
        cx.set(exports, name, value)?;
    }
    Ok(exports.value())
}

fn install_module(registry: &mut Registry) -> Result<(), vela_host::RegistrationError> {
    registry
        .module("vela:node/sqlite")
        .function("prepareSetup", |cx: &mut Cx| -> Answer { Ok(cx.new_method("setup", 0, setup)?.value()) })?
        .function("setTraced", |on: bool| set_traced(on))?
        .async_function("stepBackup", step_backup)?
        .function("endBackup", |id: f64| {
            BACKUPS.with_borrow_mut(|backups| backups.remove(id as u32));
        })?
        .function("backupError", |cx: &mut Cx, id: f64| -> Answer {
            let failure = BACKUPS.with_borrow_mut(|backups| backups.get(id as u32).map(|backup| backup.failure()));
            match failure {
                Some(failure) => Ok(failure_object(cx, &failure)?.value()),
                None => Ok(cx.undefined()),
            }
        })?
        .function("resultError", |cx: &mut Cx, code: f64| -> Answer {
            let (code, meaning) = (code as i32, sys::describe(code as i32));
            Ok(sqlite_error(cx, &meaning, Some(code), Some(&meaning))?.value())
        })?;
    Ok(())
}

pub(crate) fn install(registry: &mut Registry) {
    install_module(registry).expect("vela:node/sqlite installs");
}
