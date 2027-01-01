//! Built-in functions that have to be Rust: `Math`, number parsing and formatting,
//! string case and trimming, `Object.keys`. The prelude calls them through the
//! `native` instruction, by name; JavaScript code reaches them through the prelude's
//! objects (`Math.floor`, `Number.parseInt`, `"s".toUpperCase()`, ...).

use crate::{Fault, RunError, ieee754};
use crate::heap::{Heap, Names, array_index, number_units};
use crate::value::{Pool, S, SLICE, Units, V, Val, View, to_number};

/// Every native, by the name the prelude calls it with, and the id the loader turns that
/// name into: its index in `NATIVES`.
macro_rules! natives {
    ($($id:ident = $name:literal,)*) => {
        #[allow(non_camel_case_types, clippy::upper_case_acronyms, dead_code)]
        #[repr(u32)]
        enum Id {
            $($id,)*
        }
        pub(crate) const NATIVES: &[&str] = &[$($name,)*];
        /// Each native's id, for `call`'s dispatch.
        pub(crate) mod id {
            $(pub(crate) const $id: u32 = super::Id::$id as u32;)*
        }
    };
}

natives! {
    // Math
    ABS = "abs",
    ACOS = "acos",
    ACOSH = "acosh",
    ASIN = "asin",
    ASINH = "asinh",
    ATAN = "atan",
    ATANH = "atanh",
    ATAN2 = "atan2",
    CBRT = "cbrt",
    CEIL = "ceil",
    CLZ32 = "clz32",
    COS = "cos",
    COSH = "cosh",
    EXP = "exp",
    EXPM1 = "expm1",
    F16ROUND = "f16round",
    FLOOR = "floor",
    FROUND = "fround",
    HYPOT = "hypot",
    IMUL = "imul",
    LOG = "log",
    LOG1P = "log1p",
    LOG10 = "log10",
    LOG2 = "log2",
    MAX = "max",
    MIN = "min",
    POW = "pow",
    RANDOM = "random",
    ROUND = "round",
    SIGN = "sign",
    SIN = "sin",
    SINH = "sinh",
    SQRT = "sqrt",
    TAN = "tan",
    TANH = "tanh",
    TRUNC = "trunc",
    // Conversions and parsing
    TO_NUMBER = "toNumber",
    TO_STRING = "toString",
    PARSE_FLOAT = "parseFloat",
    PARSE_INT = "parseInt",
    TO_FIXED = "toFixed",
    TO_EXPONENTIAL = "toExponential",
    TO_PRECISION = "toPrecision",
    NUMBER_TO_STRING = "numberToString",
    // What the source wrote for the value being iterated, for `getIterator`'s error.
    ITERATED = "iterated",
    // Strings
    CONCAT = "concat",
    FROM_CHAR_CODE = "fromCharCode",
    CHAR_CODE_AT = "charCodeAt",
    // Of `text` and `at`: `Insn::UnitAt`.
    UNIT_AT = "unitAt",
    POINT_AT = "pointAt",
    TO_UPPER_CASE = "toUpperCase",
    TO_LOWER_CASE = "toLowerCase",
    NORMALIZE = "normalize",
    TRIM = "trim",
    TRIM_START = "trimStart",
    TRIM_END = "trimEnd",
    LONE_SURROGATE = "loneSurrogate",
    SPLIT = "split",
    // Objects and arrays
    IS_ARRAY = "isArray",
    KEYS = "keys",
    FOR_IN_KEYS = "forInKeys",
    FOR_IN_STILL = "forInStill",
    DELETIONS = "deletions",
    ARGUMENTS_OBJECT = "argumentsObject",
    DELETE_PROPERTY = "deleteProperty",
    DELETE_PLAIN = "deletePlain",
    // Names
    NOT_DEFINED = "notDefined",
    ASSIGN_CONST = "assignConst",
    COMPILER_BUG = "compilerBug",
    // Classes
    CLASS_CALL = "classCall",
    WITHOUT_PROTOTYPE = "withoutPrototype",
    // Property attributes
    DEFINE_PROPERTY = "defineProperty",
    PROPERTY_FLAGS = "propertyFlags",
    OWN_NAMES = "ownNames",
    RESTRICT = "restrict",
    RESTRICTED = "restricted",
    DEFINE_ACCESSOR = "defineAccessor",
    ACCESSOR_PAIR = "accessorPair",
    OWN_SNAPSHOT = "ownSnapshot",
    MAKE_PROXY = "makeProxy",
    REVOKE_PROXY = "revokeProxy",
    // A proxy becomes what its target, a namespace object, is.
    SETTLE_PROXY = "settleProxy",
    // `[target, handler]` of a proxy, or `[null, null]` once revoked; undefined otherwise.
    PROXY_RECORD = "proxyRecord",
    SUPER_GET = "superGet",
    SUPER_GET_NAMED = "superGetNamed",
    CLASS_PARENT = "classParent",
    CLASS_HERITAGE = "classHeritage",
    DERIVED_RETURN = "derivedReturn",
    DESTRUCTURED = "destructured",
    PLAIN_SPECIES = "plainSpecies",
    ARRAY_ITSELF = "arrayItself",
    ARRAY_ITERATES = "arrayIterates",
    READS_BY_INDEX = "readsByIndex",
    ARRAY_DIRECT = "arrayDirect",
    ARRAY_SETUP = "arraySetup",
    ARRAY_BUILTIN = "arrayBuiltin",
    // `elementsAfter(array, from)`: what a pattern's `...rest` takes.
    ELEMENTS_AFTER = "elementsAfter",
    FUNCTION_SOURCE = "functionSource",
    NEW_TARGET = "newTarget",
    ARM_NEW_TARGET = "armNewTarget",
    NEW_BOUND = "newBound",
    BOUND_PARTS = "boundParts",
    ORDINARY_HAS_INSTANCE = "ordinaryHasInstance",
    PROTOTYPE_OF = "prototypeOf",
    OBJECT_TEXT = "objectText",
    SAME_SHAPE = "sameShape",
    COLLECT_GARBAGE = "collectGarbage",
    DEBUG_PRINT = "debugPrint",
    CONSTRUCTOR_NAME = "constructorName",
    NOTE_CONSTRUCTOR = "noteConstructor",
    SET_PROTOTYPE = "setPrototype",
    LITERAL_PROTOTYPE = "literalPrototype",
    CREATE_OBJECT = "createObject",
    SET_INTRINSIC = "setIntrinsic",
    GET_INTRINSIC = "getIntrinsic",
    SET_DIRECT = "setDirect",
    // Symbols
    NEW_SYMBOL = "newSymbol",
    SYMBOL_DESCRIPTION = "symbolDescription",
    OWN_SYMBOLS = "ownSymbols",
    // Holes
    HOLEY = "holey",
    SORT_PRESENT = "sortPresent",
    SORT_HOLES = "sortHoles",
    NEXT_ITEM = "nextItem",
    SORT_WRITE = "sortWrite",
    PUSH_HOLE = "pushHole",
    SPLICE_ELEMENTS = "spliceElements",
    // Map and Set
    NEW_PRIVATE_SYMBOL = "newPrivateSymbol",
    // Class private members (`#x`)
    PRIVATE_GET = "privateGet",
    PRIVATE_SET = "privateSet",
    PRIVATE_ADD = "privateAdd",
    PRIVATE_ADD_ACCESSOR = "privateAddAccessor",
    PRIVATE_HAS = "privateHas",
    COLLECTION_NEW = "collectionNew",
    COLLECTION_STORE = "collectionStore",
    COLLECTION_GET = "collectionGet",
    COLLECTION_HAS = "collectionHas",
    COLLECTION_SET = "collectionSet",
    COLLECTION_DELETE = "collectionDelete",
    COLLECTION_CLEAR = "collectionClear",
    COLLECTION_SIZE = "collectionSize",
    COLLECTION_NEXT = "collectionNext",
    COLLECTION_PIN = "collectionPin",
    // WeakRef and FinalizationRegistry
    WEAK_NEW = "weakNew",
    WEAK_GET = "weakGet",
    REGISTRY_NEW = "registryNew",
    REGISTRY_ADD = "registryAdd",
    REGISTRY_HAS = "registryHas",
    REGISTRY_REMOVE = "registryRemove",
    NEXT_FINALIZED = "nextFinalized",
    // Modules
    SEAL_NAMESPACE = "sealNamespace",
    // Generators
    TASK_STATE = "taskState",
    TASK_END = "taskEnd",
    NEW_GENERATOR = "newGenerator",
    LAST_RESULT = "lastResult",
    STEP_NEXT = "stepNext",
    STEP_RESULT = "stepResult",
    DRAIN_INTO = "drainInto",
    NEW_ASYNC_GENERATOR = "newAsyncGenerator",
    ASYNC_GENERATOR_RECORD = "asyncGeneratorRecord",
    TRACE_COMBINATION = "traceCombination",
    REGEXP_COMPILE = "regexpCompile",
    REGEXP_EXEC = "regexpExec",
    REGEXP_PLAIN = "regexpPlain",
    REGEXP_LEGACY = "regexpLegacy",
    REGEXP_LEGACY_SET = "regexpLegacySet",
    REGEXP_LITERAL = "regexpLiteral",
    PROTO_GUARD = "protoGuard",
    DATE_NOW = "dateNow",
    DATE_OFFSET = "dateOffset",
    ZONE_INFO = "zoneInfo",
    SET_ZONE = "setZone",
    DATE_FORMAT = "dateFormat",
    COLLATE = "collate",
    SEGMENT_ENDS = "segmentEnds",
    NUMBER_FORMAT = "numberFormat",
    DATE_PARSE = "dateParse",
    DATE_ISO = "dateIso",
    JSON_PARSE = "jsonParse",
    JSON_QUOTE = "jsonQuote",
    // Promises
    IS_CONSTRUCTOR = "isConstructor",
    GETTER_OF = "getterOf",
    PROMISE_SETUP = "promiseSetup",
    PROMISE_INIT = "promiseInit",
    NEW_PROMISE = "newPromise",
    IS_PROMISE = "isPromise",
    FUNCTION_KIND = "functionKind",
    FUNCTION_SLOPPY = "functionSloppy",
    PROMISE_STATE = "promiseState",
    PROMISE_HANDLED = "promiseHandled",
    PROMISE_RESULT = "promiseResult",
    PROMISE_MARK_HANDLED = "promiseMarkHandled",
    PROMISE_TRACK = "promiseTrack",
    PROMISE_TRACKED = "promiseTracked",
    PROMISE_TELL = "promiseTell",
    PERFORM_THEN = "performThen",
    PROMISE_FULFILL = "promiseFulfill",
    PROMISE_REJECT = "promiseReject",
    PROMISE_RESOLVE_FAST = "promiseResolveFast",
    PROMISE_SETTLE = "promiseSettle",
    NOTE_HOOKS = "noteHooks",
    TAKE_SETTLED = "takeSettled",
    ENQUEUE_THENABLE = "enqueueThenable",
    ENQUEUE_CALLBACK = "enqueueCallback",
    NEXT_JOB = "nextJob",
    NEXT_UNHANDLED = "nextUnhandled",
    AWAIT_PROMISE = "awaitPromise",
    // Timers and the event loop
    TIMER_START = "timerStart",
    TIMER_CLEAR = "timerClear",
    TIMER_REF = "timerRef",
    TIMERS_REFED = "timersRefed",
    TIMER_DUE = "timerDue",
    LOOP_NOW = "loopNow",
    UNCAUGHT_REPORT = "uncaughtReport",
    // ArrayBuffer, typed arrays and DataView
    BUFFER_NEW = "bufferNew",
    BUFFER_LENGTH = "bufferLength",
    BUFFER_DETACH = "bufferDetach",
    BUFFER_DETACHED = "bufferDetached",
    BUFFER_PIN = "bufferPin",
    BUFFER_MOVES = "bufferMoves",
    BUFFER_SHARED = "bufferShared",
    BUFFER_RESIZE = "bufferResize",
    BUFFER_COPY = "bufferCopy",
    BUFFER_SHARE = "bufferShare",
    ATOMICS_UPDATE = "atomicsUpdate",
    ATOMICS_WAIT = "atomicsWait",
    ATOMICS_NOTIFY = "atomicsNotify",
    BUFFER_TRANSFER = "bufferTransfer",
    VIEW_NEW = "viewNew",
    VIEW_KIND = "viewKind",
    VIEW_OUT_OF_BOUNDS = "viewOutOfBounds",
    VIEW_BUFFER = "viewBuffer",
    VIEW_OFFSET = "viewOffset",
    VIEW_LENGTH = "viewLength",
    VIEW_TRACKS = "viewTracks",
    VIEW_SHOW = "viewShow",
    VIEW_HAS_BUFFER = "viewHasBuffer",
    TYPED_SET = "typedSet",
    TYPED_INDEX = "typedIndex",
    TYPED_COPY = "typedCopy",
    TYPED_FILL = "typedFill",
    TYPED_SORT = "typedSort",
    DATA_GET = "dataGet",
    DATA_SET = "dataSet",
    // BigInts
    BIGINT_FROM = "bigintFrom",
    BIGINT_TO_NUMBER = "bigintToNumber",
    BIGINT_TO_STRING = "bigintToString",
    BIGINT_AS_N = "bigintAsN",
    CAPTURE_FRAMES = "captureFrames",
    ERROR_INIT = "errorInit",
    FORMAT_FRAMES = "formatFrames",
    FRAME_PARTS = "frameParts",
    CURRENT_REALM = "currentRealm",
    SET_REALM = "setRealm",
    RENEW_STRUCTURE = "renewStructure",
    ITERATOR_METHOD = "iteratorMethod",
    WALKED_STORE = "walkedStore",
    WALK_NEXT = "walkNext",
    WALKED_ITEM = "walkedItem",
    WALKED_PAIR = "walkedPair",
    CHANGED_ITERATION = "changedIteration",
    ARRAY_SPREADS = "arraySpreads",
    PLAIN_ITERABLE = "plainIterable",
    APPEND_ELEMENT = "appendElement",
    PROPERTY_KEY = "propertyKey",
    STRUCTURED_CLONE_PLAIN = "structuredClonePlain",
    WRAP_STRING = "wrapString",
    SERIALIZE = "serialize",
    DESERIALIZE = "deserialize",
}

