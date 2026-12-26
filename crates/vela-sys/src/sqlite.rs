//! SQLite (the C library, built in) for node:sqlite: connections, statements, sessions and
//! backups, and the functions, tables and hooks that SQLite calls back.
//!
//! What the safe interface relies on:
//! 1. One thread. Nothing here is Send but a [Backup], whose step SQLite lets another thread
//!    make: the library is built with its mutexes (THREADSAFE=1).
//! 2. What SQLite is using stays. A callback can reach everything its caller can, so a
//!    connection counts the calls in progress and is not closed during one, a statement is
//!    neither stepped, reset nor finalized while it is in use, and a session that is dropped
//!    during a call is deleted after it.
//! 3. SQLite owns what it was given to call and frees it with the destructor given with it.
//!    Each callback holds its own count of what it runs meanwhile.
//! 4. A connection closed while a backup reads it lives on, unusable, until that ends
//!    (sqlite3_close_v2).

use libsqlite3_sys as ffi;
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::ffi::{CStr, CString, c_char, c_int, c_uint, c_void};
use std::ptr::{null, null_mut};
use std::rc::Rc;

pub use ffi::{
    SQLITE_ABORT, SQLITE_BUSY, SQLITE_CHANGESET_ABORT, SQLITE_DENY, SQLITE_DETERMINISTIC, SQLITE_DIRECTONLY, SQLITE_DONE, SQLITE_IGNORE,
    SQLITE_LOCKED, SQLITE_MISUSE, SQLITE_OK, SQLITE_ROW,
};

unsafe extern "C" {
    // The crate leaves this one out of its bindings.
    fn sqlite3_close_v2(db: *mut ffi::sqlite3) -> c_int;
}

/// The constants of node:sqlite.
pub const CONSTANTS: &[(&str, i32)] = &[
    ("SQLITE_CHANGESET_OMIT", ffi::SQLITE_CHANGESET_OMIT),
    ("SQLITE_CHANGESET_REPLACE", ffi::SQLITE_CHANGESET_REPLACE),
    ("SQLITE_CHANGESET_ABORT", ffi::SQLITE_CHANGESET_ABORT),
    ("SQLITE_CHANGESET_DATA", ffi::SQLITE_CHANGESET_DATA),
    ("SQLITE_CHANGESET_NOTFOUND", ffi::SQLITE_CHANGESET_NOTFOUND),
    ("SQLITE_CHANGESET_CONFLICT", ffi::SQLITE_CHANGESET_CONFLICT),
    ("SQLITE_CHANGESET_CONSTRAINT", ffi::SQLITE_CHANGESET_CONSTRAINT),
    ("SQLITE_CHANGESET_FOREIGN_KEY", ffi::SQLITE_CHANGESET_FOREIGN_KEY),
    ("SQLITE_OK", ffi::SQLITE_OK),
    ("SQLITE_DENY", ffi::SQLITE_DENY),
    ("SQLITE_IGNORE", ffi::SQLITE_IGNORE),
    ("SQLITE_CREATE_INDEX", ffi::SQLITE_CREATE_INDEX),
    ("SQLITE_CREATE_TABLE", ffi::SQLITE_CREATE_TABLE),
    ("SQLITE_CREATE_TEMP_INDEX", ffi::SQLITE_CREATE_TEMP_INDEX),
    ("SQLITE_CREATE_TEMP_TABLE", ffi::SQLITE_CREATE_TEMP_TABLE),
    ("SQLITE_CREATE_TEMP_TRIGGER", ffi::SQLITE_CREATE_TEMP_TRIGGER),
    ("SQLITE_CREATE_TEMP_VIEW", ffi::SQLITE_CREATE_TEMP_VIEW),
    ("SQLITE_CREATE_TRIGGER", ffi::SQLITE_CREATE_TRIGGER),
    ("SQLITE_CREATE_VIEW", ffi::SQLITE_CREATE_VIEW),
    ("SQLITE_DELETE", ffi::SQLITE_DELETE),
    ("SQLITE_DROP_INDEX", ffi::SQLITE_DROP_INDEX),
    ("SQLITE_DROP_TABLE", ffi::SQLITE_DROP_TABLE),
    ("SQLITE_DROP_TEMP_INDEX", ffi::SQLITE_DROP_TEMP_INDEX),
    ("SQLITE_DROP_TEMP_TABLE", ffi::SQLITE_DROP_TEMP_TABLE),
    ("SQLITE_DROP_TEMP_TRIGGER", ffi::SQLITE_DROP_TEMP_TRIGGER),
    ("SQLITE_DROP_TEMP_VIEW", ffi::SQLITE_DROP_TEMP_VIEW),
    ("SQLITE_DROP_TRIGGER", ffi::SQLITE_DROP_TRIGGER),
    ("SQLITE_DROP_VIEW", ffi::SQLITE_DROP_VIEW),
    ("SQLITE_INSERT", ffi::SQLITE_INSERT),
    ("SQLITE_PRAGMA", ffi::SQLITE_PRAGMA),
    ("SQLITE_READ", ffi::SQLITE_READ),
    ("SQLITE_SELECT", ffi::SQLITE_SELECT),
    ("SQLITE_TRANSACTION", ffi::SQLITE_TRANSACTION),
    ("SQLITE_UPDATE", ffi::SQLITE_UPDATE),
    ("SQLITE_ATTACH", ffi::SQLITE_ATTACH),
    ("SQLITE_DETACH", ffi::SQLITE_DETACH),
    ("SQLITE_ALTER_TABLE", ffi::SQLITE_ALTER_TABLE),
    ("SQLITE_REINDEX", ffi::SQLITE_REINDEX),
    ("SQLITE_ANALYZE", ffi::SQLITE_ANALYZE),
    ("SQLITE_CREATE_VTABLE", ffi::SQLITE_CREATE_VTABLE),
    ("SQLITE_DROP_VTABLE", ffi::SQLITE_DROP_VTABLE),
    ("SQLITE_FUNCTION", ffi::SQLITE_FUNCTION),
    ("SQLITE_SAVEPOINT", ffi::SQLITE_SAVEPOINT),
    ("SQLITE_COPY", ffi::SQLITE_COPY),
    ("SQLITE_RECURSIVE", ffi::SQLITE_RECURSIVE),
];

/// The limits of a connection by the names of node:sqlite. Each one's place is its number.
pub const LIMITS: [&str; 11] = [
    "length",
    "sqlLength",
    "column",
    "exprDepth",
    "compoundSelect",
    "vdbeOp",
    "functionArg",
    "attach",
    "likePatternLength",
    "variableNumber",
    "triggerDepth",
];
const _: () = assert!(ffi::SQLITE_LIMIT_LENGTH == 0 && ffi::SQLITE_LIMIT_ATTACHED == 7 && ffi::SQLITE_LIMIT_TRIGGER_DEPTH == 10);

/// How often a statement was compiled again.
pub const REPREPARE: i32 = ffi::SQLITE_STMTSTATUS_REPREPARE;
/// The memory a statement uses: no counter, so nothing resets it.
pub const MEMORY_USED: i32 = ffi::SQLITE_STMTSTATUS_MEMUSED;
/// The counters of a statement by the names of node:sqlite.
pub const COUNTERS: [(&str, i32); 9] = [
    ("fullscanStep", ffi::SQLITE_STMTSTATUS_FULLSCAN_STEP),
    ("sort", ffi::SQLITE_STMTSTATUS_SORT),
    ("autoindex", ffi::SQLITE_STMTSTATUS_AUTOINDEX),
    ("vmStep", ffi::SQLITE_STMTSTATUS_VM_STEP),
    ("reprepare", REPREPARE),
    ("run", ffi::SQLITE_STMTSTATUS_RUN),
    ("filterMiss", ffi::SQLITE_STMTSTATUS_FILTER_MISS),
    ("filterHit", ffi::SQLITE_STMTSTATUS_FILTER_HIT),
    ("memused", MEMORY_USED),
];

