//! What can go wrong in the VM, by name. Code compares faults, never their messages, and
//! each says once whether JavaScript may catch it and as what.

use crate::heap::ErrorKind;

macro_rules! faults {
    ($(#[doc = $doc:literal] $kind:expr => { $($name:ident = $message:literal,)* })*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Fault {
            $($(#[doc = $message] $name,)*)*
        }

        impl Fault {
            pub const fn message(self) -> &'static str {
                match self {
                    $($(Fault::$name => $message,)*)*
                }
            }

            /// The class of the error a `catch` sees; `None` ends the run.
            pub(crate) const fn kind(self) -> Option<ErrorKind> {
                match self {
                    $($(Fault::$name => $kind,)*)*
                }
            }
        }
    };
}

faults! {
    /// A `TypeError` a `catch` sees.
    Some(ErrorKind::TypeError) => {
        ReadOnly = "Cannot assign to read only property",
        NotExtensible = "Cannot add property, object is not extensible",
        Undeletable = "Cannot delete property",
        NotConfigurable = "Cannot redefine property",
        ReadNullish = "Cannot read properties of undefined or null",
        SetNullish = "Cannot set properties of undefined or null",
        NullishToObject = "Cannot convert undefined or null to object",
        NotFunction = "value is not a function",
        NotConstructor = "value is not a constructor",
        NotArray = "value is not an array",
        NotIterable = "value is not iterable",
        StepNotObject = "Iterator result is not an object",
        NeedsNew = "Class constructor cannot be invoked without 'new'",
        SymbolToString = "Cannot convert a Symbol value to a string",
        SymbolToNumber = "Cannot convert a Symbol value to a number",
        ObjectToPrimitive = "Cannot convert object to primitive value",
        GetterOnly = "cannot set a property that has only a getter",
        SetOnPrimitive = "cannot create a property on a primitive",
        PrivateMember = "private member",
        AssignConst = "Assignment to constant variable.",
        InNeedsObject = "Cannot use 'in' operator to search for a key in a primitive",
        InstanceofNotCallable = "Right-hand side of 'instanceof' is not callable",
        InstanceofNoPrototype = "Function has non-object prototype in instanceof check",
        BadPrototype = "Object prototype may only be an Object or null",
        CyclicPrototype = "Cyclic __proto__ value",
        FixedPrototype = "setting the prototype of this value is unsupported",
        DefineOnPrimitive = "defineProperty needs an object",
        NoArrayMethod = "unsupported array method",
        NoStringMethod = "unsupported string method",
        SpreadGetter = "spreading an object with an own getter is unsupported",
        SpreadProxy = "spreading a Proxy is unsupported",
        ProxyNeedsObjects = "Cannot create proxy with a non-object as target or handler",
        DerivedReturn = "Derived constructors may only return object or undefined",
        NotDestructured = "Cannot destructure undefined or null",
        ProxyRevoked = "Cannot perform operation on a proxy that has been revoked",
        ProxyRevokedKeys = "Cannot perform 'ownKeys' on a proxy that has been revoked",
        Incompatible = "method called on an incompatible receiver",
        BigIntMix = "Cannot mix BigInt and other types, use explicit conversions",
        BigIntToNumber = "Cannot convert a BigInt value to a number",
        BigIntUnsignedShift = "BigInts have no unsigned right shift, use >> instead",
        ToBigInt = "Cannot convert to a BigInt",
        ReduceEmpty = "Reduce of a done iterator with no initial value",
    }
    /// A `RangeError` a `catch` sees.
    Some(ErrorKind::RangeError) => {
        ArrayLength = "Invalid array length",
        ArrayTooLong = "array too long",
        StringTooLong = "Invalid string length",
        FixedDigits = "toFixed() digits argument must be between 0 and 100",
        ExponentialDigits = "toExponential() argument must be between 0 and 100",
        PrecisionDigits = "toPrecision() argument must be between 1 and 100",
        Radix = "toString() radix must be between 2 and 36",
        DivisionByZero = "Division by zero",
        NegativeExponent = "Exponent must be positive",
        BigIntTooBig = "Maximum BigInt size exceeded",
    }
    /// A `ReferenceError` a `catch` sees.
    Some(ErrorKind::ReferenceError) => {
        LocalUnset = "local variable read before initialization",
        GlobalUnset = "global read before initialization",
        SetLocalUnset = "invalid initialization or assignment to a local",
        SetGlobalUnset = "invalid initialization or assignment to a global",
        NotDefined = "is not defined",
    }
    /// How the VM talks to itself: what took the error acts on it, and no program sees it.
    None => {
        AccessorCall = "a getter or setter cannot run here",
        SpreadGetters = "spreading an object with an own getter",
        NestedThrow = "a value thrown out of a host's call",
        HostThrow = "a value the host threw",
    }
    /// The host used the VM as it cannot be used, or asked for what cannot be had.
    None => {
        UnsettledTopLevelAwait = "Detected unsettled top-level await",
        HandleScope = "a handle used after the scope that made it: root it to keep it",
        HandleOutside = "a handle outside its scope",
        StaleRoot = "a rooted value from an earlier run or another runtime",
        CallOutsideHost = "JavaScript is called from a host call, or between runs through Run::call",
        NativeWithoutFunction = "a program without its native function",
        NativeWithoutBody = "a native function without its body",
        WithoutApply = "a program without its apply function",
        EvalOutsideCall = "eval_ir_module requires an active VM call",
        HostNeedsPromises = "async host functions need the prelude's promises",
        FunctionCrossesRuns = "function values cannot cross executions",
        SymbolToHost = "a symbol cannot be passed to the host",
        ObjectTooDeep = "object nested too deeply",
        ArrayTooDeep = "array nested too deeply",
        TooDeepOrCyclic = "object nested too deeply or cyclic",
        PreviewRunsCode = "preview would execute user code",
        StillWaits = "Atomics.wait goes on",
    }
    /// The program is more than the VM holds.
    None => {
        StringPoolTooLarge = "string constant pool too large",
        TooManyRegisters = "function needs more than 65,536 registers",
        RegisterNumbers = "register and block numbers must be below 16,777,216",
        TooManyTries = "too many nested try regions",
        BranchTooFar = "function too large for a branch offset",
        JumpTooFar = "program too large for a jump target",
        NoCodeMemory = "no memory for the code to load",
        UnreadableBytecode = "the embedded bytecode does not read",
        BigIntLiteral = "invalid BigInt literal",
        UnknownNative = "unknown native function",
        HeapExhausted = "heap exhausted",
        TooManyStrings = "too many strings",
    }
    /// Bytecode or a built-in broke a rule the compiler and the prelude keep.
    None => {
        TypeViolation = "typed operation on a value of another type",
        RegisterRange = "register outside the frame",
        JumpRange = "jump outside the code",
        LocalUndeclared = "local slot used before declaration",
        CellRange = "cell out of range",
        ClosureRange = "closure out of range",
        FunctionRange = "function out of range",
        SiteRange = "property site out of range",
        NumberRange = "number constant out of range",
        StringRange = "string constant out of range",
        GlobalRange = "global out of range",
        InteractiveGlobalRange = "interactive global out of range",
        SymbolRange = "symbol out of range",
        ObjectRange = "object out of range",
        ArrayRange = "array out of range",
        InternalSlot = "internal slot used as a value",
        ClosureCalledDirectly = "a closure body cannot be called directly",
        FunctionWithoutCode = "a function without code",
        CompilerBug = "internal compiler error",
        OutermostSuspend = "the outermost function cannot suspend",
        SuspendedNeedsObject = "a suspended frame needs a new object",
        AsyncGeneratorObject = "an async generator needs a new object",
        NoTaskProgram = "missing task program",
        NoTaskHost = "missing task host",
        RegExpPattern = "regexpExec needs a compiled pattern",
        NotObject = "not an object",
        AlreadyInitialized = "object already initialized",
        BufferCopyRange = "buffer copy out of bounds",
        NotArrayBuffer = "not an ArrayBuffer",
        ViewRange = "view out of bounds",
        NotDataView = "not a DataView",
        BadElementKind = "bad element kind",
        TypedCopyRange = "typed copy out of bounds",
        NotTypedArray = "not a typed array",
        PromiseNeedsObject = "a promise must be an object",
        AlreadyPromise = "already a promise",
        NotPromise = "not a promise",
        NextJobNeedsArray = "nextJob needs an array",
        FreedBigInt = "a freed BigInt",
        UnknownNativeId = "unknown native",
    }
}

impl std::fmt::Display for Fault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message())
    }
}