/// The next of `best` and `v` for `Math.max` (`max`) or `Math.min`. NaN wins; of two
/// zeros, `max` keeps `+0` and `min` keeps `-0`.
pub(crate) fn better_extreme(best: f64, v: f64, max: bool) -> f64 {
    let better = if v.is_nan() || best.is_nan() {
        v.is_nan()
    } else if v == best {
        v.is_sign_negative() != max && best.is_sign_negative() == max
    } else {
        (v > best) == max
    };
    if better { v } else { best }
}

/// `Math.max`, `Math.min` or `Math.hypot`, native `id`, of `args`. `None` when any is not a
/// number: the prelude converts them, in order.
pub(crate) fn math_of_numbers(id: u32, args: &[Val]) -> Option<f64> {
    if id != id::HYPOT {
        let max = id == id::MAX;
        let mut best = if max { f64::NEG_INFINITY } else { f64::INFINITY };
        for arg in args {
            let v = arg.as_num()?;
            // Most are plainly more or less than the best: only a tie (`-0`) or a NaN asks.
            if v > best {
                best = if max { v } else { best };
            } else if v < best {
                best = if max { best } else { v };
            } else {
                best = better_extreme(best, v, max);
            }
        }
        return Some(best);
    }
    let (mut most, mut nan) = (0.0, false);
    for arg in args {
        let size = arg.as_num()?.abs();
        nan |= size.is_nan();
        if size > most {
            most = size;
        }
    }
    if most == f64::INFINITY || most == 0.0 && !nan {
        return Some(most);
    }
    if nan {
        return Some(f64::NAN);
    }
    // As V8: scaled by the largest, so that no square overflows, and Kahan's sum.
    let (mut sum, mut lost) = (0.0, 0.0);
    for arg in args {
        let part = arg.as_num()?.abs() / most;
        let term = part * part - lost;
        let next = sum + term;
        lost = (next - sum) - term;
        sum = next;
    }
    Some(sum.sqrt() * most)
}

/// The function of `Math` native `id` is, of `x`, and of `y` when it takes two.
#[inline(always)]
pub(crate) fn math(id: u32, x: f64, y: f64) -> f64 {
    match id {
        id::ABS => x.abs(),
        id::ACOS => ieee754::acos(x),
        id::ACOSH => ieee754::acosh(x),
        id::ASIN => ieee754::asin(x),
        id::ASINH => ieee754::asinh(x),
        id::ATAN => ieee754::atan(x),
        id::ATANH => ieee754::atanh(x),
        id::ATAN2 => ieee754::atan2(x, y),
        id::CBRT => ieee754::cbrt(x),
        id::CEIL => x.ceil(),
        id::CLZ32 => f64::from(to_uint32(x).leading_zeros()),
        id::COS => ieee754::cos(x),
        id::COSH => ieee754::cosh(x),
        id::EXP => ieee754::exp(x),
        id::EXPM1 => ieee754::expm1(x),
        id::F16ROUND => f16round(x),
        id::FLOOR => x.floor(),
        id::FROUND => f64::from(x as f32),
        id::IMUL => f64::from((to_uint32(x) as i32).wrapping_mul(to_uint32(y) as i32)),
        id::LOG => ieee754::log(x),
        id::LOG1P => ieee754::log1p(x),
        id::LOG10 => ieee754::log10(x),
        id::LOG2 => ieee754::log2(x),
        id::POW => crate::value::pow(x, y),
        // Halves round up, toward +Infinity; the sign of zero is kept.
        id::ROUND => {
            if !x.is_finite() || x == 0.0 {
                return x;
            }
            let floor = x.floor();
            let r = if x - floor >= 0.5 { floor + 1.0 } else { floor };
            if r == 0.0 && x < 0.0 { -0.0 } else { r }
        }
        id::SIGN => if x.is_nan() || x == 0.0 { x } else { x.signum() },
        id::SIN => ieee754::sin(x),
        id::SINH => ieee754::sinh(x),
        id::SQRT => x.sqrt(),
        id::TAN => ieee754::tan(x),
        id::TANH => ieee754::tanh(x),
        id::TRUNC => x.trunc(),
        _ => unreachable!("no function of Math"),
    }
}

/// `x` as the nearest half-precision number, ties to even.
fn f16round(x: f64) -> f64 {
    let size = x.abs();
    if !x.is_finite() || size == 0.0 {
        return x;
    }
    if size >= 65520.0 {
        return f64::INFINITY.copysign(x);
    }
    // One unit in the last place: ten bits below the first, and never under 2^-24.
    let first = (size.to_bits() >> 52) as i32 - 1023;
    let unit = 2f64.powi((first - 10).max(-24));
    ((size / unit).round_ties_even() * unit).copysign(x)
}

/// The index of native `name`.
pub(crate) fn lookup(name: &str) -> Option<u32> {
    NATIVES.iter().position(|&n| n == name).map(|i| i as u32)
}

/// `text.toUpperCase()` (`upper`) or `text.toLowerCase()`.
pub(crate) fn change_case(heap: &mut Heap, pool: Pool<'_>, text: Val, upper: bool) -> Result<Val, RunError> {
    if let Some(changed) = heap.change_case_latin1(pool, text, upper)? {
        return Ok(changed);
    }
    let text = heap.to_units(pool, text)?;
    let out = map_text(&text, |run| if upper { run.to_uppercase() } else { run.to_lowercase() });
    heap.alloc_str(&out)
}

/// Calls native `id` with `args`.
/// Whether native `id` asks for more of the `Vm` than its heap: the calls under way, or the realm.
pub(crate) fn of_stack(id: u32) -> bool {
    matches!(
        id,
        id::CAPTURE_FRAMES | id::ERROR_INIT | id::ITERATED | id::OBJECT_TEXT | id::DEBUG_PRINT | id::CURRENT_REALM | id::SET_REALM | id::UNCAUGHT_REPORT | id::SET_PROTOTYPE
    )
}