/// The settings of a connection that are on or off.
#[derive(Clone, Copy)]
pub enum Setting {
    /// A string in double quotes, in data statements.
    QuotedData,
    /// The same in schema statements.
    QuotedSchema,
    ForeignKeys,
    Defensive,
    LoadExtension,
}

/// The version of the library, as "3.55.0".
pub fn version() -> &'static str {
    ffi::SQLITE_VERSION.to_str().unwrap_or_default()
}

/// What a result code means.
pub fn describe(code: i32) -> String {
    // SAFETY: a static string for every code.
    unsafe { text(ffi::sqlite3_errstr(code)) }.unwrap_or_default()
}

/// A copy of the C string at `text`, unless it is null.
///
/// # Safety
/// It ends with a NUL, or is null.
unsafe fn text(text: *const c_char) -> Option<String> {
    // SAFETY: the caller's.
    (!text.is_null()).then(|| unsafe { CStr::from_ptr(text) }.to_string_lossy().into_owned())
}

/// What went wrong last on a connection.
pub struct Failure {
    /// The extended result code.
    pub code: i32,
    pub message: String,
}

/// # Safety
/// `db` is a connection, or null.
unsafe fn failure(db: *mut ffi::sqlite3) -> Failure {
    // SAFETY: both take a null connection too (as out of memory); the message is copied.
    unsafe { Failure { code: ffi::sqlite3_extended_errcode(db), message: text(ffi::sqlite3_errmsg(db)).unwrap_or_default() } }
}

/// A value of SQLite's. Text is UTF-8, but nothing has checked it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Datum<'a> {
    Null,
    Integer(i64),
    Real(f64),
    Text(&'a [u8]),
    Blob(&'a [u8]),
}

/// # Safety
/// `bytes` is null or has `length` bytes for `'a`.
unsafe fn slice<'a>(bytes: *const c_void, length: c_int) -> &'a [u8] {
    if bytes.is_null() || length <= 0 {
        return &[];
    }
    // SAFETY: the caller's.
    unsafe { std::slice::from_raw_parts(bytes.cast(), length as usize) }
}

/// The arguments of a function that SQL calls.
#[derive(Clone, Copy)]
pub struct Arguments<'a>(&'a [*mut ffi::sqlite3_value]);

impl<'a> Arguments<'a> {
    /// # Safety
    /// As SQLite gives them to a callback, for `'a`, its length.
    unsafe fn new(count: c_int, values: *mut *mut ffi::sqlite3_value) -> Self {
        // SAFETY: the caller's.
        Self(if count <= 0 || values.is_null() { &[] } else { unsafe { std::slice::from_raw_parts(values, count as usize) } })
    }

    pub fn len(self) -> usize {
        self.0.len()
    }

    pub fn is_empty(self) -> bool {
        self.0.is_empty()
    }

    pub fn get(self, index: usize) -> Datum<'a> {
        let value = self.0[index];
        // SAFETY: a value of the call in progress. It is asked for only as the type it has,
        // so SQLite converts nothing and its bytes stay where they are.
        unsafe {
            match ffi::sqlite3_value_type(value) {
                ffi::SQLITE_INTEGER => Datum::Integer(ffi::sqlite3_value_int64(value)),
                ffi::SQLITE_FLOAT => Datum::Real(ffi::sqlite3_value_double(value)),
                ffi::SQLITE_TEXT => {
                    let bytes = ffi::sqlite3_value_text(value);
                    Datum::Text(slice(bytes.cast(), ffi::sqlite3_value_bytes(value)))
                }
                ffi::SQLITE_BLOB => {
                    let bytes = ffi::sqlite3_value_blob(value);
                    Datum::Blob(slice(bytes, ffi::sqlite3_value_bytes(value)))
                }
                _ => Datum::Null,
            }
        }
    }
}

/// Where a function that SQL calls, or a column of a table, puts its result.
pub struct Context(*mut ffi::sqlite3_context);

impl Context {
    pub fn result(&self, value: Datum<'_>) {
        // SAFETY: the context of the call in progress; SQLite copies the bytes.
        unsafe {
            match value {
                Datum::Null => ffi::sqlite3_result_null(self.0),
                Datum::Integer(value) => ffi::sqlite3_result_int64(self.0, value),
                Datum::Real(value) => ffi::sqlite3_result_double(self.0, value),
                Datum::Text(bytes) => {
                    let encoding = ffi::SQLITE_UTF8 as _;
                    ffi::sqlite3_result_text64(self.0, bytes.as_ptr().cast(), bytes.len() as u64, ffi::SQLITE_TRANSIENT(), encoding);
                }
                Datum::Blob(bytes) => ffi::sqlite3_result_blob64(self.0, bytes.as_ptr().cast(), bytes.len() as u64, ffi::SQLITE_TRANSIENT()),
            }
        }
    }

    pub fn error(&self, message: &str) {
        // SAFETY: as in [Context::result].
        unsafe { ffi::sqlite3_result_error(self.0, message.as_ptr().cast(), message.len() as c_int) }
    }
}