pub(crate) fn call(vm: &mut crate::Vm, program: &crate::Program, id: u32, args: &[Val]) -> Result<Val, RunError> {
    let pool = program.pool();
    let heap = &mut vm.heap;
    let arg = |i: usize| args.get(i).copied().unwrap_or(Val::UNDEFINED);
    let num = |heap: &Heap, i: usize| to_number(pool, heap, arg(i));
    match id {
        id::CAPTURE_FRAMES => vm.capture_frames(program, None, arg(0)),
        id::ERROR_INIT => {
            let frames = vm.capture_frames(program, None, arg(1))?;
            vm.heap.install_stack(pool, arg(0), frames)?;
            Ok(Val::UNDEFINED)
        }
        id::FORMAT_FRAMES => vm.heap.format_frames(arg(0)),
        id::FRAME_PARTS => vm.heap.frame_parts(arg(0)),
        id::ITERATED => match vm.iterated(program, arg(0)) {
            Some(text) => vm.heap.alloc_utf8(&text),
            None => Ok(Val::UNDEFINED),
        },
        id::OBJECT_TEXT => {
            let text = vm.object_text(program, arg(0));
            vm.heap.alloc_utf8(&text)
        }
        id::DEBUG_PRINT => {
            println!("DebugPrint: {}", vm.object_text(program, arg(0)));
            Ok(Val::UNDEFINED)
        }
        id::CURRENT_REALM => Ok(vm.current_realm),
        id::SET_REALM => {
            vm.set_realm(arg(0));
            Ok(Val::UNDEFINED)
        }
        id::RENEW_STRUCTURE => heap.renew_structure(arg(0)).map(|()| Val::UNDEFINED),
        id::RANDOM => Ok(Val::num(heap.random())),
        // Of an array of numbers.
        id::MAX | id::MIN | id::HYPOT => match arg(0).unpack() {
            V::Array(index) => Ok(math_of_numbers(id, heap.elements(index)).map_or(Val::UNDEFINED, Val::num)),
            _ => Err(RunError::Fault(Fault::NotArray)),
        },
        id::ATAN2 | id::IMUL | id::POW => Ok(Val::num(math(id, num(heap, 0)?, num(heap, 1)?))),
        id::ABS..=id::TRUNC => Ok(Val::num(math(id, num(heap, 0)?, f64::NAN))),

        id::TO_NUMBER => Ok(Val::num(num(heap, 0)?)),
        id::TO_STRING => {
            // A string is its own: no copy.
            if matches!(arg(0).unpack(), V::Str(_)) {
                return Ok(arg(0));
            }
            let text = heap.to_units(pool, arg(0))?;
            heap.alloc_str(&text)
        }
        id::PARSE_FLOAT => {
            let text = heap.to_units(pool, arg(0))?;
            Ok(Val::num(parse_float(&text)))
        }
        id::PARSE_INT => {
            let text = heap.to_units(pool, arg(0))?;
            let radix = match arg(1).unpack() {
                V::Undefined => 0,
                _ => to_uint32(num(heap, 1)?) as i32,
            };
            Ok(Val::num(parse_int(&text, radix)))
        }
        id::TO_FIXED => {
            let x = num(heap, 0)?;
            let digits = num(heap, 1)?;
            let digits = if digits.is_nan() { 0.0 } else { digits.trunc() };
            if !(0.0..=100.0).contains(&digits) {
                return Err(RunError::Fault(Fault::FixedDigits));
            }
            let text: Vec<u16> = to_fixed(x, digits as usize).encode_utf16().collect();
            heap.alloc_str(&text)
        }
        // `toExponential(x, digits)`: `digits` undefined for as many as `x` needs.
        id::TO_EXPONENTIAL => {
            let x = num(heap, 0)?;
            let digits = match arg(1) {
                digits if digits == Val::UNDEFINED => None,
                _ => Some(num(heap, 1)?),
            };
            if digits.is_some_and(|digits| !(0.0..=100.0).contains(&digits)) {
                return Err(RunError::Fault(Fault::ExponentialDigits));
            }
            let text: Vec<u16> = to_exponential(x, digits.map(|digits| digits as usize)).encode_utf16().collect();
            heap.alloc_str(&text)
        }
        id::TO_PRECISION => {
            let (x, digits) = (num(heap, 0)?, num(heap, 1)?);
            if !(1.0..=100.0).contains(&digits) {
                return Err(RunError::Fault(Fault::PrecisionDigits));
            }
            let text: Vec<u16> = to_precision(x, digits as usize).encode_utf16().collect();
            heap.alloc_str(&text)
        }
        id::NUMBER_TO_STRING => {
            let x = num(heap, 0)?;
            let radix = match arg(1).unpack() {
                V::Undefined => 10.0,
                _ => num(heap, 1)?.trunc(),
            };
            if !(2.0..=36.0).contains(&radix) {
                return Err(RunError::Fault(Fault::Radix));
            }
            let text = if radix == 10.0 {
                let mut out = Vec::new();
                number_units(x, &mut out);
                out
            } else {
                radix_string(x, radix as u32).encode_utf16().collect()
            };
            heap.alloc_str(&text)
        }

        id::FROM_CHAR_CODE => {
            let mut text = Vec::with_capacity(args.len());
            for i in 0..args.len() {
                text.push(to_uint32(num(heap, i)?) as u16);
            }
            heap.alloc_str(&text)
        }
        // The loader makes them an instruction.
        id::UNIT_AT | id::POINT_AT => Ok(Val::UNDEFINED),
        id::CHAR_CODE_AT => {
            let converted;
            let text = match arg(0).unpack() {
                V::Str(s) => crate::value::units(pool, heap, s),
                _ => {
                    converted = heap.to_units(pool, arg(0))?;
                    Units::Two(&converted)
                }
            };
            let i = num(heap, 1)?;
            let i = if i.is_nan() { 0.0 } else { i.trunc() };
            let unit = if i >= 0.0 { text.get(i as usize) } else { None };
            Ok(Val::num(unit.map_or(f64::NAN, f64::from)))
        }
        id::TO_UPPER_CASE | id::TO_LOWER_CASE => change_case(heap, pool, arg(0), id == id::TO_UPPER_CASE),
        id::NORMALIZE => {
            // `form`: 0 NFC, 1 NFD, 2 NFKC, 3 NFKD (the prelude checked it).
            let form = num(heap, 1)? as u32;
            // Every form leaves ASCII as it is, and NFC all below the first combining mark.
            if let V::Str(s) = arg(0).unpack() {
                let below = if form == 0 { 0x300 } else { 0x80 };
                let plain = match crate::value::units(pool, heap, s).view() {
                    View::One(bytes) => form == 0 || bytes.is_ascii(),
                    View::Two(units) => units.iter().all(|&unit| unit < below),
                };
                if plain {
                    return Ok(arg(0));
                }
            }
            let text = heap.to_units(pool, arg(0))?;
            let out = map_text(&text, |run| {
                match form {
                    0 => icu_normalizer::ComposingNormalizerBorrowed::new_nfc().normalize(run),
                    1 => icu_normalizer::DecomposingNormalizerBorrowed::new_nfd().normalize(run),
                    2 => icu_normalizer::ComposingNormalizerBorrowed::new_nfkc().normalize(run),
                    _ => icu_normalizer::DecomposingNormalizerBorrowed::new_nfkd().normalize(run),
                }
                .into_owned()
            });
            heap.alloc_str(&out)
        }
        id::LONE_SURROGATE => {
            let s = string(heap, pool, arg(0))?;
            let from = num(heap, 1)? as usize;
            Ok(Val::num(match crate::value::units(pool, heap, s).view() {
                View::One(_) => -1.0,
                View::Two(text) => lone_surrogate(text, from).map_or(-1.0, |at| at as f64),
            }))
        }
        id::TRIM | id::TRIM_START | id::TRIM_END => {
            let s = string(heap, pool, arg(0))?;
            let text = crate::value::units(pool, heap, s);
            let mut start = 0;
            let mut end = text.len();
            if id != id::TRIM_END {
                while start < end && text.get(start).is_some_and(is_space) {
                    start += 1;
                }
            }
            if id != id::TRIM_START {
                while end > start && text.get(end - 1).is_some_and(is_space) {
                    end -= 1;
                }
            }
            heap.substring(pool, s, start, end)
        }
        // What a template literal is, its values converted (see `template` in vela-front).
        id::CONCAT => heap.concat_all(pool, args),
        id::SPLIT => {
            let s = string(heap, pool, arg(0))?;
            let limit = match arg(2).unpack() {
                V::Undefined => u32::MAX,
                _ => to_uint32(num(heap, 2)?),
            };
            let separator = match arg(1).unpack() {
                V::Undefined => None,
                _ => Some(string(heap, pool, arg(1))?),
            };
            heap.split(pool, s, separator, limit as usize)
        }

        id::IS_ARRAY => Ok(Val::bool(heap.is_array(arg(0))?)),
        id::KEYS => {
            heap.keys_array(pool, arg(0))
        }
        // Reading or assigning a name nothing declares: a `ReferenceError` when it runs.
        id::NOT_DEFINED => {
            let name = String::from_utf16_lossy(&heap.to_units(pool, arg(0))?);
            Err(RunError::Detailed {
                fault: Fault::NotDefined,
                message: format!("{name} is not defined"),
            })
        }
        id::ASSIGN_CONST => {
            Err(RunError::Detailed {
                fault: Fault::AssignConst,
                message: "Assignment to constant variable.".into(),
            })
        }
        // `compilerBug(message)`: where the compiler found that it contradicts itself.
        id::COMPILER_BUG => {
            let message = String::from_utf16_lossy(&heap.to_units(pool, arg(0))?);
            Err(RunError::Detailed { fault: Fault::CompilerBug, message })
        }
        // `classCall(class, how)`: a built-in class callable without `new`; `how` is 1 to
        // run its constructor with no `this`, 2 to construct.
        // Whether `new` may call function `value` (a class, or a constructible function).
        // `getterOf(object, key)`: the getter of an own accessor property, or `undefined`.
        id::GETTER_OF => {
            let atom = heap.key(pool, arg(1))?;
            heap.getter_of(arg(0), atom)
        }
        id::PROMISE_SETUP => heap.promise_setup(pool, arg(0), arg(1), arg(2)).map(|()| Val::UNDEFINED),
        id::PROMISE_INIT => heap.promise_init(arg(0)).map(|()| Val::UNDEFINED),
        id::NEW_PROMISE => heap.new_promise(),
        id::IS_PROMISE => Ok(Val::bool(heap.is_promise(arg(0)))),
        // 0 not a function, 1 function, 2 generator, 3 async, 4 async generator.
        // Bound functions report their target's kind, as V8 does.
        id::FUNCTION_KIND => Ok(Val::num(heap.function_kind(pool, arg(0)))),
        id::FUNCTION_SLOPPY => Ok(Val::bool(heap.function_sloppy(pool, arg(0)))),
        // V8's Promise::State: 0 pending, 1 fulfilled, 2 rejected.
        id::PROMISE_STATE => Ok(Val::num(match heap.settled(arg(0)) {
            None => 0.0,
            Some(Ok(_)) => 1.0,
            Some(Err(_)) => 2.0,
        })),
        id::PROMISE_HANDLED => Ok(Val::bool(heap.promise_handled(arg(0)))),
        id::PROMISE_TRACK => {
            heap.promise_track(arg(0));
            Ok(Val::UNDEFINED)
        }
        id::PROMISE_TRACKED => Ok(Val::bool(heap.promise_tracked(arg(0)))),
        id::PROMISE_TELL => Ok(Val::bool(heap.promise_tell(arg(0)))),
        id::PROMISE_MARK_HANDLED => {
            heap.mark_handled(arg(0));
            Ok(Val::UNDEFINED)
        }
        // What a settled promise holds; `undefined` while it is pending.
        id::PROMISE_RESULT => Ok(match heap.settled(arg(0)) {
            None => Val::UNDEFINED,
            Some(Ok(value) | Err(value)) => value,
        }),
        id::PERFORM_THEN => heap
            .promise_perform_then([arg(0), arg(1), arg(2), arg(3), arg(4), arg(5)])
            .map(|()| Val::UNDEFINED),
        id::PROMISE_FULFILL => {
            heap.promise_fulfill(arg(0), arg(1));
            Ok(Val::UNDEFINED)
        }
        id::PROMISE_REJECT => {
            heap.promise_reject(arg(0), arg(1));
            Ok(Val::UNDEFINED)
        }
        id::PROMISE_RESOLVE_FAST => Ok(Val::bool(heap.promise_resolve(arg(0), arg(1)))),
        id::PROMISE_SETTLE => Ok(Val::bool(heap.promise_settle(arg(0), arg(1), arg(2).truthy()))),
        id::NOTE_HOOKS => {
            heap.note_hooks(arg(0) == Val::bool(true), arg(1) == Val::bool(true));
            Ok(Val::UNDEFINED)
        }
        id::TAKE_SETTLED => Ok(heap.take_settled()),
        id::ENQUEUE_THENABLE => {
            heap.enqueue_thenable(arg(0), arg(1), arg(2));
            Ok(Val::UNDEFINED)
        }
        id::ENQUEUE_CALLBACK => {
            heap.enqueue_callback(arg(0));
            Ok(Val::UNDEFINED)
        }
        id::NEXT_JOB => heap.next_job(arg(0), arg(1).truthy(), arg(2)),
        id::AWAIT_PROMISE => heap.await_promise(arg(0), arg(1), arg(2)).map(|()| Val::UNDEFINED),
        id::TIMER_START => Ok(Val::num(f64::from(heap.timer_start(arg(0), num(heap, 1)?, arg(2).truthy(), num(heap, 3)?)))),
        id::TIMER_CLEAR => {
            heap.timer_clear(num(heap, 0)?);
            Ok(Val::UNDEFINED)
        }
        id::TIMER_REF => {
            heap.timer_ref(num(heap, 0)?, arg(1).truthy());
            Ok(Val::UNDEFINED)
        }
        // How many scheduled timers keep the loop running.
        id::TIMERS_REFED => Ok(Val::num(f64::from(heap.timers_refed()))),
        id::TIMER_DUE => Ok(heap.timer_due(num(heap, 0)?)),
        id::LOOP_NOW => Ok(Val::num(heap.loop_now(arg(0).truthy()))),
        // What the host prints of a throw no listener handled.
        id::UNCAUGHT_REPORT => {
            let report = vm.export(program, arg(0), 0)?;
            vm.heap.note_uncaught_report(crate::report::Report::read(report));
            Ok(Val::UNDEFINED)
        }
        id::NEXT_UNHANDLED => heap.next_unhandled(arg(0)).map(Val::bool),
        id::WITHOUT_PROTOTYPE => heap.without_prototype(arg(0)).map(|()| Val::UNDEFINED),
        id::CLASS_CALL => {
            let how = match arg(1).as_num() {
                Some(2.0) => crate::heap::ClassCall::Construct,
                _ => crate::heap::ClassCall::Constructor,
            };
            heap.set_class_call(arg(0), how);
            Ok(Val::UNDEFINED)
        }
        // `defineProperty(object, key, value, flags)`: a data property with attributes.
        id::DEFINE_PROPERTY => {
            let atom = heap.key(pool, arg(1))?;
            let flags = arg(3).as_num().unwrap_or(0.0) as u8;
            heap.define(pool, arg(0), atom, arg(2), flags)?;
            Ok(arg(0))
        }
        // `defineAccessor(object, key, getter, setter, which, flags)`: `which` says which of
        // the two is given (1 the getter, 2 the setter, 3 both).
        id::DEFINE_ACCESSOR => {
            let atom = heap.key(pool, arg(1))?;
            let which = arg(4).as_num().unwrap_or(3.0) as u8;
            let flags = arg(5).as_num().unwrap_or(0.0) as u8;
            heap.define_accessor(pool, arg(0), atom, arg(2), arg(3), which, flags)?;
            Ok(arg(0))
        }
        id::PROTOTYPE_OF => heap.prototype_of(pool, arg(0)),
        id::CONSTRUCTOR_NAME => heap.constructor_name(pool, arg(0)),
        id::NOTE_CONSTRUCTOR => {
            heap.note_ctor(arg(0), arg(1));
            Ok(Val::UNDEFINED)
        }
        id::NEW_SYMBOL => heap.new_symbol(pool, arg(0)),
        id::HOLEY => Ok(Val::bool(heap.holey(arg(0)))),
        id::SORT_PRESENT => {
            let len = arg(1).as_num().filter(|&n| n >= 0.0 && n <= f64::from(u32::MAX)).map(|n| n as u32);
            match len {
                Some(len) => Ok(heap.sort_present(arg(0), len)?.unwrap_or(Val::UNDEFINED)),
                None => Ok(Val::UNDEFINED),
            }
        }
        id::SORT_HOLES => Ok(Val::num(f64::from(heap.sort_holes(arg(0))))),
        id::NEXT_ITEM => {
            let at = num(heap, 1)? + 1.0;
            let next = match (arg(0).unpack(), array_index(Val::num(at)), arg(2).as_num().filter(|&end| end <= f64::from(u32::MAX))) {
                (V::Array(index), Some(at), Some(end)) if f64::from(at) < end => heap.past_holes(pool, index, at, end as u32, false),
                _ => None,
            };
            Ok(Val::num(next.map_or(at, |next| next as f64)))
        }
        id::SORT_WRITE => {
            let len = arg(2).as_num().filter(|&n| n >= 0.0 && n <= f64::from(u32::MAX)).map(|n| n as u32);
            let holes = arg(3).as_num().filter(|&n| n >= 0.0 && n <= f64::from(u32::MAX)).map(|n| n as u32);
            Ok(Val::bool(match (len, holes) {
                (Some(len), Some(holes)) => heap.sort_write(arg(0), arg(1), len, holes),
                _ => false,
            }))
        }
        id::NEW_PRIVATE_SYMBOL => heap.new_private_symbol(pool, arg(0)),
        // `privateGet(object, name)`: `object.#x`, `name` the private name's symbol.
        id::PRIVATE_GET => heap.private_get(pool, arg(0), arg(1)),
        // `privateSet(object, name, value)`: `object.#x = value`.
        id::PRIVATE_SET => heap.private_set(pool, arg(0), arg(1), arg(2)).map(|()| arg(2)),
        // `privateAdd(object, name, value, method)`: a private field (or, with `method`
        // true, a private method) added to `object`, extensible or not.
        id::PRIVATE_ADD => heap.private_add(pool, arg(0), arg(1), arg(2), arg(3).truthy()).map(|()| Val::UNDEFINED),
        // `privateAddAccessor(object, name, getter, setter)`.
        id::PRIVATE_ADD_ACCESSOR => heap.private_add_accessor(pool, arg(0), arg(1), arg(2), arg(3)).map(|()| Val::UNDEFINED),
        // `privateHas(object, name)`: `#x in object`.
        id::PRIVATE_HAS => heap.private_has(pool, arg(0), arg(1)).map(Val::bool),
        id::SEAL_NAMESPACE => heap.seal_namespace(pool, arg(0), arg(1) != Val::UNDEFINED),
        id::TASK_STATE => Ok(heap.task_state(arg(0))),
        id::SAME_SHAPE => heap.same_shape(arg(0), arg(1)).map(Val::bool),
        id::COLLECT_GARBAGE => {
            heap.request_collection();
            Ok(Val::UNDEFINED)
        }
        id::NEW_GENERATOR => heap.new_generator(pool, arg(0)),
        // Instructions (`Insn::StepNext`, `Insn::StepResult`, `Insn::WalkNext`,
        // `Insn::WalkItem`); by themselves nothing.
        id::STEP_NEXT | id::STEP_RESULT | id::WALK_NEXT | id::WALKED_ITEM => Ok(Val::UNDEFINED),
        // `Insn::IteratorMethod`, likewise.
        id::ITERATOR_METHOD => Ok(Val::UNDEFINED),
        // `lastResult(value)`: `{ value, done: true }`.
        id::LAST_RESULT => heap.new_iterator_result(pool, arg(0), true),
        id::DRAIN_INTO => heap.drain_into(pool, arg(0), arg(1)).map(Val::bool),
        id::NEW_ASYNC_GENERATOR => heap.new_async_generator(arg(0), arg(1)),
        id::ASYNC_GENERATOR_RECORD => Ok(heap.async_generator_record(arg(0))),
        id::TRACE_COMBINATION => Ok(heap.trace_combination(arg(0), arg(1), arg(2), arg(3))),
        id::REGEXP_COMPILE => heap.regexp_compile(pool, arg(0), arg(1)),
        id::REGEXP_EXEC => heap.regexp_exec(pool, arg(0), arg(1), arg(2)),
        id::REGEXP_LITERAL => heap.regexp_literal(pool, arg(0), arg(1), arg(2)),
        id::REGEXP_PLAIN => Ok(Val::bool(heap.regexp_plain(arg(0), arg(1), arg(2)))),
        id::REGEXP_LEGACY => heap.regexp_legacy(pool, arg(0), arg(1)),
        id::REGEXP_LEGACY_SET => {
            heap.regexp_legacy_set(arg(0), arg(1));
            Ok(Val::UNDEFINED)
        }
        id::PROTO_GUARD => heap.proto_guard(arg(0)),
        id::DATE_NOW => Ok(heap.date_now()),
        id::DATE_OFFSET => heap.date_offset(arg(0), arg(1)),
        id::ZONE_INFO => {
            // The prelude, which looks up the zone's names again if this is another.
            heap.zone_renamed &= arg(2) != Val::TRUE;
            heap.zone_info(pool, arg(0), arg(1))
        }
        id::DATE_FORMAT => heap.date_format(pool, arg(0), arg(1), arg(2), [arg(3), arg(4)]),
        id::SEGMENT_ENDS => heap.segment_ends(pool, arg(0), num(heap, 1)? as usize),
        id::COLLATE => heap.collate(pool, arg(0), arg(1), num(heap, 2)? as usize),
        id::NUMBER_FORMAT => {
            use crate::heap::locale::Rounding;
            let rounding = [Rounding::HalfUp, Rounding::HalfEven, Rounding::Down];
            let rounding = rounding.get(arg(7).as_num().unwrap_or(0.0) as usize).copied().unwrap_or(Rounding::HalfUp);
            let digits = arg(8).as_num().unwrap_or(1.0) as usize;
            let places = [num(heap, 1)? as usize, num(heap, 2)? as usize, num(heap, 3)? as usize, digits.clamp(1, 21)];
            heap.number_format(pool, num(heap, 0)?, places, arg(4) == Val::TRUE, rounding, [arg(5), arg(6)])
        }
        id::SET_ZONE => heap.set_zone(pool, arg(0)).map(|()| Val::UNDEFINED),
        id::DATE_PARSE => heap.date_parse(pool, arg(0)),
        id::DATE_ISO => heap.alloc_bytes(crate::heap::date::iso_text(num(heap, 0)?).as_bytes()),
        id::JSON_PARSE => heap.json_parse(pool, arg(0), arg(1)),
        id::JSON_QUOTE => heap.json_quote(pool, arg(0)),
        id::TASK_END => {
            heap.end_task(arg(0));
            Ok(Val::UNDEFINED)
        }
        id::BUFFER_NEW => heap.buffer_new(arg(0), num(heap, 1)?, arg(2) == Val::TRUE).map(|()| arg(0)),
        id::BUFFER_LENGTH => Ok(Val::num(heap.buffer_len(arg(0)).map_or(-1.0, |len| len as f64))),
        id::BUFFER_DETACH => {
            heap.buffer_detach(arg(0));
            Ok(Val::UNDEFINED)
        }
        id::BUFFER_DETACHED => Ok(Val::num(match heap.buffer_detached(arg(0)) {
            Some(true) => 1.0,
            Some(false) => 0.0,
            None => -1.0,
        })),
        id::BUFFER_PIN => {
            heap.buffer_pin(arg(0));
            Ok(Val::UNDEFINED)
        }
        id::BUFFER_MOVES => Ok(Val::num(f64::from(heap.buffer_moves(arg(0)).unwrap_or_default() as u8))),
        id::BUFFER_SHARED => Ok(Val::bool(heap.is_shared_buffer(arg(0)))),
        id::BUFFER_RESIZE => heap.buffer_resize(arg(0), num(heap, 1)?).map(|()| Val::UNDEFINED),
        id::BUFFER_COPY => {
            let [from, to, count] = [num(heap, 1)?, num(heap, 3)?, num(heap, 4)?].map(|n| n as usize);
            heap.buffer_copy(arg(0), from, arg(2), to, count).map(|()| Val::UNDEFINED)
        }
        id::BUFFER_SHARE => heap.buffer_share(arg(0), arg(1)).map(|()| Val::UNDEFINED),
        // `atomicsUpdate(array, how, index, value, other)`: the element before, or undefined
        // when the prelude has to check or convert something first.
        id::ATOMICS_UPDATE => Ok(heap.atomics_update(arg(0), num(heap, 1)?, arg(2), [arg(3), arg(4)])),
        id::ATOMICS_WAIT => {
            let (index, ms) = (num(heap, 1)?, num(heap, 3)?);
            heap.atomics_wait(pool, arg(0), index, arg(2), ms).map(Val::num)
        }
        id::ATOMICS_NOTIFY => Ok(Val::num(heap.atomics_notify(arg(0), num(heap, 1)?, num(heap, 2)?))),
        id::BUFFER_TRANSFER => heap.buffer_transfer(arg(0), arg(1), num(heap, 2)?).map(|()| Val::UNDEFINED),
        id::VIEW_NEW => {
            let kind = num(heap, 1)? as u8;
            let (offset, length) = (num(heap, 3)?, num(heap, 4)?);
            let track = matches!(arg(5).unpack(), V::Bool(true));
            heap.view_make(arg(0), kind, arg(2), offset, length, track).map(|()| arg(0))
        }
        id::VIEW_KIND => Ok(Val::num(heap.view(arg(0)).map_or(-1.0, |view| f64::from(view.kind)))),
        id::VIEW_OUT_OF_BOUNDS => {
            Ok(Val::bool(heap.view(arg(0)).is_some_and(|view| heap.view_out_of_bounds(&view))))
        }
        id::VIEW_BUFFER => Ok(heap.view(arg(0)).map_or(Val::UNDEFINED, |view| view.buffer)),
        id::VIEW_OFFSET => Ok(Val::num(heap.view(arg(0)).map_or(0.0, |view| f64::from(view.offset)))),
        id::VIEW_LENGTH => Ok(Val::num(heap.view(arg(0)).map_or(0.0, |view| f64::from(view.length)))),
        id::VIEW_TRACKS => Ok(Val::bool(heap.view_tracks(arg(0)))),
        id::VIEW_SHOW => {
            heap.view_show(arg(0));
            Ok(Val::UNDEFINED)
        }
        id::VIEW_HAS_BUFFER => Ok(Val::bool(heap.view_has_buffer(arg(0)))),
        // The value is converted for the kind already (`typedArraySetter`).
        id::TYPED_SET => {
            let index = num(heap, 1)?;
            if let Some((_, kind)) = heap.typed_array(arg(0)) {
                let elem = heap.element_of(pool, kind, arg(2))?;
                heap.typed_put(arg(0), index, elem);
            }
            Ok(Val::UNDEFINED)
        }
        // Which element of typed array `arg(0)` key `arg(1)` names: -1 for a number that is none,
        // `undefined` for any other key or target.
        id::TYPED_INDEX => {
            if heap.typed_array(arg(0)).is_none() {
                return Ok(Val::UNDEFINED);
            }
            let atom = heap.key(pool, arg(1))?;
            Ok(heap.typed_index(pool, arg(0), atom).map_or(Val::UNDEFINED, |n| {
                Val::num(if heap.typed_has(arg(0), n) { n } else { -1.0 })
            }))
        }
        id::TYPED_COPY => {
            let [from, to, count] = [num(heap, 1)?, num(heap, 3)?, num(heap, 4)?].map(|n| n as u32);
            heap.typed_copy(arg(0), from, arg(2), to, count).map(|()| Val::UNDEFINED)
        }
        id::TYPED_FILL => {
            let (start, end) = (num(heap, 2)? as u32, num(heap, 3)? as u32);
            heap.typed_fill(pool, arg(0), arg(1), start, end).map(|()| Val::UNDEFINED)
        }
        id::TYPED_SORT => heap.typed_sort(arg(0)).map(|()| arg(0)),
        id::DATA_GET => {
            let (kind, offset) = (num(heap, 1)? as u8, num(heap, 2)?);
            let little = matches!(arg(3).unpack(), V::Bool(true));
            heap.data_view_get(arg(0), kind, offset, little)
        }
        id::DATA_SET => {
            let (kind, offset) = (num(heap, 1)? as u8, num(heap, 2)?);
            let little = matches!(arg(4).unpack(), V::Bool(true));
            heap.data_view_set(pool, arg(0), kind, offset, arg(3), little).map(|()| Val::UNDEFINED)
        }
        // A primitive as a BigInt, or `undefined` where `BigInt()` throws.
        id::BIGINT_FROM => {
            let from_number = matches!(arg(1).unpack(), V::Bool(true));
            Ok(heap.bigint_from(pool, arg(0), from_number).unwrap_or(Val::UNDEFINED))
        }
        id::BIGINT_TO_NUMBER => Ok(Val::num_canonical(heap.bigint_number(arg(0)).unwrap_or(f64::NAN))),
        // `undefined` for anything but a BigInt; the radix is checked first.
        id::BIGINT_TO_STRING => {
            let radix = num(heap, 1)? as u32;
            match heap.bigint_units(arg(0), radix) {
                Some(text) => heap.alloc_str(&text),
                None => Ok(Val::UNDEFINED),
            }
        }
        id::BIGINT_AS_N => {
            let bits = num(heap, 0)? as u64;
            heap.bigint_as_n(bits, arg(1), matches!(arg(2).unpack(), V::Bool(true)))
        }
        id::COLLECTION_NEW => {
            let stride = arg(0).as_num().unwrap_or(1.0) as u32;
            if arg(1).truthy() { heap.weak_collection(stride) } else { heap.collection_new(stride) }
        }
        id::COLLECTION_STORE => Ok(heap.collection_store(pool, arg(0))?.unwrap_or(Val::UNDEFINED)),
        id::WEAK_NEW => heap.weak_new(arg(0)),
        id::WEAK_GET => heap.weak_get(arg(0)),
        id::REGISTRY_NEW => heap.registry_new(arg(0)),
        id::REGISTRY_ADD => heap.registry_add(arg(0), arg(1), arg(2), arg(3)).map(Val::count),
        id::REGISTRY_HAS => {
            let at = num(heap, 1)? as u32;
            heap.registry_has(arg(0), at, arg(2)).map(Val::bool)
        }
        id::REGISTRY_REMOVE => {
            let at = num(heap, 1)? as u32;
            heap.registry_remove(arg(0), at, arg(2)).map(Val::bool)
        }
        id::NEXT_FINALIZED => {
            let (V::Array(slots), Some(call)) = (arg(0).unpack(), heap.next_finalized()) else {
                return Ok(Val::FALSE);
            };
            heap.write_slots(slots, &call).map(|()| Val::TRUE)
        }
        id::COLLECTION_GET => heap.collection_get(pool, arg(0), arg(1)),
        id::COLLECTION_HAS => heap.collection_has(pool, arg(0), arg(1)).map(Val::bool),
        id::COLLECTION_SET => heap.collection_set(pool, arg(0), arg(1), arg(2)).map(|()| arg(0)),
        id::COLLECTION_DELETE => heap.collection_delete(pool, arg(0), arg(1)).map(Val::bool),
        id::COLLECTION_CLEAR => heap.collection_clear(arg(0)).map(|()| Val::UNDEFINED),
        id::COLLECTION_SIZE => heap.collection_size(arg(0)).map(|n| Val::num(f64::from(n))),
        id::COLLECTION_NEXT => heap.collection_next(arg(0), arg(1)).map(Val::num),
        id::COLLECTION_PIN => heap.collection_pin(arg(0), arg(1)).map(|()| Val::UNDEFINED),
        id::SPLICE_ELEMENTS => {
            let (start, count) = (num(heap, 1)? as usize, num(heap, 2)? as usize);
            let items = match arg(3).unpack() {
                V::Array(list) => heap.elements(list).to_vec(),
                _ => Vec::new(),
            };
            heap.splice_elements(arg(0), start, count, &items).map(Val::bool)
        }
        id::PUSH_HOLE => heap.push_hole(arg(0)).map(|()| arg(0)),
        id::SYMBOL_DESCRIPTION => Ok(heap.symbol_description(arg(0))),
        id::OWN_SYMBOLS => {
            let symbols = heap.own_symbols(pool, arg(0))?;
            heap.new_array(symbols.into_iter())
        }
        // `setIntrinsic(index, value)`: a prototype the prelude registers early.
        id::SET_INTRINSIC => {
            heap.set_intrinsic(pool, arg(0).as_num().unwrap_or(-1.0) as usize, arg(1))?;
            Ok(Val::UNDEFINED)
        }
        // `getIntrinsic(index)`: a value the prelude or Node registered.
        id::GET_INTRINSIC => {
            Ok(heap.intrinsic(arg(0).as_num().unwrap_or(-1.0) as usize))
        }
        // `setDirect(which, f)`: a function the VM can do itself (see heap/direct.rs).
        id::SET_DIRECT => {
            heap.set_direct(arg(0).as_num().unwrap_or(-1.0) as usize, arg(1));
            Ok(Val::UNDEFINED)
        }
        id::SET_PROTOTYPE => {
            heap.set_prototype(pool, arg(0), arg(1))?;
            vm.sync_class_parent(program, arg(0), arg(1));
            Ok(arg(0))
        }
        // `{ __proto__: value }`: a value that can be no prototype changes nothing.
        id::LITERAL_PROTOTYPE => match heap.set_prototype(pool, arg(0), arg(1)) {
            Ok(()) | Err(RunError::Fault(Fault::BadPrototype)) => Ok(Val::UNDEFINED),
            Err(error) => Err(error),
        },
        // `Object.create(proto)`: `proto` an object or `null`.
        id::CREATE_OBJECT => {
            let proto = heap.prototype_object(pool, arg(0))?;
            match proto.unpack() {
                V::Object(_) | V::Null => heap.new_object_proto(proto),
                _ => Err(RunError::Fault(Fault::BadPrototype)),
            }
        }
        // `classParent(class, parent)`: the class inherits `parent`'s static members, or
        // `Function.prototype`'s when `parent` is undefined.
        id::CLASS_PARENT => {
            // `extends null`: statics from `Function.prototype`, as a base class's.
            let parent = if arg(1) == Val::NULL { Val::UNDEFINED } else { arg(1) };
            heap.set_class_parent(pool, arg(0), parent)?;
            Ok(arg(0))
        }
        // `classHeritage(parent)`: what a class `extends`, checked: the prototype its
        // instances' prototype inherits from (an object, or `null` for `extends null`).
        id::CLASS_HERITAGE => heap.class_heritage(pool, arg(0)),
        // `plainSpecies(value)`: whether ArraySpeciesCreate makes a plain array for
        // `value` and runs nothing: not an array, or one whose constructor is `Array`.
        id::PLAIN_SPECIES => Ok(Val::bool(match arg(0).unpack() {
            V::Array(_) => heap.plain_array_species(arg(0)),
            _ => !heap.is_array(arg(0))?,
        })),
        // `arrayItself(value)`: whether `value` is an array, and not a proxy for one.
        id::ARRAY_ITSELF => Ok(Val::bool(arg(0).is_array())),
        // `arrayIterates(value)`: whether `value` is an array, which iterating reads by index:
        // the program's check. `arrayItself` is the library's (see `array_check` in vela-front).
        id::ARRAY_ITERATES => Ok(Val::bool(!heap.reads_past_its_end(arg(0)) && heap.iterates_plainly(pool, arg(0))?)),
        // `readsByIndex(value)`: that, or whether `value` is a string whose characters are its
        // units: what a program's `for...of` asks.
        id::READS_BY_INDEX if arg(0).is_array() => {
            Ok(Val::bool(!heap.reads_past_its_end(arg(0)) && heap.iterates_plainly(pool, arg(0))?))
        }
        id::READS_BY_INDEX => Ok(Val::bool(heap.text_reads_by_index(pool, arg(0))? || heap.typed_reads_by_index(pool, arg(0))?)),
        // `arraySpreads(value)`: a spread may copy this array by index.
        id::ARRAY_SPREADS => Ok(Val::bool(heap.spreads_plainly(pool, arg(0))?)),
        // `walkedStore(value)`: the store of a `Set` or `Map` whose iterator is the prelude's, or `undefined`.
        id::WALKED_STORE => Ok(heap.walked_store(pool, arg(0))?.unwrap_or(Val::UNDEFINED)),
        id::WALKED_PAIR => heap.walked_pair(arg(0)),
        // `changedIteration(store)`: 0 while the shapes `walkedStore` checked are unchanged, so no
        // `return` was added; else the store's stride.
        id::CHANGED_ITERATION => heap.changed_iteration(arg(0)).map(Val::count),
        // `propertyKey(value)`: `value`, or the key an object converts to.
        id::PROPERTY_KEY if arg(0).converts() => Err(heap.convert_key(arg(0), false)),
        id::PROPERTY_KEY => Ok(arg(0)),
        // `appendElement(array, value)`: defines the next element, whatever the prototypes have.
        id::APPEND_ELEMENT => heap.append_elements(arg(0), &[arg(1)]).map(|()| Val::UNDEFINED),
        // `plainIterable(value, count)`: a fresh array of what the built-in iterator gives, or `undefined`.
        id::PLAIN_ITERABLE => Ok(heap.plain_iterable(pool, arg(0), arg(1))?.unwrap_or(Val::UNDEFINED)),
        // `arrayDirect(value)`: whether the VM's own array methods may run on `value`: an
        // array, while no prototype has indices whose accessors they would pass over.
        id::ARRAY_DIRECT => Ok(Val::bool(heap.array_is_direct(arg(0)))),
        id::ARRAY_SETUP => heap.array_setup(pool, arg(0), arg(1), arg(2)).map(|()| Val::UNDEFINED),
        // `newTarget(this)`: `new.target` (see `Heap::new_target`).
        id::NEW_TARGET => Ok(heap.new_target(arg(0))),
        // `isConstructor(f)`: whether `new f()` may run (a class, an ordinary function;
        // not an arrow, a method or a non-function).
        id::IS_CONSTRUCTOR => Ok(Val::bool(match arg(0).unpack() {
            V::Fn(_) | V::Closure(_) => heap.constructible(pool, arg(0)),
            V::Object(_) => heap.constructor(arg(0)).is_some(),
            _ => false,
        })),
        // `newBound(parts)`: the bound function of `[target, thisArg, name, length, ...bound]`.
        id::NEW_BOUND => heap.new_bound(pool, arg(0)),
        id::BOUND_PARTS => Ok(heap.bound_parts(arg(0)).map_or(Val::UNDEFINED, Val::array)),
        // `ordinaryHasInstance(class, value)`: `Function.prototype[Symbol.hasInstance]`.
        id::ORDINARY_HAS_INSTANCE => heap.ordinary_has_instance(pool, arg(1), arg(0)).map(Val::bool),
        // `armNewTarget(this, target)`: before `super(...)`, the parent's `new.target`.
        id::ARM_NEW_TARGET => {
            if arg(1) != Val::UNDEFINED {
                heap.constructing = Some((arg(0), arg(1)));
                heap.construct_call = true;
            }
            Ok(Val::UNDEFINED)
        }
        // `functionSource(f)`: `f`'s source text (`Function.prototype.toString`), `null`
        // for a built-in, `undefined` when `f` is not a function.
        id::FUNCTION_SOURCE => match heap.function_source(pool, arg(0)) {
            Some(Some(text)) => heap.alloc_str(&text),
            Some(None) => Ok(Val::NULL),
            None => Ok(Val::UNDEFINED),
        },
        // `arrayBuiltin(array, name, args)`: the VM's own method `name` of an array (`push`,
        // `slice`, ...), what `Array.prototype`'s methods of that name run.
        id::ARRAY_BUILTIN => {
            let atom = heap.key(pool, arg(1))?;
            let values: Vec<Val> = match arg(2).unpack() {
                V::Array(list) => heap.elements(list).iter().map(|value| value.unhole()).collect(),
                _ => Vec::new(),
            };
            Ok(heap.call_builtin_direct(pool, arg(0), atom, &values)?.unwrap_or(Val::UNDEFINED))
        }
        id::ELEMENTS_AFTER => Ok(heap.call_builtin_direct(pool, arg(0), SLICE, &[arg(1)])?.unwrap_or(Val::UNDEFINED)),
        // `derivedReturn(value)`: what a derived constructor's `return value` may give: an
        // object, or `undefined` for its `this`.
        id::DERIVED_RETURN => match arg(0).unpack() {
            V::Object(_) | V::Array(_) | V::Fn(_) | V::Closure(_) | V::Undefined => Ok(arg(0)),
            _ => Err(RunError::Fault(Fault::DerivedReturn)),
        },
        // `destructured(value)`: checks what an object pattern takes apart, when it reads no
        // property first.
        id::DESTRUCTURED => match arg(0).unpack() {
            V::Undefined | V::Null => Err(RunError::Fault(Fault::NotDestructured)),
            _ => Ok(Val::UNDEFINED),
        },
        // `superGet(home, key, this)`: `super[key]`, read on `home`, a getter run on `this`.
        id::SUPER_GET => {
            let atom = heap.key(pool, arg(1))?;
            heap.get_on(pool, arg(0), atom, arg(2))
        }
        // `superGetNamed(home, key, this)`: `super.key` of a method with the home object
        // `home`. The key converts to nothing else, so the prototype is read here.
        id::SUPER_GET_NAMED => {
            let prototype = heap.prototype_of(pool, arg(0))?;
            let atom = heap.key(pool, arg(1))?;
            heap.get_on(pool, prototype, atom, arg(2))
        }
        // `accessorPair(object, key)`: `[getter, setter]` of an own accessor, or undefined.
        id::ACCESSOR_PAIR => {
            let atom = heap.key(pool, arg(1))?;
            heap.accessor_pair(pool, arg(0), atom)
        }
        // `ownSnapshot(object)`: its own properties as they are now, in `Reflect.ownKeys`
        // order, as one flat array of (key, flags, value) triples; an accessor's value is
        // its [getter, setter] pair. What `getOwnPropertyDescriptor` on each key would
        // give, without making the descriptor objects.
        id::MAKE_PROXY => heap.new_proxy(pool, arg(0), arg(1), None),
        id::REVOKE_PROXY => {
            heap.revoke_proxy(arg(0))?;
            Ok(Val::UNDEFINED)
        }
        id::SETTLE_PROXY => {
            heap.settle_proxy(arg(0))?;
            Ok(Val::UNDEFINED)
        }
        id::PROXY_RECORD => match heap.proxy_record(arg(0)) {
            None => Ok(Val::UNDEFINED),
            Some((target, handler)) => heap.new_array([target, handler].into_iter()),
        },
        id::OWN_SNAPSHOT => {
            let target = arg(0);
            let mut keys = heap.own_names(pool, target, Names::All)?;
            keys.extend(heap.own_symbols(pool, target)?);
            let mut out = Vec::with_capacity(keys.len() * 3);
            for key in keys {
                let atom = heap.key(pool, key)?;
                let Some(flags) = heap.own_flags(pool, target, atom)? else { continue };
                let value = if flags & 8 != 0 {
                    heap.accessor_pair(pool, target, atom)?
                } else {
                    heap.get_index(pool, target, key)?
                };
                out.extend([key, Val::num(f64::from(flags)), value]);
            }
            heap.new_array(out.into_iter())
        }
        // `propertyFlags(object, key)`: an own property's attributes, or -1 without one.
        id::PROPERTY_FLAGS => {
            let atom = heap.key(pool, arg(1))?;
            let flags = heap.own_flags(pool, arg(0), atom)?;
            Ok(Val::num(flags.map_or(-1.0, f64::from)))
        }
        // `Object.getOwnPropertyNames`; with `true`, without the array indexes.
        id::OWN_NAMES => {
            let which = if arg(1) == Val::TRUE { Names::NotIndexes } else { Names::All };
            let names = heap.own_names(pool, arg(0), which)?;
            heap.new_array(names.into_iter())
        }
        // `restrict(object, level)`: preventExtensions (1), seal (2) or freeze (3).
        id::RESTRICT => {
            let level = arg(1).as_num().unwrap_or(3.0) as u8;
            heap.restrict(pool, arg(0), level)?;
            Ok(arg(0))
        }
        // `restricted(object, level)`: !isExtensible (1), isSealed (2), isFrozen (3).
        id::RESTRICTED => {
            let level = arg(1).as_num().unwrap_or(3.0) as u8;
            Ok(Val::bool(heap.restricted(pool, arg(0), level)?))
        }
        id::DELETE_PROPERTY => {
            match heap.delete(pool, arg(0), arg(1)) {
                Ok(()) => Ok(Val::bool(true)),
                Err(RunError::Fault(Fault::Undeletable)) => Ok(Val::bool(false)),
                Err(error) => Err(error),
            }
        }
        id::DELETE_PLAIN => {
            let (target, key) = (arg(0), arg(1));
            if matches!((target.unpack(), key.unpack()), (V::Object(_), V::Str(_))) && heap.proxy_id(target).is_none() {
                match heap.delete(pool, target, key) {
                    Ok(()) => Ok(Val::TRUE),
                    Err(RunError::Fault(Fault::Undeletable)) => Ok(Val::FALSE),
                    Err(error) => Err(error),
                }
            } else {
                Ok(Val::FALSE)
            }
        }
        // `for...in`: own and inherited enumerable keys; nothing for `null` and `undefined`.
        id::FOR_IN_KEYS => heap.for_in_keys_array(pool, arg(0)),
        // `forInStill(object, key, deletions)`: whether the loop still visits `key`.
        id::FOR_IN_STILL => Ok(Val::bool(heap.for_in_still(pool, arg(0), arg(1), num(heap, 2)?)?)),
        id::DELETIONS => Ok(Val::num(heap.deletions as f64)),
        // `argumentsObject(made, values)`: `made`, the one for no arguments, with `values`.
        id::ARGUMENTS_OBJECT => heap.arguments_object(pool, arg(0), arg(1)),
        // `wrapString(object, text)`: the characters and length of a new `String` object.
        id::WRAP_STRING => heap.wrap_string(pool, arg(0), arg(1)).map(|()| Val::UNDEFINED),
        id::SERIALIZE => heap.serialize(pool, num(heap, 0)? as u32, arg(1), arg(2), arg(3)),
        id::DESERIALIZE => heap.deserialize(pool, num(heap, 0)? as u32, arg(1), arg(2), arg(3)),
        id::STRUCTURED_CLONE_PLAIN => heap.structured_clone_plain(pool, arg(0), arg(1)),
        _ => Err(RunError::Fault(Fault::UnknownNativeId)),
    }
}

/// ToString of `value`, as a string of the heap or the pool.
fn string(heap: &mut Heap, pool: Pool<'_>, value: Val) -> Result<S, RunError> {
    if let V::Str(s) = value.unpack() {
        return Ok(s);
    }
    let text = heap.to_units(pool, value)?;
    match heap.alloc_str(&text)?.unpack() {
        V::Str(s) => Ok(s),
        _ => unreachable!("`alloc_str` makes a string"),
    }
}

/// ToUint32.
pub(crate) fn to_uint32(n: f64) -> u32 {
    if !n.is_finite() {
        return 0;
    }
    n.trunc().rem_euclid(4_294_967_296.0) as u32
}

/// JavaScript's white space and line terminators, as `trim` removes them.
fn is_space(unit: u16) -> bool {
    matches!(
        unit,
        0x09 | 0x0a | 0x0b | 0x0c | 0x0d | 0x20 | 0xa0 | 0x1680 | 0x2000..=0x200a
            | 0x2028 | 0x2029 | 0x202f | 0x205f | 0x3000 | 0xfeff
    )
}

/// Where the first surrogate at or after `from` is that is no half of a pair.
fn lone_surrogate(text: &[u16], from: usize) -> Option<usize> {
    let surrogate = |unit: u16| unit & 0xf800 == 0xd800;
    let mut at = from;
    while at < text.len() {
        // Most text has none: a block at a time, without a branch per unit.
        let block = &text[at..text.len().min(at + 64)];
        if !block.iter().fold(false, |any, &unit| any | surrogate(unit)) {
            at += block.len();
            continue;
        }
        at += block.iter().position(|&unit| surrogate(unit))?;
        let leads = text[at] < 0xdc00;
        if !leads || text.get(at + 1).is_none_or(|next| next & 0xfc00 != 0xdc00) {
            return Some(at);
        }
        at += 2;
    }
    None
}