/// A function of SQL's.
pub type Scalar = dyn Fn(&Context, Arguments<'_>);

/// What an aggregate keeps for one group; `None` before the first row.
pub type State = Option<Box<dyn Any>>;

/// An aggregate, or window, function of SQL's. Each call gets the group's state and gives it back.
pub trait Aggregate {
    /// A row comes in or, `inverse`, leaves the window.
    fn step(&self, state: State, context: &Context, arguments: Arguments<'_>, inverse: bool) -> State;
    /// Gives the result so far, or the `last` one.
    fn value(&self, state: State, context: &Context, last: bool) -> State;
}

/// Why a table's cursor stopped: a message, or nothing when whoever made it knows.
pub type Stopped = Option<String>;

/// A virtual table of one's own.
pub trait Table {
    /// Its `CREATE TABLE` statement.
    fn schema(&self) -> &CStr;
    /// Which of its columns are parameters, by their place.
    fn hidden(&self) -> &[bool];
    fn direct_only(&self) -> bool;
    fn open(&self) -> Box<dyn Cursor>;
}

/// A walk through the rows of a [Table]. It is dropped when SQLite closes it.
pub trait Cursor {
    /// Begins, at the first row, with those parameters the query gives: each one's number among the hidden columns.
    fn filter(&self, given: &[(usize, Datum<'_>)]) -> Result<(), Stopped>;
    fn next(&self) -> Result<(), Stopped>;
    fn done(&self) -> bool;
    /// Gives column `index` of those that are not hidden.
    fn column(&self, index: usize, context: &Context) -> Result<(), Stopped>;
}

/// Asked before a statement does something: the action and up to four names. SQLITE_OK allows it.
pub type Authorizer = dyn Fn(i32, [Option<&CStr>; 4]) -> i32;
/// Told of each statement that ended: its text with the values bound, and how many nanoseconds it took.
pub type Trace = dyn Fn(&str, i64);

#[derive(Default)]
struct Hooks {
    authorizer: RefCell<Option<Rc<Authorizer>>>,
    trace: RefCell<Option<Rc<Trace>>>,
}

/// A connection to a database.
pub struct Connection {
    /// Null once it is closed.
    raw: Cell<*mut ffi::sqlite3>,
    /// How many calls are in progress, one inside the other.
    calls: Cell<u32>,
    /// SQLite has its address while the connection is open.
    hooks: Box<Hooks>,
    sessions: RefCell<Vec<*mut ffi::sqlite3_session>>,
    /// Dropped during a call.
    doomed: RefCell<Vec<*mut ffi::sqlite3_session>>,
}

/// Counts for as long as it lives.
struct Counted<'a>(&'a Cell<u32>);

impl<'a> Counted<'a> {
    fn new(count: &'a Cell<u32>) -> Self {
        count.set(count.get() + 1);
        Self(count)
    }
}

impl Drop for Counted<'_> {
    fn drop(&mut self) {
        self.0.set(self.0.get() - 1);
    }
}

impl Connection {
    /// Opens the database file, or URI, `path`. One that failed only says why.
    pub fn open(path: &CStr, read_only: bool) -> Result<Self, Failure> {
        let access = if read_only { ffi::SQLITE_OPEN_READONLY } else { ffi::SQLITE_OPEN_READWRITE | ffi::SQLITE_OPEN_CREATE };
        let mut raw = null_mut();
        // SAFETY: the path ends with a NUL, and `raw` takes the connection, which this owns
        // from now on, one that failed too.
        let code = unsafe { ffi::sqlite3_open_v2(path.as_ptr(), &mut raw, access | ffi::SQLITE_OPEN_URI, null()) };
        let made = Self {
            raw: Cell::new(raw),
            calls: Cell::new(0),
            hooks: Box::default(),
            sessions: RefCell::default(),
            doomed: RefCell::default(),
        };
        if code == SQLITE_OK { Ok(made) } else { Err(made.failure()) }
    }

    pub fn is_open(&self) -> bool {
        !self.raw.get().is_null()
    }

    /// Runs `f` with the connection, which stays open meanwhile; `closed` without one.
    fn call<R>(&self, closed: R, f: impl FnOnce(*mut ffi::sqlite3) -> R) -> R {
        if !self.is_open() {
            return closed;
        }
        let result = {
            let _counted = Counted::new(&self.calls);
            f(self.raw.get())
        };
        if self.calls.get() == 0 {
            for session in self.doomed.take() {
                // SAFETY: it was a session of this connection, taken off its list when it was
                // dropped, and SQLite is not at work.
                unsafe { ffi::sqlite3session_delete(session) };
            }
        }
        result
    }

    /// Closes it. Not during a call: then it stays open, and the answer is `false`. Its
    /// statements have to be finalized before, or it lives on until they are.
    pub fn close(&self) -> bool {
        if self.calls.get() > 0 {
            return false;
        }
        let raw = self.raw.replace(null_mut());
        if raw.is_null() {
            return true;
        }
        // SAFETY: no call is in progress, and nothing finds the connection from here on. Its
        // sessions go first, as SQLite asks, and it forgets the hooks before they can go.
        unsafe {
            for session in self.sessions.take().into_iter().chain(self.doomed.take()) {
                ffi::sqlite3session_delete(session);
            }
            ffi::sqlite3_set_authorizer(raw, None, null_mut());
            ffi::sqlite3_trace_v2(raw, 0, None, null_mut());
            sqlite3_close_v2(raw);
        }
        true
    }

    pub fn failure(&self) -> Failure {
        // SAFETY: the connection, or null.
        unsafe { failure(self.raw.get()) }
    }

    pub fn set(&self, setting: Setting, on: bool) -> i32 {
        let which = match setting {
            Setting::QuotedData => ffi::SQLITE_DBCONFIG_DQS_DML,
            Setting::QuotedSchema => ffi::SQLITE_DBCONFIG_DQS_DDL,
            Setting::ForeignKeys => ffi::SQLITE_DBCONFIG_ENABLE_FKEY,
            Setting::Defensive => ffi::SQLITE_DBCONFIG_DEFENSIVE,
            Setting::LoadExtension => ffi::SQLITE_DBCONFIG_ENABLE_LOAD_EXTENSION,
        };
        // SAFETY: each of these takes a number and where to put the new state, or null.
        self.call(SQLITE_MISUSE, |db| unsafe { ffi::sqlite3_db_config(db, which, c_int::from(on), null_mut::<c_int>()) })
    }

    pub fn set_busy_timeout(&self, milliseconds: i32) {
        // SAFETY: an open connection.
        self.call(0, |db| unsafe { ffi::sqlite3_busy_timeout(db, milliseconds) });
    }

    /// Limit `which`, a place in [LIMITS], after it is set to `value` if that is not negative: the one before.
    pub fn limit(&self, which: usize, value: i32) -> i32 {
        // SAFETY: an open connection; an unknown number gives -1.
        self.call(-1, |db| unsafe { ffi::sqlite3_limit(db, which as c_int, value) })
    }

    pub fn in_transaction(&self) -> bool {
        // SAFETY: an open connection.
        self.call(false, |db| unsafe { ffi::sqlite3_get_autocommit(db) } == 0)
    }

    pub fn last_insert_rowid(&self) -> i64 {
        // SAFETY: an open connection.
        self.call(0, |db| unsafe { ffi::sqlite3_last_insert_rowid(db) })
    }

    pub fn changes(&self) -> i64 {
        // SAFETY: an open connection.
        self.call(0, |db| unsafe { ffi::sqlite3_changes64(db) })
    }

    /// The file of the database `name`, if it has one.
    pub fn file_name(&self, name: &CStr) -> Option<String> {
        // SAFETY: an open connection; the name is copied.
        self.call(None, |db| unsafe { text(ffi::sqlite3_db_filename(db, name.as_ptr())) }).filter(|name| !name.is_empty())
    }

    /// Runs every statement of `sql`.
    pub fn execute(&self, sql: &CStr) -> i32 {
        // SAFETY: an open connection, no callback, and no message asked for.
        self.call(SQLITE_MISUSE, |db| unsafe { ffi::sqlite3_exec(db, sql.as_ptr(), None, null_mut(), null_mut()) })
    }

    /// The database `name` as the bytes of its file. `Err(true)` when it is empty.
    pub fn serialize(&self, name: &CStr) -> Result<Vec<u8>, bool> {
        self.call(Err(false), |db| {
            let mut size = 0;
            // SAFETY: an open connection. The bytes, if any, are SQLite's and are freed here.
            unsafe {
                let bytes = ffi::sqlite3_serialize(db, name.as_ptr(), &mut size, 0);
                if bytes.is_null() {
                    return Err(size == 0);
                }
                let copy = std::slice::from_raw_parts(bytes, size as usize).to_vec();
                ffi::sqlite3_free(bytes.cast());
                Ok(copy)
            }
        })
    }

    /// Makes the database `name` one in memory with the content `bytes`.
    pub fn deserialize(&self, name: &CStr, bytes: &[u8]) -> i32 {
        if self.calls.get() > 0 {
            return SQLITE_BUSY;
        }
        self.call(SQLITE_MISUSE, |db| {
            let size = bytes.len();
            // SAFETY: the copy is SQLite's own memory, which it frees whether this fails or not.
            unsafe {
                let copy: *mut u8 = ffi::sqlite3_malloc64(size as u64).cast();
                if copy.is_null() {
                    return ffi::SQLITE_NOMEM;
                }
                copy.copy_from_nonoverlapping(bytes.as_ptr(), size);
                let flags = ffi::SQLITE_DESERIALIZE_FREEONCLOSE | ffi::SQLITE_DESERIALIZE_RESIZEABLE;
                ffi::sqlite3_deserialize(db, name.as_ptr(), copy, size as i64, size as i64, flags as c_uint)
            }
        })
    }

    /// Loads the extension in the library `path`: what went wrong, if something did.
    pub fn load_extension(&self, path: &CStr, entry: Option<&CStr>) -> Result<(), String> {
        self.call(Err(String::new()), |db| {
            let mut message = null_mut();
            // SAFETY: an open connection. What loading runs is the extension's; the message is freed here.
            unsafe {
                if ffi::sqlite3_load_extension(db, path.as_ptr(), entry.map_or(null(), CStr::as_ptr), &mut message) == SQLITE_OK {
                    return Ok(());
                }
                let copy = text(message).unwrap_or_default();
                ffi::sqlite3_free(message.cast());
                Err(copy)
            }
        })
    }

    /// Makes `function` the SQL function `name` of `arity` arguments, any number when negative.
    pub fn create_function(&self, name: &CStr, arity: i32, flags: i32, function: Rc<Scalar>) -> i32 {
        unsafe extern "C" fn call(context: *mut ffi::sqlite3_context, count: c_int, values: *mut *mut ffi::sqlite3_value) {
            // SAFETY: the function's own data, below; the arguments are the call's.
            let (function, arguments) = unsafe { (user_data::<Rc<Scalar>>(context), Arguments::new(count, values)) };
            function(&Context(context), arguments);
        }
        self.call(SQLITE_MISUSE, |db| {
            let data = Box::into_raw(Box::new(function)).cast();
            let flags = ffi::SQLITE_UTF8 | flags;
            // SAFETY: SQLite owns the data now and frees it with `destroy`, also when this fails.
            unsafe { ffi::sqlite3_create_function_v2(db, name.as_ptr(), arity, flags, data, Some(call), None, None, Some(destroy::<Rc<Scalar>>)) }
        })
    }

    /// Makes `aggregate` the SQL function `name`: one for windows when rows can leave it, `inverse`.
    pub fn create_aggregate(&self, name: &CStr, arity: i32, flags: i32, inverse: bool, aggregate: Rc<dyn Aggregate>) -> i32 {
        type Held = Rc<dyn Aggregate>;
        /// The state of the group, which is out of its place while the aggregate has it.
        ///
        /// # Safety
        /// `context` is that of a call of an aggregate made here.
        unsafe fn with(context: *mut ffi::sqlite3_context, f: impl FnOnce(&Held, State) -> State) {
            // SAFETY: SQLite gives each group zeroed room for a pointer, the same each time.
            // Only this function writes it: a box, or null.
            unsafe {
                let aggregate = user_data::<Held>(context);
                let place: *mut *mut Box<dyn Any> = ffi::sqlite3_aggregate_context(context, size_of::<usize>() as c_int).cast();
                if place.is_null() {
                    return ffi::sqlite3_result_error_nomem(context);
                }
                let state = place.replace(null_mut());
                let state = (!state.is_null()).then(|| *Box::from_raw(state));
                if let Some(state) = f(&aggregate, state) {
                    place.write(Box::into_raw(Box::new(state)));
                }
            }
        }
        unsafe extern "C" fn step(context: *mut ffi::sqlite3_context, count: c_int, values: *mut *mut ffi::sqlite3_value) {
            // SAFETY: a call of the aggregate.
            unsafe { with(context, |aggregate, state| aggregate.step(state, &Context(context), Arguments::new(count, values), false)) }
        }
        unsafe extern "C" fn leave(context: *mut ffi::sqlite3_context, count: c_int, values: *mut *mut ffi::sqlite3_value) {
            // SAFETY: a call of the aggregate.
            unsafe { with(context, |aggregate, state| aggregate.step(state, &Context(context), Arguments::new(count, values), true)) }
        }
        unsafe extern "C" fn value(context: *mut ffi::sqlite3_context) {
            // SAFETY: a call of the aggregate.
            unsafe { with(context, |aggregate, state| aggregate.value(state, &Context(context), false)) }
        }
        unsafe extern "C" fn last(context: *mut ffi::sqlite3_context) {
            // SAFETY: a call of the aggregate, the group's last: nothing would free what it leaves.
            unsafe {
                with(context, |aggregate, state| {
                    drop(aggregate.value(state, &Context(context), true));
                    None
                });
            }
        }
        self.call(SQLITE_MISUSE, |db| {
            let data = Box::into_raw(Box::new(aggregate)).cast();
            let flags = ffi::SQLITE_UTF8 | flags;
            let (value, leave): (Option<unsafe extern "C" fn(_)>, Option<unsafe extern "C" fn(_, _, _)>) =
                if inverse { (Some(value), Some(leave)) } else { (None, None) };
            // SAFETY: as in [Connection::create_function].
            unsafe {
                ffi::sqlite3_create_window_function(db, name.as_ptr(), arity, flags, data, Some(step), Some(last), value, leave, Some(destroy::<Held>))
            }
        })
    }

    /// Makes `table` the virtual table module `name`.
    pub fn create_module(&self, name: &CStr, table: Rc<dyn Table>) -> i32 {
        self.call(SQLITE_MISUSE, |db| {
            let data = Box::into_raw(Box::new(table)).cast();
            // SAFETY: as in [Connection::create_function]; the module's functions are static.
            unsafe { ffi::sqlite3_create_module_v2(db, name.as_ptr(), &vtab::MODULE, data, Some(destroy::<Rc<dyn Table>>)) }
        })
    }

    pub fn set_authorizer(&self, authorizer: Option<Rc<Authorizer>>) -> i32 {
        unsafe extern "C" fn ask(
            hooks: *mut c_void,
            action: c_int,
            a: *const c_char,
            b: *const c_char,
            c: *const c_char,
            d: *const c_char,
        ) -> c_int {
            // SAFETY: the connection's hooks, which outlive its being open.
            let asked = unsafe { &*hooks.cast::<Hooks>() }.authorizer.borrow().clone();
            // SAFETY: each is null or a C string for the length of this call.
            let names = [a, b, c, d].map(|name| (!name.is_null()).then(|| unsafe { CStr::from_ptr(name) }));
            asked.map_or(SQLITE_OK, |asked| asked(action, names))
        }
        self.call(SQLITE_MISUSE, |db| {
            let ask: Option<unsafe extern "C" fn(_, _, _, _, _, _) -> _> = if authorizer.is_some() { Some(ask) } else { None };
            // One that is running holds itself.
            drop(self.hooks.authorizer.replace(authorizer));
            // SAFETY: the hooks have an address of their own and live as long as `self`, which closes the connection first.
            unsafe { ffi::sqlite3_set_authorizer(db, ask, (&raw const *self.hooks).cast_mut().cast()) }
        })
    }

    pub fn set_trace(&self, trace: Option<Rc<Trace>>) {
        unsafe extern "C" fn tell(_: c_uint, hooks: *mut c_void, statement: *mut c_void, nanoseconds: *mut c_void) -> c_int {
            // SAFETY: the connection's hooks; for SQLITE_TRACE_PROFILE, the only event asked for,
            // the others are the statement and a 64-bit number.
            unsafe {
                let told = (*hooks.cast::<Hooks>()).trace.borrow().clone();
                if let Some(told) = told {
                    let statement = statement.cast();
                    let sql = expanded(statement).or_else(|| text(ffi::sqlite3_sql(statement)));
                    if let Some(sql) = sql {
                        told(&sql, *nanoseconds.cast::<i64>());
                    }
                }
            }
            0
        }
        self.call((), |db| {
            let on = trace.is_some();
            drop(self.hooks.trace.replace(trace));
            let tell: Option<unsafe extern "C" fn(_, _, _, _) -> _> = if on { Some(tell) } else { None };
            // SAFETY: as in [Connection::set_authorizer].
            unsafe {
                let events = if on { ffi::SQLITE_TRACE_PROFILE as c_uint } else { 0 };
                ffi::sqlite3_trace_v2(db, events, tell, (&raw const *self.hooks).cast_mut().cast());
            }
        });
    }

    /// Makes the changes of a changeset: which tables, and what to do about a conflict.
    pub fn apply_changeset(&self, changes: &mut [u8], filter: Option<&dyn Fn(&CStr) -> bool>, conflict: &dyn Fn(i32) -> i32) -> i32 {
        type Asked<'a> = (Option<&'a dyn Fn(&CStr) -> bool>, &'a dyn Fn(i32) -> i32);
        unsafe extern "C" fn wanted(asked: *mut c_void, table: *const c_char) -> c_int {
            // SAFETY: `asked` below, and a C string.
            let (asked, table) = unsafe { (&*asked.cast::<Asked<'_>>(), CStr::from_ptr(table)) };
            c_int::from(asked.0.is_none_or(|filter| filter(table)))
        }
        unsafe extern "C" fn conflicts(asked: *mut c_void, kind: c_int, _: *mut ffi::sqlite3_changeset_iter) -> c_int {
            // SAFETY: `asked` below.
            (unsafe { &*asked.cast::<Asked<'_>>() }).1(kind)
        }
        let Ok(length) = c_int::try_from(changes.len()) else { return ffi::SQLITE_TOOBIG };
        let asked: Asked<'_> = (filter, conflict);
        let wanted: Option<unsafe extern "C" fn(_, _) -> _> = if filter.is_some() { Some(wanted) } else { None };
        self.call(SQLITE_MISUSE, |db| {
            // SAFETY: the bytes and `asked` are borrowed for longer than this call.
            unsafe {
                ffi::sqlite3changeset_apply(
                    db,
                    length,
                    changes.as_mut_ptr().cast(),
                    wanted,
                    Some(conflicts),
                    (&raw const asked).cast_mut().cast(),
                )
            }
        })
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        // No call is in progress: one borrows this.
        self.close();
    }
}

/// Frees what a function, an aggregate or a table was made with.
unsafe extern "C" fn destroy<T>(data: *mut c_void) {
    // SAFETY: SQLite calls this once with the pointer of a leaked `Box<T>`.
    drop(unsafe { Box::from_raw(data.cast::<T>()) });
}

/// The function that `context` is of, which may be replaced while it runs.
///
/// # Safety
/// It was made with a `Box<T>` as its data.
unsafe fn user_data<T: Clone>(context: *mut ffi::sqlite3_context) -> T {
    // SAFETY: the caller's.
    unsafe { (*ffi::sqlite3_user_data(context).cast::<T>()).clone() }
}

/// The text of a statement with the values bound to it; none when that is too long.
///
/// # Safety
/// `statement` is one.
unsafe fn expanded(statement: *mut ffi::sqlite3_stmt) -> Option<String> {
    // SAFETY: the caller's; the text is copied and freed.
    unsafe {
        let sql = ffi::sqlite3_expanded_sql(statement);
        let copy = text(sql);
        ffi::sqlite3_free(sql.cast());
        copy
    }
}

/// A compiled statement.
pub struct Statement {
    connection: Rc<Connection>,
    /// Null once it is finalized.
    raw: Cell<*mut ffi::sqlite3_stmt>,
    /// How many calls use it.
    uses: Cell<u32>,
}

impl Statement {
    /// Compiles the first statement of `sql`, up to its first NUL; `Ok(None)` when it has none.
    /// `kept`: it will be used often.
    pub fn new(connection: &Rc<Connection>, sql: &str, kept: bool) -> Result<Option<Self>, i32> {
        let Ok(length) = c_int::try_from(sql.len()) else { return Err(ffi::SQLITE_TOOBIG) };
        let mut raw = null_mut();
        let flags = if kept { ffi::SQLITE_PREPARE_PERSISTENT as c_uint } else { 0 };
        let code = connection.call(SQLITE_MISUSE, |db| {
            // SAFETY: SQLite reads no further than `length` and copies the text.
            unsafe { ffi::sqlite3_prepare_v3(db, sql.as_ptr().cast(), length, flags, &mut raw, null_mut()) }
        });
        if code != SQLITE_OK {
            return Err(code);
        }
        Ok((!raw.is_null()).then(|| Self { connection: connection.clone(), raw: Cell::new(raw), uses: Cell::new(0) }))
    }

    pub fn is_finalized(&self) -> bool {
        self.raw.get().is_null()
    }

    /// Runs `f`, which SQLite can call back from; `refused` when it is finalized or in use.
    fn run<R>(&self, refused: R, f: impl FnOnce(*mut ffi::sqlite3_stmt) -> R) -> R {
        if self.uses.get() > 0 || self.is_finalized() {
            return refused;
        }
        let _counted = Counted::new(&self.uses);
        self.connection.call(None, |_| Some(f(self.raw.get()))).unwrap_or(refused)
    }

    /// Finalizes it, unless it is in use.
    pub fn finalize(&self) -> bool {
        if self.uses.get() > 0 {
            return false;
        }
        let raw = self.raw.replace(null_mut());
        if !raw.is_null() {
            // SAFETY: nothing uses it, or finds it from here on. A connection that is closed
            // already lives on until this.
            let finalize = |raw| unsafe { ffi::sqlite3_finalize(raw) };
            if self.connection.is_open() {
                self.connection.call(0, |_| finalize(raw));
            } else {
                finalize(raw);
            }
        }
        true
    }

    /// Goes on to the next row (SQLITE_ROW) or the end (SQLITE_DONE).
    pub fn step(&self) -> i32 {
        // SAFETY: a statement that nothing else uses, as everywhere below.
        self.run(SQLITE_MISUSE, |raw| unsafe { ffi::sqlite3_step(raw) })
    }

    pub fn reset(&self) -> i32 {
        // SAFETY: see [Statement::step].
        self.run(SQLITE_MISUSE, |raw| unsafe { ffi::sqlite3_reset(raw) })
    }

    pub fn clear_bindings(&self) -> i32 {
        // SAFETY: see [Statement::step].
        self.run(SQLITE_MISUSE, |raw| unsafe { ffi::sqlite3_clear_bindings(raw) })
    }

    /// Binds parameter `index`, from 1.
    pub fn bind(&self, index: i32, value: Datum<'_>) -> i32 {
        // SAFETY: see [Statement::step]; SQLite copies the bytes. It takes a null pointer for
        // NULL, which that of an empty slice is not.
        self.run(SQLITE_MISUSE, |raw| unsafe {
            match value {
                Datum::Null => ffi::sqlite3_bind_null(raw, index),
                Datum::Integer(value) => ffi::sqlite3_bind_int64(raw, index, value),
                Datum::Real(value) => ffi::sqlite3_bind_double(raw, index, value),
                Datum::Text(bytes) => {
                    let encoding = ffi::SQLITE_UTF8 as _;
                    ffi::sqlite3_bind_text64(raw, index, bytes.as_ptr().cast(), bytes.len() as u64, ffi::SQLITE_TRANSIENT(), encoding)
                }
                Datum::Blob(bytes) => {
                    ffi::sqlite3_bind_blob64(raw, index, bytes.as_ptr().cast(), bytes.len() as u64, ffi::SQLITE_TRANSIENT())
                }
            }
        })
    }

    /// What does not change it can be asked while it runs too.
    fn ask<R>(&self, finalized: R, f: impl FnOnce(*mut ffi::sqlite3_stmt) -> R) -> R {
        if self.is_finalized() { finalized } else { f(self.raw.get()) }
    }

    pub fn parameters(&self) -> i32 {
        // SAFETY: a statement; so below.
        self.ask(0, |raw| unsafe { ffi::sqlite3_bind_parameter_count(raw) })
    }

    /// The number of the parameter `name`, its prefix with it; 0 when there is none.
    pub fn parameter(&self, name: &CStr) -> i32 {
        // SAFETY: a statement and a C string.
        self.ask(0, |raw| unsafe { ffi::sqlite3_bind_parameter_index(raw, name.as_ptr()) })
    }

    pub fn parameter_name(&self, index: i32) -> Option<String> {
        // SAFETY: a statement; the name is copied.
        self.ask(None, |raw| unsafe { text(ffi::sqlite3_bind_parameter_name(raw, index)) })
    }

    /// Whether parameter `index` is bound by its place: it has no name, or a number for one.
    pub fn is_positional(&self, index: i32) -> bool {
        // SAFETY: a statement; the name is a C string or null.
        self.ask(true, |raw| unsafe {
            let name = ffi::sqlite3_bind_parameter_name(raw, index);
            name.is_null() || *name.cast::<u8>() == b'?'
        })
    }

    pub fn columns(&self) -> i32 {
        // SAFETY: a statement.
        self.ask(0, |raw| unsafe { ffi::sqlite3_column_count(raw) })
    }

    /// `f` with column `index` of the row it is at.
    pub fn column<R>(&self, index: i32, f: impl FnOnce(Datum<'_>) -> R) -> R {
        if self.is_finalized() {
            return f(Datum::Null);
        }
        // Whatever `f` does, the row stays.
        let _counted = Counted::new(&self.uses);
        let raw = self.raw.get();
        // SAFETY: a statement that is not stepped, reset or finalized until `f` is done. The
        // column is asked for only as the type it has, so its bytes stay where they are.
        let value = unsafe {
            match ffi::sqlite3_column_type(raw, index) {
                ffi::SQLITE_INTEGER => Datum::Integer(ffi::sqlite3_column_int64(raw, index)),
                ffi::SQLITE_FLOAT => Datum::Real(ffi::sqlite3_column_double(raw, index)),
                ffi::SQLITE_TEXT => {
                    let bytes = ffi::sqlite3_column_text(raw, index);
                    Datum::Text(slice(bytes.cast(), ffi::sqlite3_column_bytes(raw, index)))
                }
                ffi::SQLITE_BLOB => {
                    let bytes = ffi::sqlite3_column_blob(raw, index);
                    Datum::Blob(slice(bytes, ffi::sqlite3_column_bytes(raw, index)))
                }
                _ => Datum::Null,
            }
        };
        f(value)
    }

    pub fn column_name(&self, index: i32) -> Option<String> {
        // SAFETY: a statement; the name is copied, as are those below.
        self.ask(None, |raw| unsafe { text(ffi::sqlite3_column_name(raw, index)) })
    }

    /// The column of a table, the database, the table and the type that column `index` comes from.
    pub fn column_origin(&self, index: i32) -> [Option<String>; 4] {
        // SAFETY: a statement.
        self.ask([const { None }; 4], |raw| unsafe {
            [
                text(ffi::sqlite3_column_origin_name(raw, index)),
                text(ffi::sqlite3_column_database_name(raw, index)),
                text(ffi::sqlite3_column_table_name(raw, index)),
                text(ffi::sqlite3_column_decltype(raw, index)),
            ]
        })
    }

    pub fn sql(&self) -> Option<String> {
        // SAFETY: a statement.
        self.ask(None, |raw| unsafe { text(ffi::sqlite3_sql(raw)) })
    }

    pub fn expanded_sql(&self) -> Option<String> {
        // SAFETY: a statement.
        self.ask(None, |raw| unsafe { expanded(raw) })
    }

    /// Whether it was stepped and neither ended nor was reset.
    pub fn is_busy(&self) -> bool {
        // SAFETY: a statement.
        self.ask(false, |raw| unsafe { ffi::sqlite3_stmt_busy(raw) } != 0)
    }

    /// One of [COUNTERS], which starts again from 0 if it is `reset`.
    pub fn counter(&self, which: i32, reset: bool) -> i32 {
        // SAFETY: a statement.
        self.ask(0, |raw| unsafe { ffi::sqlite3_stmt_status(raw, which, c_int::from(reset)) })
    }
}

impl Drop for Statement {
    fn drop(&mut self) {
        // Nothing uses it: a use borrows this.
        self.finalize();
    }
}

/// Records the changes made on a connection.
pub struct Session {
    connection: Rc<Connection>,
    raw: *mut ffi::sqlite3_session,
}

impl Session {
    /// Of the changes to `table`, or to every one, of the database `name`.
    pub fn new(connection: &Rc<Connection>, name: &CStr, table: Option<&CStr>) -> Result<Self, i32> {
        let mut raw = null_mut();
        // SAFETY: an open connection; `raw` takes the session, which the connection's list has from now on.
        let code = connection.call(SQLITE_MISUSE, |db| unsafe { ffi::sqlite3session_create(db, name.as_ptr(), &mut raw) });
        if code != SQLITE_OK {
            return Err(code);
        }
        connection.sessions.borrow_mut().push(raw);
        let session = Self { connection: connection.clone(), raw };
        // SAFETY: a session, and a C string or null.
        let code = unsafe { ffi::sqlite3session_attach(raw, table.map_or(null(), CStr::as_ptr)) };
        if code == SQLITE_OK { Ok(session) } else { Err(code) }
    }

    /// Whether its connection is, too.
    pub fn is_open(&self) -> bool {
        self.connection.sessions.borrow().contains(&self.raw)
    }

    /// The changes, all there is to know of them or, `patch`, only what applying them needs.
    pub fn changes(&self, patch: bool) -> Result<Vec<u8>, i32> {
        if !self.is_open() {
            return Err(SQLITE_MISUSE);
        }
        self.connection.call(Err(SQLITE_MISUSE), |_| {
            let (mut length, mut bytes) = (0, null_mut());
            // SAFETY: a session its open connection has. The bytes are SQLite's and are freed here.
            unsafe {
                let make = if patch { ffi::sqlite3session_patchset } else { ffi::sqlite3session_changeset };
                let code = make(self.raw, &mut length, &mut bytes);
                if code != SQLITE_OK {
                    return Err(code);
                }
                let copy = slice(bytes, length).to_vec();
                ffi::sqlite3_free(bytes);
                Ok(copy)
            }
        })
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let mut sessions = self.connection.sessions.borrow_mut();
        // Else closing the connection deleted it.
        if let Some(at) = sessions.iter().position(|session| *session == self.raw) {
            sessions.swap_remove(at);
            self.connection.doomed.borrow_mut().push(self.raw);
            drop(sessions);
            // Deletes it, now or when the calls in progress end.
            self.connection.call((), |_| ());
        }
    }
}

/// A copy of a database being made, some pages at a time.
pub struct Backup {
    target: *mut ffi::sqlite3,
    raw: *mut ffi::sqlite3_backup,
    /// Where its connection's functions are, which ending it can free.
    home: std::thread::ThreadId,
}

// SAFETY: SQLite locks what a step uses. Everything but the step is for [Backup::home]: dropped
// elsewhere, it is left as it is.
unsafe impl Send for Backup {}

impl Backup {
    /// Of the database `source_name` of `source` to `target_name` of the file, or URI, `path`.
    pub fn new(source: &Connection, source_name: &CStr, path: &CStr, target_name: &CStr) -> Result<Self, Failure> {
        let mut target = null_mut();
        let flags = ffi::SQLITE_OPEN_READWRITE | ffi::SQLITE_OPEN_CREATE | ffi::SQLITE_OPEN_URI;
        // SAFETY: as in [Connection::open]; what is made is this one's to end.
        unsafe {
            let code = ffi::sqlite3_open_v2(path.as_ptr(), &mut target, flags, null());
            let mut made = Self { target, raw: null_mut(), home: std::thread::current().id() };
            if code == SQLITE_OK {
                made.raw = source.call(null_mut(), |db| ffi::sqlite3_backup_init(target, target_name.as_ptr(), db, source_name.as_ptr()));
            }
            if made.raw.is_null() { Err(made.failure()) } else { Ok(made) }
        }
    }

    /// Copies up to `pages` pages.
    pub fn step(&mut self, pages: i32) -> i32 {
        // SAFETY: a backup in progress, which nothing else uses.
        unsafe { ffi::sqlite3_backup_step(self.raw, pages) }
    }

    /// How many pages there are, and how many are left.
    pub fn progress(&self) -> (i32, i32) {
        // SAFETY: a backup in progress.
        unsafe { (ffi::sqlite3_backup_pagecount(self.raw), ffi::sqlite3_backup_remaining(self.raw)) }
    }

    /// What went wrong with the copy.
    pub fn failure(&self) -> Failure {
        // SAFETY: a connection, or null.
        unsafe { failure(self.target) }
    }
}

impl Drop for Backup {
    fn drop(&mut self) {
        if std::thread::current().id() == self.home {
            // SAFETY: the end of both, in this order. Each takes null.
            unsafe {
                ffi::sqlite3_backup_finish(self.raw);
                sqlite3_close_v2(self.target);
            }
        }
    }
}

/// The functions of every [Table]'s module.
mod vtab {
    use super::*;

    type Held = Rc<dyn Table>;

    #[repr(C)]
    struct Made {
        base: ffi::sqlite3_vtab,
        table: Held,
    }

    #[repr(C)]
    struct Walk {
        base: ffi::sqlite3_vtab_cursor,
        cursor: Option<Box<dyn Cursor>>,
        /// What the query gave for each hidden column; null for the others.
        given: Vec<*mut ffi::sqlite3_value>,
        row: i64,
    }

    // SAFETY: made with functions and nulls alone, and SQLite does not write to it.
    pub(super) static MODULE: ffi::sqlite3_module = ffi::sqlite3_module {
        iVersion: 1,
        xCreate: Some(connect),
        xConnect: Some(connect),
        xBestIndex: Some(best_index),
        xDisconnect: Some(disconnect),
        xDestroy: Some(disconnect),
        xOpen: Some(open),
        xClose: Some(close),
        xFilter: Some(filter),
        xNext: Some(next),
        xEof: Some(eof),
        xColumn: Some(column),
        xRowid: Some(row_id),
        xUpdate: None,
        xBegin: None,
        xSync: None,
        xCommit: None,
        xRollback: None,
        xFindFunction: None,
        xRename: None,
        xSavepoint: None,
        xRelease: None,
        xRollbackTo: None,
        xShadowName: None,
        xIntegrity: None,
    };

    /// A C string of SQLite's own memory.
    fn owned(text: &str) -> *mut c_char {
        let text = CString::new(text.replace('\0', "")).unwrap_or_default();
        // SAFETY: a format with one string.
        unsafe { ffi::sqlite3_mprintf(c"%s".as_ptr(), text.as_ptr()) }
    }

    unsafe extern "C" fn connect(
        db: *mut ffi::sqlite3,
        table: *mut c_void,
        _: c_int,
        _: *const *const c_char,
        made: *mut *mut ffi::sqlite3_vtab,
        message: *mut *mut c_char,
    ) -> c_int {
        // SAFETY: the module's data, and places for the table and a message, as SQLite gives them.
        unsafe {
            let table = (*table.cast::<Held>()).clone();
            let code = ffi::sqlite3_declare_vtab(db, table.schema().as_ptr());
            if code != SQLITE_OK {
                *message = ffi::sqlite3_mprintf(c"%s".as_ptr(), ffi::sqlite3_errmsg(db));
                return code;
            }
            if table.direct_only() {
                ffi::sqlite3_vtab_config(db, ffi::SQLITE_VTAB_DIRECTONLY);
            }
            *made = Box::into_raw(Box::new(Made { base: std::mem::zeroed(), table })).cast();
        }
        SQLITE_OK
    }

    unsafe extern "C" fn disconnect(made: *mut ffi::sqlite3_vtab) -> c_int {
        // SAFETY: from `connect`, and called once.
        drop(unsafe { Box::from_raw(made.cast::<Made>()) });
        SQLITE_OK
    }

    /// Wants each parameter the query gives; its plan is in `idxStr`, their numbers in order.
    unsafe extern "C" fn best_index(made: *mut ffi::sqlite3_vtab, info: *mut ffi::sqlite3_index_info) -> c_int {
        // SAFETY: a table of `connect`; the lists of `info` are as long as it says.
        unsafe {
            let info = &mut *info;
            let count = usize::try_from(info.nConstraint).unwrap_or_default();
            let (constraints, usage) = if count == 0 {
                (&[][..], &mut [][..])
            } else {
                (std::slice::from_raw_parts(info.aConstraint, count), std::slice::from_raw_parts_mut(info.aConstraintUsage, count))
            };
            let mut plan = Vec::new();
            let hidden = (*made.cast::<Made>()).table.hidden().iter().enumerate().filter(|(_, hidden)| **hidden);
            for (number, (column, _)) in hidden.enumerate() {
                let equals = |at: &usize| {
                    let constraint = &constraints[*at];
                    constraint.iColumn == column as c_int && c_int::from(constraint.op) == ffi::SQLITE_INDEX_CONSTRAINT_EQ as c_int
                };
                let mut given = (0..count).filter(equals).peekable();
                if given.peek().is_none() {
                    continue;
                }
                // A value that is not there yet in this plan: SQLite has to find another.
                let Some(at) = given.find(|at| constraints[*at].usable != 0) else { return ffi::SQLITE_CONSTRAINT };
                plan.push(number.to_string());
                usage[at].argvIndex = plan.len() as c_int;
                usage[at].omit = 1;
            }
            if !plan.is_empty() {
                info.idxStr = owned(&plan.join(","));
                if info.idxStr.is_null() {
                    return ffi::SQLITE_NOMEM;
                }
                info.needToFreeIdxStr = 1;
            }
            info.idxNum = plan.len() as c_int;
            // Cheaper with each, or the plan without them could be chosen.
            let rows = (1000.0 / 10f64.powi(plan.len() as i32)).max(1.0);
            info.estimatedRows = rows as i64;
            info.estimatedCost = rows;
        }
        SQLITE_OK
    }

    unsafe extern "C" fn open(made: *mut ffi::sqlite3_vtab, cursor: *mut *mut ffi::sqlite3_vtab_cursor) -> c_int {
        // SAFETY: a table of `connect`, and a place for the cursor.
        unsafe {
            let table = &(*made.cast::<Made>()).table;
            let walk =
                Walk { base: std::mem::zeroed(), cursor: Some(table.open()), given: vec![null_mut(); table.hidden().len()], row: 0 };
            *cursor = Box::into_raw(Box::new(walk)).cast();
        }
        SQLITE_OK
    }

    fn release(given: &mut [*mut ffi::sqlite3_value]) {
        for value in given {
            // SAFETY: a copy of `filter`'s, or null.
            unsafe { ffi::sqlite3_value_free(std::mem::replace(value, null_mut())) };
        }
    }

    unsafe extern "C" fn close(cursor: *mut ffi::sqlite3_vtab_cursor) -> c_int {
        // SAFETY: from `open`, and called once.
        let mut walk = unsafe { Box::from_raw(cursor.cast::<Walk>()) };
        drop(walk.cursor.take());
        release(&mut walk.given);
        SQLITE_OK
    }

    /// # Safety
    /// `cursor` is one of a table of `connect`.
    unsafe fn finish(cursor: *mut ffi::sqlite3_vtab_cursor, result: Result<(), Stopped>) -> c_int {
        let Err(stopped) = result else { return SQLITE_OK };
        if let Some(message) = stopped {
            // SAFETY: the table's own message, which is SQLite's memory or null.
            unsafe {
                let table = (*cursor).pVtab;
                ffi::sqlite3_free((*table).zErrMsg.cast());
                (*table).zErrMsg = owned(&message);
            }
        }
        ffi::SQLITE_ERROR
    }

    unsafe extern "C" fn filter(
        cursor: *mut ffi::sqlite3_vtab_cursor,
        _: c_int,
        plan: *const c_char,
        count: c_int,
        values: *mut *mut ffi::sqlite3_value,
    ) -> c_int {
        // SAFETY: a cursor of `open`, the plan of `best_index` and the values it asked for. SQLite
        // does not call a cursor again before its last call is over.
        unsafe {
            let walk = &mut *cursor.cast::<Walk>();
            let made = &*(*cursor).pVtab.cast::<Made>();
            let columns: Vec<usize> = made.table.hidden().iter().enumerate().filter(|(_, hidden)| **hidden).map(|(at, _)| at).collect();
            release(&mut walk.given);
            walk.row = 0;
            let plan = text(plan).unwrap_or_default();
            let arguments = Arguments::new(count, values);
            let mut given = Vec::with_capacity(arguments.len());
            for (at, number) in plan.split(',').filter(|number| !number.is_empty()).take(arguments.len()).enumerate() {
                let Some((number, &column)) = number.parse().ok().and_then(|number: usize| Some((number, columns.get(number)?))) else {
                    return ffi::SQLITE_ERROR;
                };
                // SQLite may ask for the column again, to compare it.
                walk.given[column] = ffi::sqlite3_value_dup(arguments.0[at]);
                if walk.given[column].is_null() {
                    return ffi::SQLITE_NOMEM;
                }
                given.push((number, arguments.get(at)));
            }
            let result = walk.cursor.as_ref().map_or(Err(None), |rows| rows.filter(&given));
            walk.row = 1;
            finish(cursor, result)
        }
    }

    unsafe extern "C" fn next(cursor: *mut ffi::sqlite3_vtab_cursor) -> c_int {
        // SAFETY: as in `filter`.
        unsafe {
            let walk = &mut *cursor.cast::<Walk>();
            walk.row += 1;
            let result = walk.cursor.as_ref().map_or(Err(None), |rows| rows.next());
            finish(cursor, result)
        }
    }

    unsafe extern "C" fn eof(cursor: *mut ffi::sqlite3_vtab_cursor) -> c_int {
        // SAFETY: as in `filter`.
        c_int::from(unsafe { &*cursor.cast::<Walk>() }.cursor.as_ref().is_none_or(|rows| rows.done()))
    }

    unsafe extern "C" fn column(cursor: *mut ffi::sqlite3_vtab_cursor, context: *mut ffi::sqlite3_context, index: c_int) -> c_int {
        // SAFETY: as in `filter`.
        unsafe {
            let walk = &*cursor.cast::<Walk>();
            let made = &*(*cursor).pVtab.cast::<Made>();
            let hidden = made.table.hidden();
            let Some(&is_hidden) = usize::try_from(index).ok().and_then(|index| hidden.get(index)) else {
                ffi::sqlite3_result_null(context);
                return SQLITE_OK;
            };
            let index = index as usize;
            if is_hidden {
                match walk.given[index] {
                    value if value.is_null() => ffi::sqlite3_result_null(context),
                    value => ffi::sqlite3_result_value(context, value),
                }
                return SQLITE_OK;
            }
            let place = hidden[..index].iter().filter(|hidden| !**hidden).count();
            let result = walk.cursor.as_ref().map_or(Err(None), |rows| rows.column(place, &Context(context)));
            finish(cursor, result)
        }
    }

    unsafe extern "C" fn row_id(cursor: *mut ffi::sqlite3_vtab_cursor, row: *mut i64) -> c_int {
        // SAFETY: as in `filter`, and a place for the number.
        unsafe { *row = (*cursor.cast::<Walk>()).row };
        SQLITE_OK
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn memory() -> Rc<Connection> {
        Rc::new(Connection::open(c":memory:", false).ok().unwrap())
    }

    #[test]
    fn what_a_callback_uses_stays() {
        let db = memory();
        assert_eq!(db.execute(c"create table t(a)"), SQLITE_OK);
        let session = RefCell::new(Session::new(&db, c"main", None).ok());
        let held: Rc<RefCell<Option<Rc<Statement>>>> = Rc::default();
        let (inner, statement) = (Rc::downgrade(&db), held.clone());
        let function = move |context: &Context, _: Arguments<'_>| {
            let (db, statement) = (inner.upgrade().unwrap(), statement.borrow().clone().unwrap());
            // Its own function is replaced, and nothing it runs in goes.
            let other: Rc<Scalar> = Rc::new(|context, _| context.result(Datum::Integer(2)));
            let _ = db.create_function(c"f", 0, 0, other);
            drop(session.take());
            let refused = !db.close() && !statement.finalize() && statement.step() == SQLITE_MISUSE && statement.reset() == SQLITE_MISUSE;
            context.result(Datum::Integer(i64::from(refused)));
        };
        assert_eq!(db.create_function(c"f", 0, 0, Rc::new(function)), SQLITE_OK);
        let statement = Rc::new(Statement::new(&db, "select f()", false).unwrap().unwrap());
        *held.borrow_mut() = Some(statement.clone());
        assert_eq!(statement.step(), SQLITE_ROW);
        statement.column(0, |value| assert_eq!(value, Datum::Integer(1)));
        assert_eq!(statement.step(), SQLITE_DONE);
        assert!(statement.finalize() && db.close() && !db.is_open());
        assert_eq!(db.execute(c"select 1"), SQLITE_MISUSE);
    }

    #[test]
    fn the_build_has_what_node_has() {
        let db = memory();
        for sql in [
            c"create virtual table f using fts5(a)",
            c"create virtual table r using rtree(i, a, b)",
            c"create virtual table g using geopoly()",
            c"select sin(1), percentile(1, 50), json('[1]') from dbstat",
        ] {
            assert_eq!(db.execute(sql), SQLITE_OK, "{sql:?}: {}", db.failure().message);
        }
        assert!(Session::new(&db, c"main", None).is_ok());
    }
}