/// `text` with `change` applied to the runs between lone surrogates, which stay as they
/// are, as V8 leaves them.
fn map_text(text: &[u16], change: impl Fn(&str) -> String) -> Vec<u16> {
    let mut out = Vec::with_capacity(text.len());
    let mut run = String::new();
    for unit in char::decode_utf16(text.iter().copied()) {
        match unit {
            Ok(c) => run.push(c),
            Err(lone) => {
                out.extend(change(&run).encode_utf16());
                out.push(lone.unpaired_surrogate());
                run.clear();
            }
        }
    }
    out.extend(change(&run).encode_utf16());
    out
}

/// `text` after white space and a sign: whether that was `-`, and where the rest starts.
fn signed<T: Copy + Into<u16>>(text: &[T]) -> (bool, usize) {
    let mut at = text.iter().take_while(|&&unit| is_space(unit.into())).count();
    let sign = text.get(at).map(|&unit| unit.into());
    if matches!(sign, Some(0x2b | 0x2d)) {
        at += 1;
    }
    (sign == Some(0x2d), at)
}

/// `parseFloat`: the longest prefix, after white space, that reads as a decimal number.
pub(crate) fn parse_float<T: Copy + Into<u16>>(text: &[T]) -> f64 {
    let (negative, at) = signed(text);
    let text = &text[at..];
    // What a number is written with is ASCII: anything else ends it.
    let byte = |i: usize| text.get(i).and_then(|&unit| u8::try_from(unit.into()).ok()).unwrap_or(0);
    let signed = |value: f64| if negative { -value } else { value };
    if b"Infinity".iter().enumerate().all(|(i, &expected)| byte(i) == expected) {
        return signed(f64::INFINITY);
    }
    let digits = |from: usize| (from..).take_while(|&i| byte(i).is_ascii_digit()).count();
    let whole = digits(0);
    let mut end = whole;
    if byte(end) == b'.' {
        let fraction = digits(end + 1);
        if whole + fraction > 0 {
            end += 1 + fraction;
        }
    }
    if end == 0 {
        return f64::NAN;
    }
    if matches!(byte(end), b'e' | b'E') {
        let sign = usize::from(matches!(byte(end + 1), b'+' | b'-'));
        let exponent = digits(end + 1 + sign);
        if exponent > 0 {
            end += 1 + sign + exponent;
        }
    }
    signed(decimal((0..end).map(byte), end))
}

/// The number that `len` bytes of decimal text say, rounded once.
fn decimal(text: impl Iterator<Item = u8>, len: usize) -> f64 {
    let mut short = [0; 32];
    let long: Vec<u8>;
    let bytes = match short.get_mut(..len) {
        Some(short) => {
            short.iter_mut().zip(text).for_each(|(to, byte)| *to = byte);
            &*short
        }
        None => {
            long = text.collect();
            &long[..]
        }
    };
    std::str::from_utf8(bytes).ok().and_then(|text| text.parse().ok()).unwrap_or(f64::NAN)
}

/// `parseInt`: digits in `radix` (0: 10, or 16 after `0x`) after white space and a sign.
/// Beyond 2^53 it rounds as V8 does: once for 10 and the powers of 2, and once for every
/// few digits otherwise.
pub(crate) fn parse_int<T: Copy + Into<u16>>(text: &[T], mut radix: i32) -> f64 {
    let (negative, at) = signed(text);
    let mut text = &text[at..];
    let hex = matches!(text, [zero, x, ..] if (*zero).into() == 0x30 && matches!((*x).into(), 0x58 | 0x78));
    if hex && matches!(radix, 0 | 16) {
        (text, radix) = (&text[2..], 16);
    } else if radix == 0 {
        radix = 10;
    }
    if !(2..=36).contains(&radix) {
        return f64::NAN;
    }
    let radix = radix as u32;
    let digit = |unit: &T| char::from_u32(u32::from((*unit).into())).and_then(|c| c.to_digit(radix));
    let signed = |value: f64| if negative { -value } else { value };
    let mut value = 0u64;
    let mut len = 0;
    while let Some(next) = text.get(len).and_then(digit) {
        value = value * u64::from(radix) + u64::from(next);
        len += 1;
        if value >= 1 << 53 {
            let len = len + text[len..].iter().take_while(|unit| digit(unit).is_some()).count();
            return signed(large_int(text[..len].iter().filter_map(digit), len, radix));
        }
    }
    if len == 0 { f64::NAN } else { signed(value as f64) }
}

/// The number that `len` digits say, one of 2^53 or more.
fn large_int(digits: impl Iterator<Item = u32>, len: usize, radix: u32) -> f64 {
    if radix == 10 {
        return decimal(digits.map(|digit| b'0' + digit as u8), len);
    }
    if radix.is_power_of_two() {
        // More bits than a number holds, the last one set when anything follows them.
        let bits = radix.trailing_zeros();
        let (mut value, mut exponent) = (0u64, 0i32);
        for digit in digits {
            if value < 1 << 58 {
                value = value << bits | u64::from(digit);
            } else {
                exponent = exponent.saturating_add(bits as i32);
                value |= u64::from(digit != 0);
            }
        }
        return value as f64 * 2f64.powi(exponent);
    }
    // V8's compiler makes this one instruction where the processor has it.
    let join = |value: f64, multiplier: u32, part: u32| {
        let (multiplier, part) = (f64::from(multiplier), f64::from(part));
        if cfg!(target_arch = "aarch64") { value.mul_add(multiplier, part) } else { value * multiplier + part }
    };
    let mut digits = digits.skip_while(|&digit| digit == 0);
    let mut value = 0.0;
    loop {
        let (mut part, mut multiplier) = (0u32, 1u32);
        while multiplier * radix <= u32::MAX / 36 {
            let Some(digit) = digits.next() else {
                return join(value, multiplier, part);
            };
            part = part * radix + digit;
            multiplier *= radix;
        }
        value = join(value, multiplier, part);
    }
}

/// The first `count` of decimal `digits`, rounded half up by the rest; one more digit,
/// a leading 1, when that carries all the way.
fn round_digits(mut digits: Vec<u8>, count: usize) -> Vec<u8> {
    let up = digits.get(count).is_some_and(|&d| d >= b'5');
    digits.truncate(count);
    if up {
        match digits.iter().rposition(|&d| d != b'9') {
            Some(last) => {
                digits[last] += 1;
                digits[last + 1..].fill(b'0');
            }
            None => {
                digits.fill(b'0');
                digits.insert(0, b'1');
            }
        }
    }
    digits
}

/// `x`'s first `count` significant digits (with `None`, the fewest that read back as
/// `x`) and the exponent of the first. `x` is finite and not negative.
fn significant_digits(x: f64, count: Option<usize>) -> (Vec<u8>, i32) {
    // Rust prints the exact decimal value, as in `to_fixed`.
    let text = match count {
        Some(count) => format!("{x:.*e}", count + 60),
        None => format!("{x:e}"),
    };
    let (digits, exponent) = text.split_once('e').unwrap_or((&text, "0"));
    let digits: Vec<u8> = digits.bytes().filter(|&d| d != b'.').collect();
    let exponent = exponent.parse().unwrap_or(0);
    let Some(count) = count else {
        return (digits, exponent);
    };
    let mut digits = round_digits(digits, count);
    if digits.len() > count {
        digits.pop();
        return (digits, exponent + 1);
    }
    (digits, exponent)
}

/// `digits` with a point after the first `whole`, when any follow.
fn push_decimal(out: &mut String, digits: &[u8], whole: usize) {
    for (i, &digit) in digits.iter().enumerate() {
        if i == whole {
            out.push('.');
        }
        out.push(char::from(digit));
    }
}

/// `x.toExponential(digits)`, `x` finite.
fn to_exponential(x: f64, digits: Option<usize>) -> String {
    let (digits, exponent) = significant_digits(x.abs(), digits.map(|digits| digits + 1));
    let mut out = String::from(if x < 0.0 { "-" } else { "" });
    push_decimal(&mut out, &digits, 1);
    out + &format!("e{exponent:+}")
}

/// `x.toPrecision(precision)`, `x` finite.
fn to_precision(x: f64, precision: usize) -> String {
    let (digits, exponent) = significant_digits(x.abs(), Some(precision));
    if exponent < -6 || exponent >= precision as i32 {
        return to_exponential(x, Some(precision - 1));
    }
    let mut out = String::from(if x < 0.0 { "-" } else { "" });
    if exponent < 0 {
        out.push_str("0.");
        out.extend(std::iter::repeat_n('0', (-exponent - 1) as usize));
        push_decimal(&mut out, &digits, digits.len());
    } else {
        push_decimal(&mut out, &digits, exponent as usize + 1);
    }
    out
}

/// `x.toFixed(digits)`: halves round away from zero, as the exact value decides.
pub(crate) fn to_fixed(x: f64, digits: usize) -> String {
    if !x.is_finite() || x.abs() >= 1e21 {
        let mut out = Vec::new();
        number_units(x, &mut out);
        return String::from_utf16_lossy(&out);
    }
    let kept = match scaled(x.abs(), digits) {
        Some(scaled) => format!("{scaled:0width$}", width = digits + 1).into_bytes(),
        None => {
            // Rust prints the exact decimal value; round it here, half up in magnitude.
            let exact = format!("{:.*}", digits + 60, x.abs());
            let (whole, fraction) = exact.split_once('.').unwrap_or((&exact, ""));
            round_digits(whole.bytes().chain(fraction.bytes()).collect(), whole.len() + digits)
        }
    };
    let split = kept.len() - digits;
    let mut out = String::with_capacity(kept.len() + 2);
    if x < 0.0 {
        out.push('-');
    }
    out.push_str(std::str::from_utf8(&kept[..split]).unwrap_or("0"));
    if digits > 0 {
        out.push('.');
        out.push_str(std::str::from_utf8(&kept[split..]).unwrap_or(""));
    }
    out
}

/// `x` (0 up to 1e21) times 10^`digits`, a half rounded up: exact while it fits.
fn scaled(x: f64, digits: usize) -> Option<u128> {
    if digits > 17 {
        return None;
    }
    let (bits, implicit) = (x.to_bits(), 1u64 << 52);
    let (exponent, fraction) = ((bits >> 52) as i32, bits & (implicit - 1));
    let (mantissa, exponent) = if exponent == 0 { (fraction, -1074) } else { (fraction | implicit, exponent - 1075) };
    let value = u128::from(mantissa) * 10u128.pow(digits as u32);
    if exponent >= 0 {
        // x < 2^70 and 10^17 < 2^57.
        return Some(value << exponent);
    }
    let down = exponent.unsigned_abs();
    // value < 2^110: shifted by more, it is less than a half.
    Some(if down > 111 { 0 } else { (value + (1 << (down - 1))) >> down })
}

/// `x.toString(radix)` for a radix other than 10, as V8 writes it: the fewest fraction
/// digits that tell `x` from the numbers next to it, and in a large integer part a
/// zero for each digit `x` does not hold.
pub(crate) fn radix_string(x: f64, radix: u32) -> String {
    if x.is_nan() {
        return "NaN".into();
    }
    if x.is_infinite() {
        return if x < 0.0 { "-Infinity" } else { "Infinity" }.into();
    }
    let digit = |d: u32| char::from_digit(d, radix).map_or(b'0', |c| c as u8);
    let base = f64::from(radix);
    let value = x.abs();
    let mut whole = value.trunc();
    if whole == value && value < 9_007_199_254_740_992.0 {
        let (mut left, mut out) = (value as u64, [0; 54]);
        let mut at = out.len();
        loop {
            at -= 1;
            out[at] = b"0123456789abcdefghijklmnopqrstuvwxyz"[(left % u64::from(radix)) as usize];
            left /= u64::from(radix);
            if left == 0 {
                break;
            }
        }
        if x < 0.0 {
            at -= 1;
            out[at] = b'-';
        }
        return String::from_utf8_lossy(&out[at..]).into_owned();
    }
    let mut fraction = value - whole;
    let mut after: Vec<u32> = Vec::new();
    // Half the distance to the next number: what is smaller does not count.
    let mut delta = (0.5 * (value.next_up() - value)).max(f64::from_bits(1));
    if fraction >= delta {
        loop {
            fraction *= base;
            delta *= base;
            let next = fraction as u32;
            after.push(next);
            fraction -= f64::from(next);
            if (fraction > 0.5 || fraction == 0.5 && next & 1 == 1) && fraction + delta > 1.0 {
                // Rounded up, carrying as far as it goes.
                while after.last() == Some(&(radix - 1)) {
                    after.pop();
                }
                match after.last_mut() {
                    Some(last) => *last += 1,
                    None => whole += 1.0,
                }
                break;
            }
            if fraction < delta {
                break;
            }
        }
    }
    let mut out = Vec::new();
    while whole / base >= 9_007_199_254_740_992.0 {
        whole /= base;
        out.push(b'0');
    }
    loop {
        let rest = whole % base;
        out.push(digit(rest as u32));
        whole = (whole - rest) / base;
        if whole <= 0.0 {
            break;
        }
    }
    if x < 0.0 {
        out.push(b'-');
    }
    out.reverse();
    if !after.is_empty() {
        out.push(b'.');
        out.extend(after.into_iter().map(digit));
    }
    String::from_utf8(out).unwrap_or_default()
}
