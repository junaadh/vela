//! Built-in functions the VM does itself when nothing a program wrote could tell: the
//! prelude's function, which does the same and the rest, is not entered.

use super::{
    ARGUMENTS_TAG, ARRAY, ARRAY_ITERATOR_NEXT, ARRAY_ITERATOR_PROTO, ARRAY_PROTO, ARRAY_VALUES, BUFFER_MAX_BYTES, TYPED_PROTOS, TYPED_VALUES, ArrayIteration, CUSTOM_PROTO, DATE_GUARD, DateNumeric, FROZEN, GLOBAL_OBJECT, HELPER_NEXT, HELPER_RETURN, HELPER_SLOT, GENERATOR_NEXT, HOLEY, ITERATED_SLOT, ITERATOR_PROTO, ITERATOR_SELF, ITERATOR_SYMBOL, Heap, INDEX_PROPS, KIND_SLOT, LENGTH_FIXED, LONG_STR, MAP_ENTRIES, MAP_ITERATOR_NEXT, MAP_ITERATOR_PROTO, MAP_PROTO, MAP_SET, MAP_STORE, MAX_ARRAY, NEXT_INDEX_SLOT, NO_OBJECT, NO_SHAPE, OBJECT_PROTO, PLAIN_ACCESSOR_DESC, PLAIN_ARRAY_ITERATOR, PLAIN_DATA_DESC, PLAIN_DATE, PLAIN_ARGUMENTS, PLAIN_HELPER_STATE, PLAIN_ITER_RECORD, MAPPED_ARGUMENTS, PLAIN_MAP, PLAIN_REGEXP, PLAIN_SET, PLAIN_WEAK_MAP, PLAIN_WEAK_REF, PLAIN_WEAK_SET, ReadonlyProp, SEALED, SET_ADD, SET_ITERATOR_NEXT, SET_ITERATOR_PROTO, SET_PROTO, SET_STORE, SET_VALUES, CollectionIteration, TO_PRIMITIVE_SYMBOL, WEAK_MAP_STORE, WEAK_REF_TARGET, WEAK_SET_STORE,
    BOUND_ARROW, BOUND_CONSTRUCTOR, FUNCTION_PROTO,
    SPREADABLE_SYMBOL, STRING_ITERATOR, STRING_ITERATOR_NEXT, STRING_ITERATOR_PROTO, STRING_PROTO,
    DATE_VALUE, ERROR_DATA, PRIMITIVE_SLOT, REGEXP_MATCHER,
    array_index, index_name,
};
use super::Copying;
use super::buffers::ElementKind;
use super::collections::SetOp;
use crate::cache::{self, Chain};
use crate::shape;
use crate::value::{
    ADD, CONFIGURABLE, ENUMERABLE, GET, INCLUDES, INDEX_OF, JOIN, LENGTH, MAX_SHORT, NAME, POP, NEXT, PROTOTYPE, PUSH, Pool, RETURN, S, SET, Short, SLICE, Units, V, VALUE, VALUE_OF, Val,
    View, WRITABLE, to_number, units,
};
use crate::{Fault, RunError, native};

/// A function with a direct way, by what `setDirect` registers it as.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Direct {
    RegExpExec,
    RegExpTest,
    StringReplace,
    /// `Function.prototype.call` and the others that only call a function: the calling
    /// instruction enters that one itself, see `Vm::redirect`.
    Call,
    Apply,
    ReflectApply,
    /// What `Function.prototype.bind` returns.
    Bound,
    /// A callable `Proxy`.
    CallProxy,
    NewProxy,
    /// `Function.prototype.bind`.
    Bind,
    ArrayFill,
    ArrayReverse,
    ArrayToReversed,
    ArrayWith,
    ArrayToSpliced,
    ArraySplice,
    ObjectToString,
    /// The prelude's `getIterator`.
    GetIterator,
    ArrayIsArray,
    HasOwnProperty,
    ObjectHasOwn,
    ObjectKeys,
    ObjectAssign,
    StartsWith,
    EndsWith,
    /// `localeCompare` with no locale or options given.
    LocaleCompare,
    CharAt,
    CharCodeAt,
    CodePointAt,
    ToLowerCase,
    ToUpperCase,
    MapGet,
    MapHas,
    MapSet,
    SetHas,
    SetAdd,
    MapSize,
    SetSize,
    /// These call a function for each element: see `Vm::each_begin`.
    Each(Each),
    /// What evaluating a regular expression literal calls.
    RegExpLiteral,
    StringMatch,
    StringReplaceAll,
    StringSplit,
    /// A primordial: calls the method it captured on its first argument.
    Uncurried,
    /// `matchAll` with a `RegExp`, and its iterator's `next`.
    MatchAll,
    MatchAllNext,
    DateNow,
    DateGetTime,
    DateToISOString,
    /// `Date.prototype.getUTC*` (0=FullYear..7=Milliseconds).
    DateUtc(u8),
    /// `Date.prototype.get*` of the same fields, and 8 for `getTimezoneOffset`.
    DateLocal(u8),
    /// `Number.isInteger`, or with `safe` `Number.isSafeInteger`.
    NumberIsInteger { safe: bool },
    /// `Date.UTC`.
    DateUtcOf,
    /// `Date.prototype.set*`, from the field it sets first (see `Heap::time_set`).
    DateSet { first: u8, local: bool },
    /// Constructors: see `Heap::direct_construct`.
    NewRegExp,
    NewDate,
    /// The method of arrays, or of strings, `Heap::call_builtin` has by that name.
    OfArray(u32),
    OfString(u32),
    DefineProperty,
    ObjectFreeze,
    ArrayConcat,
    ArrayFlat,
    /// `decodeURI` and `decodeURIComponent`.
    DecodeUri { component: bool },
    /// `encodeURI` and `encodeURIComponent`.
    EncodeUri { component: bool },
    /// The prelude's `argumentsObject` and `sortItems`.
    ArgumentsObject,
    SortItems,
    /// The prelude's `mappedArgumentsObject`.
    MappedArgumentsObject,
    /// The prelude's `stringOf` and `templateString`.
    StringOf,
    /// The prelude's `templatePart`, which every `${x}` calls.
    TemplatePart,
    /// `next` of a `Map`'s iterators.
    MapNext,
    /// `next` of a `Set`'s iterators.
    SetNext,
    WeakMapGet,
    WeakMapHas,
    WeakMapSet,
    WeakMapDelete,
    WeakSetAdd,
    WeakSetHas,
    WeakSetDelete,
    /// `new Array(...)`: see `Heap::plain_new_array`.
    NewArray,
    /// `iterableOf`, what spread and patterns call for what is no array: a plain
    /// collection, its iterator or a string without entering it.
    PlainIterable,
    /// Constructors: see `Heap::direct_construct`.
    NewMap,
    NewSet,
    NewWeakMap,
    NewWeakSet,
    /// A typed array of the kind with this code.
    NewTyped(u8),
    MapDelete,
    SetDelete,
    ObjectFromEntries,
    /// A function of `Math` of one number or two, by its native's id.
    Math(u32),
    /// `Math.max`, `Math.min` or `Math.hypot`, the same.
    MathOfNumbers(u32),
    ArrayFrom,
    /// `Map.prototype.values`.
    MapValues,
    /// `Map.prototype.keys`.
    MapKeys,
    /// `Map.prototype.entries`.
    MapEntries,
    /// `Set.prototype.values` (`keys` and `[Symbol.iterator]` are the same function).
    SetValues,
    /// `Set.prototype.entries`.
    SetEntries,
    /// `Array.prototype.values` (`[Symbol.iterator]` is the same function).
    ArrayValues,
    /// `Array.prototype.keys`.
    ArrayKeys,
    /// `Array.prototype.entries`.
    ArrayEntries,
    /// `Object.entries` (true) or `Object.values`.
    ObjectItems(bool),
    /// See `Heap::promise_call`.
    PromiseThen,
    PromiseCatch,
    PromiseResolve,
    PromiseAll,
    PromiseAllSettled,
    PromiseRace,
    PromiseFinally,
    NewPromise,
    PromiseResolveFn,
    PromiseRejectFn,
    /// `Array.prototype.toString` on a plain array.
    ArrayToString,
    /// `String(x)`, `Number(x)`, `Boolean(x)` and `Object(x)` called without `new`.
    StringCall,
    NumberCall,
    BigIntCall,
    BigIntToString,
    /// `BigInt.asIntN`, or `asUintN`.
    BigIntAsN { signed: bool },
    BooleanCall,
    ObjectCall,
    ParseInt,
    ParseFloat,
    /// `Number.prototype.toString` and `toFixed` on a number.
    NumberToString,
    NumberToFixed,
    /// `JSON.stringify` without a replacer.
    JsonStringify,
    /// `String.prototype.padStart` and `padEnd`.
    PadStart,
    PadEnd,
    /// `String.prototype.repeat`.
    StringRepeat,
    /// `String.prototype.substring`.
    Substring,
    /// `String.fromCharCode` and `String.fromCodePoint`.
    FromCharCode,
    FromCodePoint,
    /// The array iterators' and string iterators' `next`.
    ArrayNext,
    StringNext,
    /// `String.prototype.search` with a plain `RegExp`.
    StringSearch,
    /// `Generator.prototype.next` directly into `Vm::resume`.
    GeneratorNext,
    /// `IteratorBase.prototype[Symbol.iterator]`: returns `this`.
    ReturnThis,
    /// `TypedArray.prototype.length`, `byteLength`, `byteOffset` and `ArrayBuffer.prototype.byteLength`.
    TypedLength,
    TypedByteLength,
    TypedByteOffset,
    BufferByteLength,
    TypedBuffer,
    /// `ArrayBuffer.prototype.transfer`.
    BufferTransfer,
    PromiseWithResolvers,
    /// `Set.prototype.union` and the other six ES2025 set methods.
    SetOp(SetOp),
    /// `DataView.prototype.get*` and `set*`, by element kind code.
    DataViewGet(u8),
    DataViewSet(u8),
    /// `TypedArray.prototype.set`.
    TypedSet,
    /// `Array.prototype.lastIndexOf`.
    ArrayLastIndexOf,
    /// `Object.getOwnPropertyDescriptor`.
    GetOwnPropertyDescriptor,
    /// `Object.getOwnPropertyDescriptors`.
    GetOwnPropertyDescriptors,
    /// `String.prototype.lastIndexOf`.
    StringLastIndexOf,
    /// `WeakRef` constructor and `WeakRef.prototype.deref`.
    NewWeakRef,
    WeakRefDeref,
    /// `Symbol(description)` called without `new`.
    SymbolCall,
    /// `Array.prototype.unshift` and `shift`.
    ArrayUnshift,
    ArrayShift,
    /// `Reflect.get`, `set`, `has`, `ownKeys` and `getPrototypeOf`.
    ReflectGet,
    ReflectSet,
    ReflectHas,
    ReflectOwnKeys,
    ReflectGetPrototypeOf,
    /// `TypedArray.prototype.fill`, `slice` and `subarray`.
    TypedFill,
    TypedSlice,
    TypedSubarray,
    /// `Object.is`, `getPrototypeOf`, `getOwnPropertySymbols`, `create` and `propertyIsEnumerable`.
    ObjectIs,
    ObjectGetPrototypeOf,
    ObjectGetOwnPropertySymbols,
    ObjectCreate,
    PropertyIsEnumerable,
    /// `Function.prototype[Symbol.hasInstance]`.
    FunctionHasInstance,
    /// `internalBinding('util').getProxyDetails` and `getOwnNonIndexProperties`.
    GetProxyDetails,
    GetOwnNonIndexProperties,
    /// A test of `internalBinding('types')` that asks whether its value has the private
    /// member named by the symbol at this intrinsic.
    HasSlot(u8),
    /// `Buffer.prototype.equals`, `Buffer.prototype.copy` and `Buffer.concat`.
    BufferEquals,
    BufferCopy,
    BufferConcat,
    /// Every function with a native body: see `Vm::call_body`.
    Body,
}

impl Direct {
    /// Whether it may call a function it is given, which its `Leaf` leaves to `Vm::make_call`.
    pub(crate) fn calls(self) -> bool {
        self.redirects()
            || matches!(
                self,
                Direct::Each(_)
                    | Direct::SortItems
                    | Direct::Body
                    | Direct::StringReplace
                    | Direct::StringReplaceAll
                    | Direct::StringOf
                    | Direct::TemplatePart
                    | Direct::StringCall
                    | Direct::ArrayFrom
                    | Direct::NewPromise
                    | Direct::PromiseResolveFn
                    | Direct::PromiseRejectFn
                    | Direct::PromiseWithResolvers
                    | Direct::GeneratorNext
                    | Direct::JsonStringify
            )
    }

    /// Whether a call of it is one of another function.
    pub(crate) fn redirects(self) -> bool {
        matches!(self, Direct::Call | Direct::Apply | Direct::ReflectApply | Direct::Bound | Direct::CallProxy | Direct::Uncurried)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Each {
    Map,
    Visit,
    Filter,
    Some,
    Every,
    Find,
    FindIndex,
    Reduce,
    From,
    FlatMap,
    Replace,
    ReplaceAll,
    /// `replaceAll` with a regular expression, which hands it to `RegExp.prototype`.
    ReplaceMatches,
    /// Synthetic stack-trace frames for `Array.prototype.sort` and `toSorted`.
    Sort,
    ToSorted,
    ReduceRight,
    FindLast,
    FindLastIndex,
    GroupBy,
    MapGroupBy,
    IterToArray,
    IterForEach,
    IterReduce,
    IterSome,
    IterEvery,
    IterFind,
    /// Synthetic stack-trace frame for `JSON.stringify` with a replacer function.
    JsonStringify,
    /// `forEach` of a `Map` and a `Set`, over the entries of its store.
    MapVisit,
    SetVisit,
    /// The loops of a typed array's methods, whose prelude methods do the rest and call
    /// them: over the elements of a view, with no frame of their own in a trace.
    TypedMap,
    TypedVisit,
    TypedFilter,
    TypedSome,
    TypedEvery,
    TypedFind,
    TypedFindIndex,
    TypedReduce,
    TypedReduceRight,
    TypedFindLast,
    TypedFindLastIndex,
}

impl Each {
    pub(crate) const ALL: [Each; 40] = [
        Each::Map,
        Each::Visit,
        Each::Filter,
        Each::Some,
        Each::Every,
        Each::Find,
        Each::FindIndex,
        Each::Reduce,
        Each::From,
        Each::FlatMap,
        Each::Replace,
        Each::ReplaceAll,
        Each::ReplaceMatches,
        Each::Sort,
        Each::ToSorted,
        Each::ReduceRight,
        Each::FindLast,
        Each::FindLastIndex,
        Each::GroupBy,
        Each::MapGroupBy,
        Each::IterToArray,
        Each::IterForEach,
        Each::IterReduce,
        Each::IterSome,
        Each::IterEvery,
        Each::IterFind,
        Each::JsonStringify,
        Each::MapVisit,
        Each::SetVisit,
        Each::TypedMap,
        Each::TypedVisit,
        Each::TypedFilter,
        Each::TypedSome,
        Each::TypedEvery,
        Each::TypedFind,
        Each::TypedFindIndex,
        Each::TypedReduce,
        Each::TypedReduceRight,
        Each::TypedFindLast,
        Each::TypedFindLastIndex,
    ];

    /// What the loop does, whatever it goes over.
    #[inline(always)]
    pub(crate) const fn base(self) -> Each {
        match self {
            Each::TypedMap => Each::Map,
            Each::TypedVisit => Each::Visit,
            Each::TypedFilter => Each::Filter,
            Each::TypedSome => Each::Some,
            Each::TypedEvery => Each::Every,
            Each::TypedFind => Each::Find,
            Each::TypedFindIndex => Each::FindIndex,
            Each::TypedReduce => Each::Reduce,
            Each::TypedReduceRight => Each::ReduceRight,
            Each::TypedFindLast => Each::FindLast,
            Each::TypedFindLastIndex => Each::FindLastIndex,
            each => each,
        }
    }

    pub(crate) const fn is_typed(self) -> bool {
        matches!(
            self,
            Each::TypedMap
                | Each::TypedVisit
                | Each::TypedFilter
                | Each::TypedSome
                | Each::TypedEvery
                | Each::TypedFind
                | Each::TypedFindIndex
                | Each::TypedReduce
                | Each::TypedReduceRight
                | Each::TypedFindLast
                | Each::TypedFindLastIndex
        )

    }

    /// Whether it is `Object.groupBy` or `Map.groupBy`.
    pub(crate) const fn is_group_by(self) -> bool {
        matches!(self, Each::GroupBy | Each::MapGroupBy)
    }

    /// Elements per entry of the store it goes over, when that is a collection's.
    pub(crate) const fn stride(self) -> Option<u32> {
        match self {
            Each::MapVisit => Some(2),
            Each::SetVisit => Some(1),
            _ => None,
        }
    }

    /// Whether a handler of its own sees what its function throws.
    pub(crate) const fn guarded(self) -> bool {
        self.is_iter() || self.is_group_by() || self.stride().is_some()
    }

    /// Whether it walks an iterator helper chain (`Iterator.prototype.*`).
    pub(crate) const fn is_iter(self) -> bool {
        matches!(
            self,
            Each::IterToArray
                | Each::IterForEach
                | Each::IterReduce
                | Each::IterSome
                | Each::IterEvery
                | Each::IterFind
        )
    }

    /// Whether it joins what the callback gives into a string.
    pub(crate) fn replaces(self) -> bool {
        matches!(self, Each::Replace | Each::ReplaceAll | Each::ReplaceMatches)
    }

    /// Whether it iterates from the end of the array downward.
    pub(crate) const fn backwards(self) -> bool {
        matches!(self.base(), Each::ReduceRight | Each::FindLast | Each::FindLastIndex)
    }

    /// Whether it passes `(acc, item, index, array)` with no `thisArg`.
    pub(crate) const fn reduces(self) -> bool {
        matches!(self.base(), Each::Reduce | Each::ReduceRight)
    }

    /// Whether it visits holes as `undefined`.
    pub(crate) const fn finds(self) -> bool {
        matches!(self.base(), Each::Find | Each::FindIndex | Each::FindLast | Each::FindLastIndex)
    }

    /// The element after `index`, within `0..len`.
    pub(crate) const fn after(self, index: i64, len: u32) -> Option<u32> {
        if self.backwards() {
            if index > 0 { Some((index - 1) as u32) } else { None }
        } else {
            let next = index + 1;
            if next >= 0 && next < len as i64 { Some(next as u32) } else { None }
        }
    }

    /// Its place in [Each::ALL]: which of a program's [crate::load::Insn::EachNext] it returns to.
    pub(crate) fn index(self) -> u16 {
        Each::ALL.iter().position(|&each| each == self).unwrap_or(0) as u16
    }

    /// The method's name, as a trace shows it: `Array.forEach`, `String.replace`.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Each::TypedMap | Each::TypedVisit | Each::TypedFilter | Each::TypedSome | Each::TypedEvery | Each::TypedFind | Each::TypedFindIndex | Each::TypedReduce | Each::TypedReduceRight | Each::TypedFindLast | Each::TypedFindLastIndex => self.base().name(),
            Each::Map => "Array.map",
            Each::Visit => "Array.forEach",
            Each::Filter => "Array.filter",
            Each::Some => "Array.some",
            Each::Every => "Array.every",
            Each::Find => "Array.find",
            Each::FindIndex => "Array.findIndex",
            Each::Reduce => "Array.reduce",
            Each::From => "Array.from",
            Each::FlatMap => "Array.flatMap",
            Each::Replace => "String.replace",
            Each::ReplaceAll => "String.replaceAll",
            Each::ReplaceMatches => "[Symbol.replace]",
            Each::Sort => "Array.sort",
            Each::ToSorted => "Array.toSorted",
            Each::ReduceRight => "Array.reduceRight",
            Each::FindLast => "Array.findLast",
            Each::FindLastIndex => "Array.findLastIndex",
            Each::GroupBy => "Object.groupBy",
            Each::MapGroupBy => "Map.groupBy",
            Each::IterToArray => "Iterator.toArray",
            Each::IterForEach => "Iterator.forEach",
            Each::IterReduce => "Iterator.reduce",
            Each::IterSome => "Iterator.some",
            Each::IterEvery => "Iterator.every",
            Each::IterFind => "Iterator.find",
            Each::JsonStringify => "JSON.stringify",
            Each::MapVisit => "Map.forEach",
            Each::SetVisit => "Set.forEach",
        }
    }
}

/// By the number `setDirect` gets.
const ALL: [Direct; 328] = [
    Direct::RegExpExec,
    Direct::RegExpTest,
    Direct::StringReplace,
    Direct::Call,
    Direct::ArrayIsArray,
    Direct::HasOwnProperty,
    Direct::ObjectHasOwn,
    Direct::ObjectKeys,
    Direct::ObjectAssign,
    Direct::StartsWith,
    Direct::EndsWith,
    Direct::CharAt,
    Direct::CharCodeAt,
    Direct::CodePointAt,
    Direct::ToLowerCase,
    Direct::ToUpperCase,
    Direct::MapGet,
    Direct::MapHas,
    Direct::MapSet,
    Direct::SetHas,
    Direct::SetAdd,
    Direct::Each(Each::Map),
    Direct::Each(Each::Visit),
    Direct::Each(Each::Filter),
    Direct::Each(Each::Some),
    Direct::Each(Each::Every),
    Direct::Each(Each::Find),
    Direct::Each(Each::FindIndex),
    Direct::Each(Each::Reduce),
    Direct::RegExpLiteral,
    Direct::StringMatch,
    Direct::StringReplaceAll,
    Direct::StringSplit,
    Direct::DateNow,
    Direct::DateGetTime,
    Direct::DateGetTime,
    Direct::DateToISOString,
    Direct::NewRegExp,
    Direct::NewDate,
    Direct::OfArray(PUSH),
    Direct::OfArray(POP),
    Direct::OfArray(SLICE),
    Direct::OfArray(INDEX_OF),
    Direct::OfArray(INCLUDES),
    Direct::OfArray(JOIN),
    Direct::OfString(SLICE),
    Direct::OfString(INDEX_OF),
    Direct::OfString(INCLUDES),
    Direct::DefineProperty,
    Direct::ObjectFreeze,
    Direct::ArrayConcat,
    Direct::DecodeUri { component: false },
    Direct::DecodeUri { component: true },
    Direct::Apply,
    Direct::ReflectApply,
    Direct::Bound,
    Direct::Bound,
    Direct::MapSize,
    Direct::SetSize,
    Direct::ArgumentsObject,
    Direct::SortItems,
    Direct::MappedArgumentsObject,
    Direct::StringOf,
    Direct::StringOf,
    Direct::TemplatePart,
    Direct::MapNext,
    Direct::SetNext,
    Direct::PromiseThen,
    Direct::PromiseCatch,
    Direct::PromiseResolve,
    Direct::PromiseAll,
    Direct::PromiseAllSettled,
    Direct::PromiseRace,
    Direct::PromiseFinally,
    Direct::NewPromise,
    Direct::PromiseResolveFn,
    Direct::PromiseRejectFn,
    Direct::WeakMapGet,
    Direct::WeakMapHas,
    Direct::WeakMapSet,
    Direct::WeakMapDelete,
    Direct::WeakSetAdd,
    Direct::WeakSetHas,
    Direct::WeakSetDelete,
    Direct::NewMap,
    Direct::NewSet,
    Direct::NewWeakMap,
    Direct::NewWeakSet,
    Direct::MapDelete,
    Direct::SetDelete,
    Direct::ObjectFromEntries,
    Direct::MathOfNumbers(native::id::MAX),
    Direct::MathOfNumbers(native::id::MIN),
    Direct::MathOfNumbers(native::id::HYPOT),
    Direct::Math(native::id::ABS),
    Direct::Math(native::id::ACOS),
    Direct::Math(native::id::ACOSH),
    Direct::Math(native::id::ASIN),
    Direct::Math(native::id::ASINH),
    Direct::Math(native::id::ATAN),
    Direct::Math(native::id::ATANH),
    Direct::Math(native::id::ATAN2),
    Direct::Math(native::id::CEIL),
    Direct::Math(native::id::CBRT),
    Direct::Math(native::id::EXPM1),
    Direct::Math(native::id::CLZ32),
    Direct::Math(native::id::COS),
    Direct::Math(native::id::COSH),
    Direct::Math(native::id::EXP),
    Direct::Math(native::id::FLOOR),
    Direct::Math(native::id::F16ROUND),
    Direct::Math(native::id::FROUND),
    Direct::Math(native::id::IMUL),
    Direct::Math(native::id::LOG),
    Direct::Math(native::id::LOG1P),
    Direct::Math(native::id::LOG2),
    Direct::Math(native::id::LOG10),
    Direct::Math(native::id::POW),
    Direct::Math(native::id::ROUND),
    Direct::Math(native::id::SIGN),
    Direct::Math(native::id::SIN),
    Direct::Math(native::id::SINH),
    Direct::Math(native::id::SQRT),
    Direct::Math(native::id::TAN),
    Direct::Math(native::id::TANH),
    Direct::Math(native::id::TRUNC),
    Direct::ArrayFrom,
    Direct::MapValues,
    Direct::MapKeys,
    Direct::MapEntries,
    Direct::SetValues,
    Direct::SetEntries,
    Direct::ArrayValues,
    Direct::ArrayKeys,
    Direct::ArrayEntries,
    Direct::ObjectItems(true),
    Direct::ObjectItems(false),
    Direct::ArrayToString,
    Direct::StringCall,
    Direct::NumberCall,
    Direct::BooleanCall,
    Direct::ObjectCall,
    Direct::ParseInt,
    Direct::ParseFloat,
    Direct::NumberToString,
    Direct::NumberToFixed,
    Direct::JsonStringify,
    Direct::PadStart,
    Direct::PadEnd,
    Direct::ArrayNext,
    Direct::StringNext,
    Direct::ArrayFlat,
    Direct::Each(Each::FlatMap),
    Direct::Bind,
    Direct::BigIntCall,
    Direct::BigIntAsN { signed: true },
    Direct::BigIntAsN { signed: false },
    Direct::BigIntToString,
    Direct::ArrayFill,
    Direct::ArrayReverse,
    Direct::ArrayToReversed,
    Direct::ArrayWith,
    Direct::ArrayToSpliced,
    Direct::ArraySplice,
    Direct::ObjectToString,
    Direct::Each(Each::ReduceRight),
    Direct::Each(Each::FindLast),
    Direct::Each(Each::FindLastIndex),
    Direct::LocaleCompare,
    Direct::StringSearch,
    Direct::GeneratorNext,
    Direct::DateUtc(0),
    Direct::DateUtc(1),
    Direct::DateUtc(2),
    Direct::DateUtc(3),
    Direct::DateUtc(4),
    Direct::DateUtc(5),
    Direct::DateUtc(6),
    Direct::DateUtc(7),
    Direct::ReturnThis,
    Direct::TypedLength,
    Direct::TypedByteLength,
    Direct::TypedByteOffset,
    Direct::BufferByteLength,
    Direct::NewTyped(0),
    Direct::NewTyped(1),
    Direct::NewTyped(2),
    Direct::NewTyped(3),
    Direct::NewTyped(4),
    Direct::NewTyped(5),
    Direct::NewTyped(6),
    Direct::NewTyped(7),
    Direct::NewTyped(8),
    Direct::NewTyped(9),
    Direct::NewTyped(10),
    Direct::NewTyped(11),
    Direct::DateLocal(0),
    Direct::DateLocal(1),
    Direct::DateLocal(2),
    Direct::DateLocal(3),
    Direct::DateLocal(4),
    Direct::DateLocal(5),
    Direct::DateLocal(6),
    Direct::DateLocal(7),
    Direct::DateLocal(8),
    Direct::DateUtcOf,
    Direct::SetOp(SetOp::Union),
    Direct::SetOp(SetOp::Intersection),
    Direct::SetOp(SetOp::Difference),
    Direct::SetOp(SetOp::SymmetricDifference),
    Direct::SetOp(SetOp::IsSubsetOf),
    Direct::SetOp(SetOp::IsSupersetOf),
    Direct::SetOp(SetOp::IsDisjointFrom),
    Direct::EncodeUri { component: false },
    Direct::EncodeUri { component: true },
    Direct::DataViewGet(0),
    Direct::DataViewSet(0),
    Direct::DataViewGet(1),
    Direct::DataViewSet(1),
    Direct::DataViewGet(3),
    Direct::DataViewSet(3),
    Direct::DataViewGet(4),
    Direct::DataViewSet(4),
    Direct::DataViewGet(5),
    Direct::DataViewSet(5),
    Direct::DataViewGet(6),
    Direct::DataViewSet(6),
    Direct::DataViewGet(7),
    Direct::DataViewSet(7),
    Direct::DataViewGet(8),
    Direct::DataViewSet(8),
    Direct::DataViewGet(9),
    Direct::DataViewSet(9),
    Direct::DataViewGet(10),
    Direct::DataViewSet(10),
    Direct::DataViewGet(11),
    Direct::DataViewSet(11),
    Direct::Each(Each::GroupBy),
    Direct::MatchAll,
    Direct::MatchAllNext,
    Direct::Uncurried,
    Direct::TypedSet,
    Direct::ArrayLastIndexOf,
    Direct::GetOwnPropertyDescriptor,
    Direct::StringLastIndexOf,
    Direct::NewWeakRef,
    Direct::WeakRefDeref,
    Direct::SymbolCall,
    Direct::ArrayUnshift,
    Direct::ArrayShift,
    Direct::Each(Each::IterToArray),
    Direct::Each(Each::IterForEach),
    Direct::Each(Each::IterReduce),
    Direct::Each(Each::IterSome),
    Direct::Each(Each::IterEvery),
    Direct::Each(Each::IterFind),
    Direct::ReflectGet,
    Direct::ReflectSet,
    Direct::ReflectHas,
    Direct::ReflectOwnKeys,
    Direct::ReflectGetPrototypeOf,
    Direct::TypedFill,
    Direct::TypedSlice,
    Direct::ObjectIs,
    Direct::ObjectGetPrototypeOf,
    Direct::ObjectGetOwnPropertySymbols,
    Direct::PropertyIsEnumerable,
    Direct::FunctionHasInstance,
    Direct::Each(Each::MapGroupBy),
    Direct::ObjectCreate,
    Direct::TypedBuffer,
    Direct::BufferTransfer,
    Direct::PromiseWithResolvers,
    Direct::StringRepeat,
    Direct::GetIterator,
    Direct::NewProxy,
    Direct::CallProxy,
    Direct::CallProxy,
    Direct::TypedSubarray,
    Direct::Substring,
    Direct::Each(Each::MapVisit),
    Direct::Each(Each::SetVisit),
    Direct::FromCharCode,
    Direct::FromCodePoint,
    Direct::GetOwnPropertyDescriptors,
    Direct::DateSet { first: 2, local: true },
    Direct::DateSet { first: 2, local: false },
    Direct::DateSet { first: 1, local: true },
    Direct::DateSet { first: 1, local: false },
    Direct::DateSet { first: 0, local: true },
    Direct::DateSet { first: 0, local: false },
    Direct::DateSet { first: 3, local: true },
    Direct::DateSet { first: 3, local: false },
    Direct::DateSet { first: 4, local: true },
    Direct::DateSet { first: 4, local: false },
    Direct::DateSet { first: 5, local: true },
    Direct::DateSet { first: 5, local: false },
    Direct::DateSet { first: 6, local: true },
    Direct::DateSet { first: 6, local: false },
    Direct::NumberIsInteger { safe: false },
    Direct::NumberIsInteger { safe: true },
    Direct::NewArray,
    Direct::PlainIterable,
    Direct::Each(Each::TypedMap),
    Direct::Each(Each::TypedVisit),
    Direct::Each(Each::TypedFilter),
    Direct::Each(Each::TypedSome),
    Direct::Each(Each::TypedEvery),
    Direct::Each(Each::TypedFind),
    Direct::Each(Each::TypedFindIndex),
    Direct::Each(Each::TypedReduce),
    Direct::Each(Each::TypedReduceRight),
    Direct::Each(Each::TypedFindLast),
    Direct::Each(Each::TypedFindLastIndex),
    Direct::GetProxyDetails,
    Direct::GetOwnNonIndexProperties,
    Direct::HasSlot(ARGUMENTS_TAG as u8),
    Direct::BufferEquals,
    Direct::BufferCopy,
    Direct::BufferConcat,
    Direct::HasSlot(DATE_VALUE as u8),
    Direct::HasSlot(REGEXP_MATCHER as u8),
    Direct::HasSlot(MAP_STORE as u8),
    Direct::HasSlot(SET_STORE as u8),
    Direct::HasSlot(WEAK_MAP_STORE as u8),
    Direct::HasSlot(WEAK_SET_STORE as u8),
    Direct::HasSlot(ERROR_DATA as u8),
    Direct::HasSlot(PRIMITIVE_SLOT as u8),
];

/// A built-in function's own entry: its receiver and its arguments, where every call leaves
/// them, in; its result out, in a register. [`Val::UNINIT`], which no program sees, says that
/// only the prelude's function can tell, nothing done, or that it failed (`Heap::failed`).
pub(crate) type Leaf = fn(&mut Heap, Pool<'_>, Val, &[Val]) -> Val;

/// How the VM does a function itself.
#[derive(Clone, Copy)]
pub(crate) struct Entry {
    pub direct: Direct,
    /// `None` for those that call JavaScript: `Vm::make_call` does them.
    pub leaf: Option<Leaf>,
}

/// `Heap::direct_call` compiled for `ALL[WHICH]` alone.
/// Whether [`Heap::quick_call`] does `direct`.
const fn is_quick(direct: Direct) -> bool {
    matches!(
        direct,
        Direct::ArrayIsArray
                | Direct::HasOwnProperty
                | Direct::OfArray(_)
                | Direct::OfString(_)
                | Direct::Substring
                | Direct::StartsWith
                | Direct::EndsWith
                | Direct::CharAt
                | Direct::CharCodeAt
                | Direct::CodePointAt
                | Direct::MapGet
                | Direct::MapHas
                | Direct::MapSet
                | Direct::SetHas
                | Direct::SetAdd
    )
}

fn leaf<const WHICH: usize>(heap: &mut Heap, pool: Pool<'_>, this: Val, args: &[Val]) -> Val {
    let given = if const { is_quick(ALL[WHICH]) } {
        heap.quick_call(pool, const { ALL[WHICH] }, this, args)
    } else {
        heap.direct_call(pool, const { ALL[WHICH] }, this, args)
    };
    match given {
        Ok(Some(value)) => value,
        Ok(None) => Val::UNINIT,
        Err(error) => {
            heap.failed = Some(error);
            Val::UNINIT
        }
    }
}

macro_rules! leaves {
    ($($which:literal)*) => {
        [$(leaf::<$which>),*]
    };
}

const LEAVES: [Leaf; ALL.len()] = leaves!(
    0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33
    34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63 64 65 66 67 68 69 70 71 72 73 74 75
    76 77 78 79 80 81 82 83 84 85 86 87 88 89 90 91
    92 93 94 95 96 97 98 99 100 101 102 103 104 105 106 107 108 109 110 111 112 113 114 115 116 117 118 119 120 121 122 123 124 125
    126 127 128 129 130 131 132 133 134 135 136 137 138 139 140
    141 142 143 144 145 146 147 148 149 150 151 152 153 154 155 156 157 158 159 160 161 162 163 164 165 166 167 168 169
    170 171 172 173 174 175 176 177 178 179 180 181 182 183 184 185 186 187 188 189 190 191 192 193 194
    195 196 197 198 199 200 201 202 203 204 205 206 207 208 209 210 211 212 213 214 215 216 217 218 219 220 221 222 223 224 225 226 227 228 229 230 231 232 233 234 235 236 237 238 239
    240 241 242 243 244 245 246 247 248 249 250 251 252 253 254
    255 256 257 258 259 260 261
    262 263 264 265 266 267 268 269 270 271 272 273 274 275 276 277 278
    279 280 281 282 283 284 285 286 287 288 289 290 291 292 293 294 295 296 297 298
    299 300 301 302 303 304 305 306 307 308 309 310 311 312 313 314 315 316 317 318 319 320 321 322 323 324 325 326 327
);

/// What `codePointAt` gives for `at`, a whole number.
fn code_point(text: Units<'_>, at: f64) -> Option<f64> {
    if at < 0.0 {
        return None;
    }
    let at = at as usize;
    let first = u32::from(text.get(at)?);
    if first & 0xfc00 == 0xd800
        && let Some(second) = text.get(at + 1).map(u32::from)
        && second & 0xfc00 == 0xdc00
    {
        return Some(f64::from(0x10000 + ((first & 0x3ff) << 10 | second & 0x3ff)));
    }
    Some(f64::from(first))
}

/// `args` as the fields of a `Date`, when they are all numbers.
fn number_fields(args: &[Val]) -> Option<([f64; 7], usize)> {
    let mut fields = [0.0; 7];
    if args.is_empty() || !args.iter().all(|arg| arg.as_num().is_some()) {
        return None;
    }
    for (field, arg) in fields.iter_mut().zip(args) {
        *field = arg.as_num()?;
    }
    Some((fields, args.len().min(7)))
}

impl Heap {
    /// Registers prelude function `callee` as `ALL[which]`.
    pub(crate) fn set_direct(&mut self, which: usize, callee: Val) {
        let (func, caps_len) = match self.constructor(callee).unwrap_or(callee).unpack() {
            V::Fn(func) => (Some(func), 0),
            V::Closure(index) => match self.closure(index) {
                Some(rec) => (Some(rec.func), rec.caps_len),
                None => (None, 0),
            },
            _ => (None, 0),
        };
        if let (Some(func), Some(&direct)) = (func, ALL.get(which)) {
            let calls = direct.redirects()
                || matches!(
                    direct,
                    Direct::Each(_)
                        | Direct::SortItems
                        | Direct::NewPromise
                        | Direct::PromiseResolveFn
                        | Direct::PromiseRejectFn
                        | Direct::PromiseWithResolvers
                        | Direct::GeneratorNext
                );
            self.make_direct(func, Entry { direct, leaf: LEAVES.get(which).copied().filter(|_| !calls) });
            if caps_len == 1 {
                match direct {
                    Direct::PromiseResolveFn => self.promises.note_resolving(func, false),
                    Direct::PromiseRejectFn => self.promises.note_resolving(func, true),
                    _ => {}
                }
            }
        }
    }

    pub(crate) fn make_direct(&mut self, func: u32, entry: Entry) {
        let at = func as usize;
        if self.direct.len() <= at {
            self.direct.resize(at + 1, None);
        }
        self.direct[at] = Some(entry);
        self.targets.clear();
    }

    /// `text.charCodeAt(at)`, or `text.codePointAt(at)` with `point`, where there is one and the
    /// method is the built-in one, so that nothing of the program's runs. `None`: call it.
    pub(crate) fn unit_at(&mut self, pool: Pool<'_>, text: Val, at: Val, point: bool) -> Option<f64> {
        let (V::Str(text), V::Num(at)) = (text.unpack(), at.unpack()) else { return None };
        let proto = *self.objects.get(self.intrinsics[STRING_PROTO].as_object()?)?;
        if self.unit_shape.0 != proto.shape {
            let slots = ["charCodeAt", "codePointAt"].map(|name| {
                let atom = self.atom(pool, &name.encode_utf16().collect::<Vec<_>>());
                self.shapes.peek(proto.shape, atom).filter(|(_, flags)| flags & (shape::ACCESSOR | shape::EXPORT) == 0)
            });
            let [Some((unit, _)), Some((point, _))] = slots else { return None };
            self.unit_shape = (proto.shape, [unit, point]);
            self.unit_methods = [Val::UNINIT; 2];
        }
        let slot = self.unit_shape.1[usize::from(point)];
        let method = *self.slots.data.get((proto.start + slot) as usize)?;
        let func = match method.unpack() {
            V::Fn(func) => func,
            V::Closure(index) => self.closure(index)?.func,
            _ => return None,
        };
        if self.direct(func)?.direct != if point { Direct::CodePointAt } else { Direct::CharCodeAt } {
            return None;
        }
        self.unit_methods[usize::from(point)] = method;
        let at = if at.is_nan() { 0.0 } else { at.trunc() };
        let text = units(pool, self, text);
        if point {
            code_point(text, at)
        } else if at >= 0.0 {
            text.get(at as usize).map(f64::from)
        } else {
            None
        }
    }

    /// [Self::unit_at] when it was asked before and nothing changed since, of a string in the
    /// heap at a whole number. `None`: ask that.
    #[inline(always)]
    pub(crate) fn unit_at_quick(&self, text: Val, at: i32, point: bool) -> Option<u16> {
        let V::Str(S::Heap { block, len }) = text.unpack() else { return None };
        let proto = self.objects.get(self.intrinsics[STRING_PROTO].as_object()?)?;
        let (shape, slots) = &self.unit_shape;
        let method = self.slots.data.get((proto.start + slots[usize::from(point)]) as usize)?;
        if proto.shape != *shape || *method != self.unit_methods[usize::from(point)] {
            return None;
        }
        let unit = self.unit_of(block, len, u32::try_from(at).ok()?)?;
        (!point || unit & 0xfc00 != 0xd800).then_some(unit)
    }

    /// Whether `callee` is `Array.prototype.push`.
    #[inline(always)]
    pub(crate) fn is_push(&self, callee: Val) -> bool {
        let func = match callee.unpack() {
            V::Fn(func) => Some(func),
            V::Closure(index) => self.closure(index).map(|rec| rec.func),
            _ => None,
        };
        func.and_then(|func| self.direct(func)).is_some_and(|entry| matches!(entry.direct, Direct::OfArray(PUSH)))
    }

    /// The direct way function `func` has. The prelude's functions come first, so for a
    /// program's own this is one comparison.
    #[inline(always)]
    pub(crate) fn direct(&self, func: u32) -> Option<Entry> {
        self.direct.get(func as usize).copied().flatten()
    }

    /// What the `Direct::Uncurried` closure `callee` calls.
    pub(crate) fn uncurried(&self, callee: Val) -> Option<Val> {
        let V::Closure(index) = callee.unpack() else {
            return None;
        };
        let &[method] = self.captures(self.closure(index)?)? else {
            return None;
        };
        self.cells.get(method).copied()
    }

    /// [`direct_call`](Self::direct_call) of the built-ins that are called most: inlined, so that
    /// each of their leaves is that built-in and nothing else.
    #[inline(always)]
    fn quick_call(&mut self, pool: Pool<'_>, direct: Direct, target: Val, args: &[Val]) -> Result<Option<Val>, RunError> {
        let arg = |i: usize| args.get(i).copied().unwrap_or(Val::UNDEFINED);
        Ok(match direct {
            Direct::ArrayIsArray => Some(Val::bool(self.is_array(arg(0))?)),
            Direct::HasOwnProperty => self.has_own(pool, target, arg(0))?,
            Direct::OfArray(atom) if matches!(target.unpack(), V::Array(_)) => return self.call_builtin(pool, target, atom, args),
            Direct::OfString(atom) if matches!(target.unpack(), V::Str(_)) => return self.call_builtin(pool, target, atom, args),
            Direct::OfArray(_) | Direct::OfString(_) => None,
            Direct::Substring => self.plain_substring(pool, target, arg(0), arg(1))?,
            Direct::StartsWith | Direct::EndsWith => match (target.unpack(), arg(0).unpack(), arg(1).unpack()) {
                (V::Str(text), V::Str(part), V::Undefined) => {
                    let (text, part) = (units(pool, self, text), units(pool, self, part));
                    let at = if direct == Direct::EndsWith { text.len().checked_sub(part.len()) } else { Some(0) };
                    Some(Val::bool(at.is_some_and(|at| text.has_at(&part, at))))
                }
                _ => None,
            },
            Direct::CharAt | Direct::CharCodeAt | Direct::CodePointAt => {
                let at = match arg(0).unpack() {
                    V::Num(n) => if n.is_nan() { 0.0 } else { n.trunc() },
                    V::Undefined => 0.0,
                    _ => return Ok(None),
                };
                let V::Str(text) = target.unpack() else {
                    return Ok(None);
                };
                if direct == Direct::CodePointAt {
                    return Ok(Some(code_point(units(pool, self, text), at).map_or(Val::UNDEFINED, Val::num)));
                }
                let unit = if at >= 0.0 { units(pool, self, text).get(at as usize) } else { None };
                Some(match (direct, unit) {
                    (Direct::CharAt, Some(_)) => self.substring(pool, text, at as usize, at as usize + 1)?,
                    (Direct::CharAt, None) => Val::str(crate::value::EMPTY),
                    (_, unit) => Val::num(unit.map_or(f64::NAN, f64::from)),
                })
            }
            Direct::MapHas if self.awaits_store(target, true) => Some(Val::FALSE),
            Direct::SetHas if self.awaits_store(target, false) => Some(Val::FALSE),
            Direct::MapGet if self.awaits_store(target, true) => Some(Val::UNDEFINED),
            Direct::MapGet => match self.store_of(pool, target, MAP_STORE)? {
                Some(store) => Some(self.collection_get(pool, store, arg(0))?),
                None => None,
            },
            Direct::MapHas | Direct::SetHas => {
                let kind = if direct == Direct::MapHas { MAP_STORE } else { SET_STORE };
                match self.store_of(pool, target, kind)? {
                    Some(store) => Some(Val::bool(self.collection_has(pool, store, arg(0))?)),
                    None => None,
                }
            }
            Direct::MapSet | Direct::SetAdd => {
                let (kind, value) = if direct == Direct::MapSet { (MAP_STORE, arg(1)) } else { (SET_STORE, arg(0)) };
                match self.store_of(pool, target, kind)? {
                    Some(store) => {
                        self.collection_set(pool, store, arg(0), value)?;
                        Some(target)
                    }
                    None => None,
                }
            }
            _ => None,
        })
    }

    /// `target.f(...args)` for the function `direct` stands for. `None`, with nothing
    /// done, when only the prelude's function can tell.
    #[inline(always)]
    fn direct_call(&mut self, pool: Pool<'_>, direct: Direct, target: Val, args: &[Val]) -> Result<Option<Val>, RunError> {
        let arg = |i: usize| args.get(i).copied().unwrap_or(Val::UNDEFINED);
        Ok(match direct {
            // Deleting from a collection nothing was asked of yet.
            Direct::MapDelete if self.awaits_store(target, true) => Some(Val::FALSE),
            Direct::SetDelete if self.awaits_store(target, false) => Some(Val::FALSE),
            Direct::ArrayIsArray
                | Direct::HasOwnProperty
                | Direct::OfArray(_)
                | Direct::OfString(_)
                | Direct::Substring
                | Direct::StartsWith
                | Direct::EndsWith
                | Direct::CharAt
                | Direct::CharCodeAt
                | Direct::CodePointAt
                | Direct::MapGet
                | Direct::MapHas
                | Direct::MapSet
                | Direct::SetHas
                | Direct::SetAdd => return self.quick_call(pool, direct, target, args),
            Direct::RegExpExec | Direct::RegExpTest | Direct::StringMatch => {
                return self.regexp_call(pool, direct, target, args);
            }
            Direct::StringReplace => return self.replace_call(pool, target, args, false),
            Direct::StringReplaceAll => return self.replace_call(pool, target, args, true),
            // One that is not a pattern is the prelude's to throw.
            Direct::RegExpLiteral => {
                let literal = self.regexp_literal(pool, self.intrinsics[PLAIN_REGEXP], arg(0), arg(1))?;
                matches!(literal.unpack(), V::Object(_)).then_some(literal)
            }
            Direct::StringSplit => {
                let limit = match arg(1).unpack() {
                    V::Undefined => u32::MAX,
                    V::Num(n) => native::to_uint32(n),
                    _ => return Ok(None),
                };
                match (target.unpack(), arg(0).unpack()) {
                    (V::Str(_), V::Undefined) => {
                        if limit == 0 {
                            Some(self.new_array(std::iter::empty())?)
                        } else {
                            Some(self.new_array(std::iter::once(target))?)
                        }
                    }
                    (V::Str(text), V::Str(separator)) => {
                        let cacheable = arg(1) == Val::UNDEFINED
                            && !matches!(text, S::Heap { .. })
                            && !matches!(separator, S::Heap { .. });
                        if cacheable && let Some(slot) = self.split_cache.find(target, arg(0)) {
                            let parts = self.split_cache.take_parts(slot);
                            let out = self.new_array(parts.iter().copied());
                            self.split_cache.restore_parts(slot, parts);
                            Some(out?)
                        } else {
                            let out = self.split(pool, text, Some(separator), limit as usize)?;
                            if cacheable && let V::Array(index) = out.unpack() {
                                let rec = self.arrays.items[index as usize];
                                let start = rec.start as usize;
                                let len = rec.len as usize;
                                self.split_cache.store(target, arg(0), &self.slots.data[start..start + len]);
                            }
                            Some(out)
                        }
                    }
                    (V::Str(_), V::Object(_)) => self.split_regexp(pool, target, arg(0), limit)?,
                    _ => None,
                }
            }
            Direct::MatchAll => self.match_all(pool, target, arg(0))?,
            Direct::MatchAllNext => self.match_iterator_next(pool, target)?,
            Direct::StringSearch => self.search_regexp(pool, target, arg(0))?,
            Direct::PadStart => return self.pad_string(pool, target, arg(0), arg(1), true),
            Direct::PadEnd => return self.pad_string(pool, target, arg(0), arg(1), false),
            Direct::StringRepeat => return self.repeat_string(pool, target, arg(0)),
            Direct::FromCharCode => self.from_codes(args, |code| Some(native::to_uint32(code) & 0xffff))?,
            Direct::FromCodePoint => self.from_codes(args, |code| {
                let point = code as u32;
                (point <= 0x10ffff && f64::from(point) == code).then_some(point)
            })?,
            Direct::DateNow => Some(self.date_now()),
            Direct::DateGetTime => self.date_value(target),
            Direct::DateToISOString => match self.date_value(target).and_then(Val::as_num) {
                Some(time) if time.is_finite() => Some(self.alloc_bytes(super::date::iso_text(time).as_bytes())?),
                _ => None,
            },
            Direct::DateLocal(field) => match self.date_value(target).and_then(Val::as_num) {
                Some(time) => Some(Val::num(self.local_field(time, field))),
                None => None,
            },
            Direct::DateUtcOf => number_fields(args).map(|(fields, len)| Val::num(self.time_of(&fields[..len], false))),
            Direct::DateUtc(field) => self.date_value(target).and_then(Val::as_num).map(|t| Val::num(super::date::utc_field(t, field))),
            Direct::DateSet { first, local } => self.set_date(target, usize::from(first), args, local),
            Direct::NumberIsInteger { safe } => Some(Val::bool(arg(0).as_num().is_some_and(|n| {
                n.is_finite() && n.trunc() == n && (!safe || n.abs() <= 9_007_199_254_740_991.0)
            }))),
            Direct::ReturnThis => Some(target),
            Direct::TypedLength => self.typed_array(target).map(|(view, _)| Val::num(f64::from(view.length))),
            Direct::TypedByteLength => self.typed_array(target).map(|(view, kind)| Val::num((view.length as usize * kind.size()) as f64)),
            Direct::TypedByteOffset => self.typed_array(target).map(|(view, _)| {
                Val::num(if self.view_out_of_bounds(&view) { 0.0 } else { f64::from(view.offset) })
            }),
            Direct::TypedBuffer => {
                let view = self.typed_array(target).map(|(view, _)| view.buffer);
                self.view_show(target);
                view
            }
            Direct::BufferTransfer if arg(0) == Val::UNDEFINED => self.buffer_move(pool, target)?,
            Direct::BufferTransfer => None,
            Direct::BufferByteLength => (!self.is_shared_buffer(target))
                .then(|| self.buffer_len(target))
                .flatten()
                .map(|len| Val::num(len as f64)),
            // `Array(n)` without `new`, which has no receiver. `new` is not done here.
            Direct::NewArray if target == Val::UNDEFINED && !self.construct_call && self.constructing.is_none() => self.array_of(args)?,
            Direct::NewArray | Direct::NewRegExp | Direct::NewDate | Direct::NewPromise | Direct::NewProxy | Direct::NewMap | Direct::NewSet | Direct::NewWeakMap | Direct::NewWeakSet | Direct::NewWeakRef | Direct::NewTyped(_) => None,
            // `Vm::make_call` does these.
            Direct::Call
            | Direct::Uncurried
            | Direct::Apply
            | Direct::ReflectApply
            | Direct::Bound
            | Direct::CallProxy
            | Direct::Each(_)
            | Direct::SortItems
            | Direct::Body
            | Direct::PromiseResolveFn
            | Direct::PromiseRejectFn
            | Direct::PromiseWithResolvers
            | Direct::GeneratorNext => None,
            Direct::ArgumentsObject => Some(self.arguments_object(pool, self.intrinsics[PLAIN_ARGUMENTS], arg(0))?),
            Direct::MappedArgumentsObject => {
                let made = self.arguments_object(pool, self.intrinsics[MAPPED_ARGUMENTS], arg(0))?;
                // `callee`: the template's second property, after `length`.
                if let V::Object(index) = made.unpack() {
                    let start = self.object(index)?.start;
                    self.slots.data[start as usize + 1] = arg(1);
                }
                Some(made)
            }
            Direct::StringOf => self.primitive_text(pool, arg(0))?,
            Direct::TemplatePart => match arg(0).unpack() {
                V::Str(_) | V::Num(_) | V::Bool(_) | V::Undefined | V::Null => Some(arg(0)),
                V::Array(_) => self.array_text(pool, arg(0)),
                _ => None,
            },
            Direct::ArrayToString => self.array_text(pool, target),
            Direct::StringCall if self.construct_call => None,
            Direct::StringCall if args.is_empty() => Some(Val::str(crate::value::EMPTY)),
            Direct::StringCall => match args[0].unpack() {
                V::BigInt(_) => {
                    let text = self.bigint_units(args[0], 10).unwrap_or_default();
                    Some(self.alloc_str(&text)?)
                }
                V::Symbol(_) => {
                    let desc = self.symbol_description(args[0]);
                    let mut out: Vec<u16> = "Symbol(".encode_utf16().collect();
                    if let V::Str(s) = desc.unpack() {
                        units(pool, self, s).append_to(&mut out);
                    }
                    out.push(u16::from(b')'));
                    Some(self.alloc_str(&out)?)
                }
                _ => self.primitive_text(pool, args[0])?,
            },
            Direct::NumberCall if self.construct_call => None,
            Direct::NumberCall if args.is_empty() => Some(Val::int(0)),
            Direct::NumberCall => match args[0].unpack() {
                V::Num(_) => Some(args[0]),
                V::Str(_) | V::Bool(_) | V::Null | V::Undefined => {
                    Some(Val::num_canonical(to_number(pool, self, args[0])?))
                }
                V::BigInt(_) => Some(Val::num_canonical(self.bigint_number(args[0]).unwrap_or(f64::NAN))),
                V::Array(_) => match self.array_text(pool, args[0]) {
                    Some(text) => Some(Val::num_canonical(to_number(pool, self, text)?)),
                    None => None,
                },
                V::Object(_) => self.plain_date_number(pool, args[0]),
                _ => None,
            },
            Direct::BigIntCall if self.construct_call => None,
            Direct::BigIntCall => self.bigint_from(pool, arg(0), true),
            Direct::BigIntAsN { signed } => match (arg(0).as_num(), arg(1).unpack()) {
                (Some(bits), V::BigInt(_)) if (0.0..=9007199254740991.0).contains(&bits) => {
                    Some(self.bigint_as_n(bits as u64, arg(1), signed)?)
                }
                _ => None,
            },
            Direct::BooleanCall if self.construct_call => None,
            Direct::BooleanCall => Some(Val::bool(arg(0).truthy())),
            Direct::ObjectCall if self.construct_call => None,
            Direct::ObjectCall => match arg(0).unpack() {
                V::Object(_) | V::Array(_) | V::Fn(_) | V::Closure(_) => Some(args[0]),
                _ => None,
            },
            Direct::ParseInt => {
                let radix = match arg(1).unpack() {
                    V::Undefined => 0,
                    V::Num(radix) => native::to_uint32(radix) as i32,
                    _ => return Ok(None),
                };
                match arg(0).unpack() {
                    // Written with all its digits, up to a point or the end.
                    V::Num(n) if matches!(radix, 0 | 10) && (n == 0.0 || (1e-6..1e21).contains(&n.abs())) => {
                        Some(Val::num_canonical(if n == 0.0 { 0.0 } else { n.trunc() }))
                    }
                    V::Str(text) => Some(Val::num_canonical(match units(pool, self, text).view() {
                        View::One(text) => native::parse_int(text, radix),
                        View::Two(text) => native::parse_int(text, radix),
                    })),
                    _ => None,
                }
            }
            Direct::ParseFloat => match arg(0).unpack() {
                V::Num(n) => Some(Val::num_canonical(n + 0.0)),
                V::Str(text) => Some(Val::num_canonical(match units(pool, self, text).view() {
                    View::One(text) => native::parse_float(text),
                    View::Two(text) => native::parse_float(text),
                })),
                _ => None,
            },
            Direct::NumberToString => match (target.unpack(), arg(0).unpack()) {
                (V::Num(n), V::Undefined | V::Num(10.0)) => Some(self.number_text(n)?),
                (V::Num(n), V::Num(radix)) if (2.0..37.0).contains(&radix) => {
                    Some(self.alloc_bytes(native::radix_string(n, radix as u32).as_bytes())?)
                }
                _ => None,
            },
            Direct::BigIntToString => match (target.unpack(), arg(0).unpack()) {
                (V::BigInt(_), V::Undefined) => match self.wide(target) {
                    Some(n) => Some(self.alloc_bytes(n.to_string().as_bytes())?),
                    None => None,
                },
                _ => None,
            },
            Direct::NumberToFixed => match (target.unpack(), arg(0).unpack()) {
                (V::Num(n), V::Undefined) => Some(self.alloc_bytes(native::to_fixed(n, 0).as_bytes())?),
                (V::Num(n), V::Num(digits)) if (0.0..101.0).contains(&digits) => {
                    Some(self.alloc_bytes(native::to_fixed(n, digits as usize).as_bytes())?)
                }
                _ => None,
            },
            Direct::JsonStringify => {
                let (value, replacer, space) = (arg(0), arg(1), arg(2));
                if matches!(space.unpack(), V::Object(_) | V::Array(_) | V::Fn(_) | V::Closure(_)) {
                    return Ok(None);
                }
                match replacer.unpack() {
                    V::Undefined | V::Null => {}
                    V::Array(index) => {
                        let rec = self.array(index)?;
                        if rec.props != NO_OBJECT
                            || rec.flags & !(super::INTEGRITY | HOLEY) != 0
                            || rec.len > 64
                            || !self.elements(index).iter().all(|item| matches!(item.unpack(), V::Str(_) | V::Num(_)))
                        {
                            return Ok(None);
                        }
                    }
                    _ => return Ok(None),
                }
                match value.unpack() {
                    V::Undefined | V::Symbol(_) => Some(Val::UNDEFINED),
                    V::Null => Some(self.alloc_bytes(b"null")?),
                    V::Bool(b) => Some(self.alloc_bytes(if b { b"true" } else { b"false" })?),
                    V::Num(n) if n.is_finite() => Some(self.number_text(n)?),
                    V::Num(_) => Some(self.alloc_bytes(b"null")?),
                    V::Str(_) => Some(self.json_quote(pool, value)?),
                    V::Object(_) | V::Array(_) => self.json_plain(pool, value, replacer, space)?,
                    _ => None,
                }
            }
            Direct::PromiseThen
            | Direct::PromiseCatch
            | Direct::PromiseResolve
            | Direct::PromiseAll
            | Direct::PromiseAllSettled
            | Direct::PromiseRace
            | Direct::PromiseFinally => return self.promise_call(pool, direct, target, [arg(0), arg(1)]),
            Direct::ArrayNext => self.array_step(target)?,
            Direct::StringNext => self.string_step(pool, target)?,
            Direct::MapNext => self.collection_step(pool, target, 2)?,
            Direct::SetNext => self.collection_step(pool, target, 1)?,
            Direct::GetIterator => self.iterates_itself(arg(0)).then_some(arg(0)),
            Direct::PlainIterable => self.plain_iterable(pool, arg(0), arg(1))?,
            Direct::ObjectHasOwn => self.has_own(pool, arg(0), arg(1))?,
            Direct::ObjectKeys => match arg(0).unpack() {
                V::Object(_) | V::Array(_) if self.proxy_id(arg(0)).is_none() => {
                    Some(self.keys_array(pool, arg(0))?)
                }
                _ => None,
            },
            Direct::ObjectFromEntries => self.from_entries(pool, arg(0))?,
            Direct::MathOfNumbers(id) => native::math_of_numbers(id, args).map(Val::num),
            Direct::Math(id) => {
                let two = matches!(id, native::id::ATAN2 | native::id::IMUL | native::id::POW);
                // A primitive that has a number; objects may run code, and the rest throw.
                let number = |value: Val| match value.unpack() {
                    V::Num(number) => Ok(Some(number)),
                    V::Str(_) | V::Bool(_) | V::Null | V::Undefined => to_number(pool, self, value).map(Some),
                    _ => Ok(None),
                };
                match (number(arg(0))?, if two { number(arg(1))? } else { Some(f64::NAN) }) {
                    (Some(x), Some(y)) => Some(Val::num(native::math(id, x, y))),
                    _ => None,
                }
            }
            // `Array.from(iterable)`, called on `Array` itself and without a function.
            Direct::ArrayFrom if target == self.intrinsics[ARRAY] && arg(1) == Val::UNDEFINED => match self.plain_elements(pool, arg(0))? {
                Some(elements) => Some(self.new_array(elements.into_iter())?),
                None => match self.plain_iterable(pool, arg(0), Val::UNDEFINED)? {
                    Some(array) => Some(array),
                    None => match self.plain_array_like_len(pool, arg(0))? {
                        Some(len) => Some(self.new_array((0..len).map(|_| Val::UNDEFINED))?),
                        None => None,
                    },
                },
            },
            Direct::ArrayFrom => None,
            Direct::MapValues => return self.builtin_collection_iterator(pool, target, false, 1),
            Direct::MapKeys => return self.builtin_collection_iterator(pool, target, false, 0),
            Direct::MapEntries => return self.builtin_collection_iterator(pool, target, false, 2),
            Direct::SetValues => return self.builtin_collection_iterator(pool, target, true, 1),
            Direct::SetEntries => return self.builtin_collection_iterator(pool, target, true, 2),
            Direct::ArrayValues => self.builtin_array_iterator(target, 0),
            Direct::ArrayKeys => self.builtin_array_iterator(target, 1),
            Direct::ArrayEntries => self.builtin_array_iterator(target, 2),
            Direct::ObjectItems(entries) => self.object_items(pool, arg(0), entries)?,
            Direct::ObjectAssign => self.assign(pool, args)?,
            Direct::DefineProperty => self.define_new(pool, arg(0), arg(1), arg(2))?,
            Direct::ObjectFreeze => match arg(0).unpack() {
                V::Object(_) | V::Array(_) | V::Fn(_) | V::Closure(_)
                    if self.proxy_id(arg(0)).is_none()
                        && self.typed_array(arg(0)).is_none()
                        // Its lazy properties load first.
                        && arg(0) != self.intrinsics[GLOBAL_OBJECT] =>
                {
                    self.restrict(pool, arg(0), 3)?;
                    Some(arg(0))
                }
                _ => None,
            },
            Direct::ArrayConcat => self.joined_parts(pool, target, args)?,
            Direct::ArrayFlat => self.array_flat(target, arg(0))?,
            Direct::ArrayFill => self.array_fill(pool, target, args)?,
            Direct::ArrayReverse => match self.plain_items(target) {
                Some(index) => {
                    let rec = self.array(index)?;
                    self.slots.data[rec.start as usize..][..rec.len as usize].reverse();
                    Some(target)
                }
                None => None,
            },
            Direct::ArrayToReversed => match self.plain_items(target) {
                Some(index) => {
                    let mut items = self.elements(index).to_vec();
                    items.reverse();
                    Some(self.new_array(items.into_iter())?)
                }
                None => None,
            },
            Direct::ArrayWith => self.array_with(target, arg(0), arg(1))?,
            Direct::ArraySplice => self.array_splice(pool, target, args)?,
            Direct::ArrayToSpliced => self.array_to_spliced(pool, target, args)?,
            Direct::ObjectToString => match target.unpack() {
                V::Object(_) | V::Array(_) => self.object_tag(pool, target)?,
                _ => None,
            },
            Direct::Bind => self.bind_function(pool, target, args)?,
            Direct::EncodeUri { component } => self.uri_encode(pool, arg(0), component)?,
            Direct::DecodeUri { component } => self.uri_decode(pool, arg(0), component)?,
            Direct::SetOp(op) => self.direct_set_op(pool, op, target, arg(0))?,
            Direct::DataViewGet(kind) => self.direct_data_view_get(target, kind, arg(0), arg(1)),
            Direct::DataViewSet(kind) => self.direct_data_view_set(target, kind, arg(0), arg(1), arg(2)),
            Direct::TypedSet => return self.direct_typed_set(pool, target, arg(0), arg(1)),
            Direct::ArrayLastIndexOf => return self.array_search(pool, target, args, 2),
            Direct::GetOwnPropertyDescriptor => self.direct_own_descriptor(pool, arg(0), arg(1))?,
            Direct::GetOwnPropertyDescriptors => self.direct_own_descriptors(pool, arg(0))?,
            Direct::StringLastIndexOf => self.string_last_index_of(pool, target, args)?,
            Direct::WeakRefDeref => match self.store_of(pool, target, WEAK_REF_TARGET)? {
                Some(store) => Some(self.weak_get(store)?),
                None => None,
            },
            Direct::SymbolCall if self.construct_call => None,
            Direct::SymbolCall => {
                let desc = match arg(0).unpack() {
                    V::Undefined => Val::UNDEFINED,
                    V::Str(_) => arg(0),
                    V::BigInt(_) => {
                        let text = self.bigint_units(arg(0), 10).unwrap_or_default();
                        self.alloc_str(&text)?
                    }
                    _ => match self.primitive_text(pool, arg(0))? {
                        Some(text) => text,
                        None => return Ok(None),
                    },
                };
                Some(self.new_symbol(pool, desc)?)
            }
            Direct::ArrayUnshift => self.array_unshift(target, args)?,
            Direct::ArrayShift => self.array_shift(target)?,
            Direct::ReflectGet => self.direct_reflect_get(pool, args)?,
            Direct::ReflectSet => self.direct_reflect_set(pool, args)?,
            Direct::ReflectHas => self.direct_reflect_has(pool, args)?,
            Direct::ReflectOwnKeys => self.direct_reflect_own_keys(pool, arg(0))?,
            Direct::ReflectGetPrototypeOf => self.direct_reflect_get_prototype_of(pool, arg(0))?,
            Direct::TypedFill => return self.direct_typed_fill(pool, target, args),
            Direct::TypedSlice => return self.direct_typed_slice(pool, target, args),
            Direct::TypedSubarray => return self.direct_typed_subarray(pool, target, args),
            Direct::ObjectCreate => {
                if arg(1) != Val::UNDEFINED {
                    return Ok(None);
                }
                let proto = arg(0);
                if proto == Val::NULL {
                    Some(self.new_object_proto(Val::NULL)?)
                } else if matches!(proto.unpack(), V::Object(_) | V::Array(_) | V::Fn(_) | V::Closure(_)) {
                    let proto = self.prototype_object(pool, proto)?;
                    Some(self.new_object_proto(proto)?)
                } else {
                    None
                }
            }
            Direct::ObjectIs => Some(Val::bool(self.same_value(pool, arg(0), arg(1)))),
            Direct::ObjectGetPrototypeOf => {
                let target = arg(0);
                if matches!(target.unpack(), V::Undefined | V::Null | V::Uninit | V::Cell(_))
                    || self.proxy_id(target).is_some()
                {
                    return Ok(None);
                }
                Some(self.prototype_of(pool, target)?)
            }
            Direct::ObjectGetOwnPropertySymbols => {
                let target = arg(0);
                if !matches!(target.unpack(), V::Object(_) | V::Array(_) | V::Fn(_) | V::Closure(_))
                    || self.proxy_id(target).is_some()
                {
                    return Ok(None);
                }
                if let V::Object(index) = target.unpack() {
                    let shape = self.object(index)?.shape;
                    if self.shapes.listing(shape).as_ref().is_some_and(|listing| listing.plain) {
                        return self.new_array(std::iter::empty()).map(Some);
                    }
                }
                let symbols = self.own_symbols(pool, target)?;
                Some(self.new_array(symbols.into_iter())?)
            }
            Direct::PropertyIsEnumerable => self.property_is_enumerable(pool, target, arg(0))?,
            Direct::FunctionHasInstance => self.direct_has_instance(target, arg(0))?,
            Direct::GetProxyDetails => self.proxy_id(arg(0)).is_none().then_some(Val::UNDEFINED),
            Direct::GetOwnNonIndexProperties => self.direct_own_non_index_properties(pool, arg(0), arg(1))?,
            Direct::HasSlot(which) => self.direct_has_slot(arg(0), usize::from(which)),
            Direct::BufferEquals => self.direct_buffer_equals(target, arg(0)),
            Direct::BufferCopy => self.direct_buffer_copy(pool, target, args),
            Direct::BufferConcat => return self.direct_buffer_concat(pool, args),
            Direct::LocaleCompare => match (target.unpack(), arg(0).unpack(), arg(1).unpack(), arg(2).unpack()) {
                (V::Str(_), V::Str(_), V::Undefined, V::Undefined) => Some(self.collate(pool, target, arg(0), 0)?),
                _ => None,
            },
            Direct::ToLowerCase | Direct::ToUpperCase => match target.unpack() {
                V::Str(_) => Some(native::change_case(self, pool, target, direct == Direct::ToUpperCase)?),
                _ => None,
            },
            // Nothing is in a new one: these need not make its store.
            Direct::MapSize | Direct::SetSize if self.awaits_store(target, direct == Direct::MapSize) => Some(Val::num(0.0)),
            Direct::MapSize | Direct::SetSize => {
                let kind = if direct == Direct::MapSize { MAP_STORE } else { SET_STORE };
                match self.store_of(pool, target, kind)? {
                    Some(store) => Some(Val::num(f64::from(self.collection_size(store)?))),
                    None => None,
                }
            }
            Direct::MapDelete | Direct::SetDelete => {
                let kind = if direct == Direct::MapDelete { MAP_STORE } else { SET_STORE };
                match self.store_of(pool, target, kind)? {
                    Some(store) => Some(Val::bool(self.collection_delete(pool, store, arg(0))?)),
                    None => None,
                }
            }
            Direct::WeakMapGet => match self.store_of(pool, target, WEAK_MAP_STORE)? {
                Some(store) => Some(self.collection_get(pool, store, arg(0))?),
                None => None,
            },
            Direct::WeakMapHas | Direct::WeakSetHas => {
                let kind = if direct == Direct::WeakMapHas { WEAK_MAP_STORE } else { WEAK_SET_STORE };
                match self.store_of(pool, target, kind)? {
                    Some(store) => Some(Val::bool(self.collection_has(pool, store, arg(0))?)),
                    None => None,
                }
            }
            Direct::WeakMapDelete | Direct::WeakSetDelete => {
                let kind = if direct == Direct::WeakMapDelete { WEAK_MAP_STORE } else { WEAK_SET_STORE };
                match self.store_of(pool, target, kind)? {
                    Some(store) => Some(Val::bool(self.collection_delete(pool, store, arg(0))?)),
                    None => None,
                }
            }
            Direct::WeakMapSet | Direct::WeakSetAdd => {
                let key = arg(0);
                if !matches!(key.unpack(), V::Object(_) | V::Array(_) | V::Fn(_) | V::Closure(_)) {
                    return Ok(None);
                }
                let (kind, value) = if direct == Direct::WeakMapSet { (WEAK_MAP_STORE, arg(1)) } else { (WEAK_SET_STORE, key) };
                match self.store_of(pool, target, kind)? {
                    Some(store) => {
                        self.collection_set(pool, store, key, value)?;
                        Some(target)
                    }
                    None => None,
                }
            }
        })
    }

    /// `ToString` of primitives (except symbols/BigInts) and plain arrays, shared by
    /// `Direct::StringOf` and `Direct::StringCall`.
    pub(crate) fn primitive_text(&mut self, pool: Pool<'_>, value: Val) -> Result<Option<Val>, RunError> {
        Ok(match value.unpack() {
            V::Str(_) => Some(value),
            V::Num(n) => Some(self.number_text(n)?),
            V::Bool(b) => Some(self.alloc_bytes(if b { b"true" } else { b"false" })?),
            V::Undefined => Some(self.alloc_bytes(b"undefined")?),
            V::Null => Some(self.alloc_bytes(b"null")?),
            V::Array(_) => self.array_text(pool, value),
            _ => None,
        })
    }

    /// Whether spreading `value` is copying a plain array by index: it iterates plainly,
    /// has no index accessor and no real hole. The same test `plain_elements` uses.
    pub(crate) fn spreads_plainly(&mut self, pool: Pool<'_>, value: Val) -> Result<bool, RunError> {
        let V::Array(index) = value.unpack() else {
            return Ok(false);
        };
        let flags = self.array(index)?.flags;
        if flags & INDEX_PROPS != 0 || flags & HOLEY != 0 && self.elements(index).contains(&Val::HOLE) {
            return Ok(false);
        }
        self.iterates_plainly(pool, value)
    }

    /// Whether `value` is a plain `{ length }` object with `Object.prototype`, no proxy
    /// or host data, only the data property `length`, and no indices on prototypes.
    pub(crate) fn is_plain_array_like(&mut self, value: Val) -> bool {
        if self.proto_indices {
            return false;
        }
        let V::Object(index) = value.unpack() else {
            return false;
        };
        let Some(rec) = self.objects.get(index) else {
            return false;
        };
        !rec.is_proxy()
            && !rec.is_host()
            && self.shapes.len(rec.shape) == 1
            && self.shapes.property(rec.shape, LENGTH).is_some_and(|(_, flags)| flags & shape::ACCESSOR == 0)
            && Val::object(self.shapes.proto(rec.shape)) == self.intrinsics[OBJECT_PROTO]
    }

    /// The length of a plain `{ length: n }` source for `Array.from`, when `Symbol.iterator`
    /// is nullish and `n` is an integer in `0..=1<<20`.
    pub(crate) fn plain_array_like_len(&mut self, pool: Pool<'_>, value: Val) -> Result<Option<u32>, RunError> {
        if !self.is_plain_array_like(value) || self.intrinsics[ITERATOR_SYMBOL] == Val::UNDEFINED {
            return Ok(None);
        }
        let iterator = self.key(pool, self.intrinsics[ITERATOR_SYMBOL])?;
        let Some(iter_prop) = self.data_get(value, iterator) else {
            return Ok(None);
        };
        if !matches!(iter_prop.unpack(), V::Undefined | V::Null) {
            return Ok(None);
        }
        let V::Object(index) = value.unpack() else {
            return Ok(None);
        };
        let rec = self.object(index)?;
        let Some((slot, _)) = self.shapes.property(rec.shape, LENGTH) else {
            return Ok(None);
        };
        let Some(n) = self.slots.data[(rec.start + slot) as usize].as_num() else {
            return Ok(None);
        };
        if n.fract() != 0.0 || !(0.0..=f64::from(1u32 << 20)).contains(&n) {
            return Ok(None);
        }
        Ok(Some(n as u32))
    }

    /// What iterating `value` gives, when it is an array without holes and nothing about
    /// iterating arrays was changed.
    pub(super) fn plain_elements(&mut self, pool: Pool<'_>, value: Val) -> Result<Option<Vec<Val>>, RunError> {
        if !self.spreads_plainly(pool, value)? {
            return Ok(None);
        }
        let V::Array(index) = value.unpack() else {
            return Ok(None);
        };
        Ok(Some(self.elements(index).to_vec()))
    }

    /// Whether array `value` may have an element beyond its length: a prototype's. Its
    /// iterator stops before that.
    pub(crate) fn reads_past_its_end(&self, value: Val) -> bool {
        self.proto_indices || value.as_array().and_then(|index| self.arrays.get(index)).is_some_and(|rec| rec.flags & CUSTOM_PROTO != 0)
    }

    /// Whether `value` is an array whose iterator is the one the prelude defines, with its
    /// `next` and no `return`: iterating it is reading it by index.
    pub(crate) fn iterates_plainly(&mut self, pool: Pool<'_>, value: Val) -> Result<bool, RunError> {
        let V::Array(index) = value.unpack() else {
            return Ok(false);
        };
        let rec = self.array(index)?;
        // Without the prelude, or before its end: nothing to change.
        if self.intrinsics[ARRAY_VALUES] == Val::UNDEFINED {
            return Ok(true);
        }
        if !self.array_iteration_holds() && !self.check_array_iteration(pool)? {
            return Ok(false);
        }
        if rec.props == NO_OBJECT {
            return Ok(true);
        }
        let iterator = self.key(pool, self.intrinsics[ITERATOR_SYMBOL])?;
        if rec.flags & CUSTOM_PROTO != 0 {
            return Ok(self.data_get(Val::object(rec.props), iterator) == Some(self.intrinsics[ARRAY_VALUES]));
        }
        let shape = self.object(rec.props)?.shape;
        Ok(self.shapes.property(shape, iterator).is_none())
    }

    /// Whether a `for...of` may read `value`, a typed array, by index: it is in bounds, and
    /// iterating it is the prelude's `values` all the way.
    pub(crate) fn typed_reads_by_index(&mut self, pool: Pool<'_>, value: Val) -> Result<bool, RunError> {
        let Some((view, _)) = self.typed_array(value) else {
            return Ok(false);
        };
        if self.view_out_of_bounds(&view) || self.intrinsics[ARRAY_VALUES] == Val::UNDEFINED {
            return Ok(false);
        }
        if !self.array_iteration_holds() && !self.check_array_iteration(pool)? {
            return Ok(false);
        }
        let iterator = self.key(pool, self.intrinsics[ITERATOR_SYMBOL])?;
        let values = self.element(self.intrinsics[TYPED_PROTOS], Val::int(TYPED_VALUES));
        let V::Object(mut holder) = value.unpack() else {
            return Ok(false);
        };
        while holder != shape::NO_PROTO {
            let rec = self.object(holder)?;
            if rec.is_proxy() {
                return Ok(false);
            }
            if self.shapes.property(rec.shape, iterator).is_some() {
                return Ok(values.is_some() && self.data_get(Val::object(holder), iterator) == values);
            }
            holder = self.shapes.proto(rec.shape);
        }
        Ok(false)
    }

    /// Whether `next` is what generators inherit.
    #[inline(always)]
    #[cfg_attr(not(feature = "threaded"), allow(dead_code))]
    pub(crate) fn is_generator_next(&self, next: Val) -> bool {
        next == self.intrinsics[GENERATOR_NEXT] && next != Val::UNDEFINED
    }

    /// `value[Symbol.iterator]` when that is a function reading which runs nothing. `undefined`
    /// for all else, for what iterates itself, and for a `Map`'s and a `Set`'s own:
    /// `walkedStore` and `getIterator` know those.
    pub(crate) fn iterator_method(&mut self, value: Val) -> Val {
        let found = |this: &mut Self| {
            let symbol = this.intrinsic_symbol_atom(ITERATOR_SYMBOL)?;
            let rec = value.as_object().and_then(|index| this.objects.get(index)).copied().filter(|rec| !rec.is_proxy())?;
            let ic = this.find(rec.shape, symbol).ok().filter(|ic| ic.chain != Chain::NEVER && ic.shape & cache::GETTER == 0)?;
            this.found(&rec, ic)
        };
        match found(self) {
            Some(method) if matches!(method.unpack(), V::Fn(_) | V::Closure(_)) && ![ITERATOR_SELF, SET_VALUES, MAP_ENTRIES].iter().any(|&own| self.intrinsics[own] == method) => method,
            _ => Val::UNDEFINED,
        }
    }

    /// Whether `value` is an object that inherits `[Symbol.iterator]() { return this; }`, as
    /// generators do.
    fn iterates_itself(&mut self, value: Val) -> bool {
        let own = self.intrinsics[ITERATOR_SELF];
        let Some(symbol) = self.intrinsic_symbol_atom(ITERATOR_SYMBOL).filter(|_| own != Val::UNDEFINED) else {
            return false;
        };
        // What cannot be cached is left to the prelude: a proxy, whose structure says nothing
        // of its properties, and what has an array on its chain.
        let Some(rec) = value.as_object().and_then(|index| self.objects.get(index)).copied().filter(|rec| !rec.is_proxy()) else {
            return false;
        };
        match self.find(rec.shape, symbol) {
            Ok(ic) if ic.chain != Chain::NEVER && ic.shape & cache::GETTER == 0 => self.found(&rec, ic) == Some(own),
            _ => false,
        }
    }

    /// Whether `value` is surely an array that [Heap::spreads_plainly]: one with nothing of
    /// its own but its elements, while the last check of the iterators holds.
    #[inline]
    pub(crate) fn surely_spreads_plainly(&self, value: Val) -> bool {
        let V::Array(index) = value.unpack() else {
            return false;
        };
        let rec = &self.arrays.items[index as usize];
        rec.props == NO_OBJECT && rec.flags & (HOLEY | INDEX_PROPS | CUSTOM_PROTO) == 0 && self.array_iteration_holds()
    }

    /// Whether what [Heap::check_array_iteration] found is still so.
    #[inline]
    pub(crate) fn array_iteration_holds(&self) -> bool {
        let Some(known) = &self.array_iteration else {
            return false;
        };
        let same = known.objects.iter().all(|&(index, shape)| self.objects.items[index as usize].shape == shape);
        let slot = |object: usize, slot: u32| self.slots.data[(self.objects.items[known.objects[object].0 as usize].start + slot) as usize];
        same && slot(0, known.values) == self.intrinsics[ARRAY_VALUES] && slot(1, known.next) == self.intrinsics[ARRAY_ITERATOR_NEXT]
    }

    /// Whether arrays iterate as the prelude defines it, remembered by the structures of the
    /// objects that say so.
    #[cold]
    fn check_array_iteration(&mut self, pool: Pool<'_>) -> Result<bool, RunError> {
        self.array_iteration = None;
        let iterator = self.key(pool, self.intrinsics[ITERATOR_SYMBOL])?;
        let (V::Object(array), V::Object(made)) = (self.intrinsics[ARRAY_PROTO].unpack(), self.intrinsics[ARRAY_ITERATOR_PROTO].unpack()) else {
            return Ok(false);
        };
        // `%ArrayIteratorPrototype%`, `%IteratorPrototype%` and `Object.prototype`.
        let mut objects = [(array, self.object(array)?.shape); 4];
        let mut at = made;
        for object in &mut objects[1..] {
            if at == shape::NO_PROTO {
                return Ok(false);
            }
            let rec = self.object(at)?;
            if rec.is_proxy() || self.shapes.property(rec.shape, RETURN).is_some() {
                return Ok(false);
            }
            *object = (at, rec.shape);
            at = self.shapes.proto(rec.shape);
        }
        let values = self.shapes.property(objects[0].1, iterator);
        let next = self.shapes.property(objects[1].1, NEXT);
        let (Some((values, 0..=7)), Some((next, 0..=7)), shape::NO_PROTO) = (values, next, at) else {
            return Ok(false);
        };
        self.array_iteration = Some(ArrayIteration { objects, values, next });
        Ok(self.array_iteration_holds())
    }

    /// The store of `value` when it is a `Set` or `Map` whose iterator is the one the prelude
    /// defines, with its `next` and no `return`: iterating it is walking that store. It is
    /// pinned for that.
    pub(crate) fn walked_store(&mut self, pool: Pool<'_>, value: Val) -> Result<Option<Val>, RunError> {
        if self.set_iterates_plainly(pool, value)? {
            return self.pinned_store(pool, value, 1);
        }
        if self.map_iterates_plainly(pool, value)? {
            return self.pinned_store(pool, value, 2);
        }
        Ok(None)
    }

    /// Whether `value` is a `Set` whose iterator is the one the prelude defines, with its
    /// `next` and no `return`.
    fn set_iterates_plainly(&mut self, pool: Pool<'_>, value: Val) -> Result<bool, RunError> {
        Ok(self.plain_store(pool, value, SET_STORE, SET_VALUES, false)?.is_some())
    }

    /// Whether `value` is a `Map` whose iterator is the one the prelude defines, with its
    /// `next` and no `return`.
    fn map_iterates_plainly(&mut self, pool: Pool<'_>, value: Val) -> Result<bool, RunError> {
        Ok(self.plain_store(pool, value, MAP_STORE, MAP_ENTRIES, true)?.is_some())
    }

    /// The own store of `kind` of `value` when it iterates as the prelude defines that
    /// collection: `Symbol.iterator` is the data property `iterator`, and `next` is
    /// unpatched, with no `return` on the chain.
    fn plain_store(&mut self, pool: Pool<'_>, value: Val, kind: usize, iterator: usize, map: bool) -> Result<Option<Val>, RunError> {
        // An object made like the last: its structure says where the store is, and that the
        // iterator is the prototype's, which the iteration's own check reads.
        if let Some(rec) = value.as_object().and_then(|index| self.objects.get(index))
            && let Some((shape, slot)) = self.plain_shapes[usize::from(map)]
            && rec.shape == shape
            && !rec.is_proxy()
            && if map { self.map_iteration_holds() } else { self.set_iteration_holds() }
        {
            // One that nothing was added to has no store yet: `store_of` makes it.
            let store = self.slots.data[(rec.start + slot) as usize];
            if store != Val::NULL {
                return Ok(Some(store));
            }
        }
        let Some(store) = self.store_of(pool, value, kind)? else {
            return Ok(None);
        };
        // Without the prelude, or before its end: nothing to walk as that collection.
        if self.intrinsics[iterator] == Val::UNDEFINED {
            return Ok(None);
        }
        let holds = if map { self.map_iteration_holds() } else { self.set_iteration_holds() };
        if !holds && !self.check_collection_iteration(pool, map)? {
            return Ok(None);
        }
        let symbol = self.key(pool, self.intrinsics[ITERATOR_SYMBOL])?;
        if self.data_get(value, symbol) != Some(self.intrinsics[iterator]) {
            return Ok(None);
        }
        let slot = self.key(pool, self.intrinsics[kind])?;
        let shape = value.as_object().and_then(|index| self.objects.get(index)).map(|rec| rec.shape);
        // Only one that inherits the iterator from the collection's prototype: its own could be
        // written over without a new structure.
        if let Some(shape) = shape
            && self.shapes.proto(shape) == self.intrinsics[if map { MAP_PROTO } else { SET_PROTO }].as_object().unwrap_or(NO_OBJECT)
            && self.shapes.property(shape, symbol).is_none()
            && let Some((slot, _)) = self.shapes.property(shape, slot)
        {
            self.plain_shapes[usize::from(map)] = Some((shape, slot));
        }
        Ok(Some(store))
    }

    /// Whether what [Heap::check_collection_iteration] found for a `Set` is still so.
    #[inline]
    pub(super) fn set_iteration_holds(&self) -> bool {
        self.collection_iteration_holds(self.set_iteration.as_ref(), SET_VALUES, SET_ITERATOR_NEXT)
    }

    /// Whether what [Heap::check_collection_iteration] found for a `Map` is still so.
    #[inline]
    pub(super) fn map_iteration_holds(&self) -> bool {
        self.collection_iteration_holds(self.map_iteration.as_ref(), MAP_ENTRIES, MAP_ITERATOR_NEXT)
    }

    /// Whether `known` still describes the collection's iterator chain.
    #[inline]
    fn collection_iteration_holds(&self, known: Option<&CollectionIteration>, iterator: usize, next: usize) -> bool {
        let Some(known) = known else {
            return false;
        };
        let same = known.objects.iter().all(|&(index, shape)| self.objects.items[index as usize].shape == shape);
        let slot = |object: usize, slot: u32| self.slots.data[(self.objects.items[known.objects[object].0 as usize].start + slot) as usize];
        same && slot(0, known.values) == self.intrinsics[iterator] && slot(1, known.next) == self.intrinsics[next]
    }

    /// Whether sets or maps iterate as the prelude defines it, remembered by the
    /// structures of the objects that say so.
    #[cold]
    fn check_collection_iteration(&mut self, pool: Pool<'_>, map: bool) -> Result<bool, RunError> {
        if map {
            self.map_iteration = None;
        } else {
            self.set_iteration = None;
        }
        let (proto, made_proto) = if map {
            (MAP_PROTO, MAP_ITERATOR_PROTO)
        } else {
            (SET_PROTO, SET_ITERATOR_PROTO)
        };
        let Some(known) = self.iteration_chain(pool, proto, made_proto)? else {
            return Ok(false);
        };
        if map {
            self.map_iteration = Some(known);
            Ok(self.map_iteration_holds())
        } else {
            self.set_iteration = Some(known);
            Ok(self.set_iteration_holds())
        }
    }

    /// The prototype, its iterators' prototype and the two above that, when `next` is a
    /// data property and no `return` sits on that chain.
    fn iteration_chain(&mut self, pool: Pool<'_>, proto: usize, made_proto: usize) -> Result<Option<CollectionIteration>, RunError> {
        let iterator = self.key(pool, self.intrinsics[ITERATOR_SYMBOL])?;
        let (V::Object(collection), V::Object(made)) = (self.intrinsics[proto].unpack(), self.intrinsics[made_proto].unpack()) else {
            return Ok(None);
        };
        // The iterator prototype, `%IteratorPrototype%` and `Object.prototype`.
        let mut objects = [(collection, self.object(collection)?.shape); 4];
        let mut at = made;
        for object in &mut objects[1..] {
            if at == shape::NO_PROTO {
                return Ok(None);
            }
            let rec = self.object(at)?;
            if rec.is_proxy() || self.shapes.property(rec.shape, RETURN).is_some() {
                return Ok(None);
            }
            *object = (at, rec.shape);
            at = self.shapes.proto(rec.shape);
        }
        let values = self.shapes.property(objects[0].1, iterator);
        let next = self.shapes.property(objects[1].1, NEXT);
        let (Some((values, 0..=7)), Some((next, 0..=7)), shape::NO_PROTO) = (values, next, at) else {
            return Ok(None);
        };
        Ok(Some(CollectionIteration { objects, values, next }))
    }

    /// Whether what [Heap::check_string_iteration] found is still so.
    #[inline]
    fn string_iteration_holds(&self) -> bool {
        self.collection_iteration_holds(self.string_iteration.as_ref(), STRING_ITERATOR, STRING_ITERATOR_NEXT)
    }

    /// Whether strings iterate as the prelude defines it, remembered by the structures of
    /// the objects that say so.
    #[cold]
    fn check_string_iteration(&mut self, pool: Pool<'_>) -> Result<bool, RunError> {
        self.string_iteration = None;
        let Some(known) = self.iteration_chain(pool, STRING_PROTO, STRING_ITERATOR_PROTO)? else {
            return Ok(false);
        };
        self.string_iteration = Some(known);
        Ok(self.string_iteration_holds())
    }

    /// What spreading `value` gives when its iterator is the prelude's, or `None` when
    /// only the iterator protocol can tell. `count` is how many items to take, or
    /// `undefined` for the rest.
    /// A pattern's `count` elements are all there: past the end it finds `undefined`, not what a
    /// program gave `Array.prototype` there.
    pub(crate) fn plain_iterable(&mut self, pool: Pool<'_>, value: Val, count: Val) -> Result<Option<Val>, RunError> {
        let made = self.items_of(pool, value, count)?;
        if let Some(V::Array(index)) = made.map(|items| items.unpack()) {
            let missing = (count.as_num().unwrap_or(0.0) as u32).saturating_sub(self.array(index)?.len);
            for _ in 0..missing {
                self.append_elements(Val::array(index), &[Val::UNDEFINED])?;
            }
        }
        Ok(made)
    }

    fn items_of(&mut self, pool: Pool<'_>, value: Val, count: Val) -> Result<Option<Val>, RunError> {
        let limit = match count.unpack() {
            V::Undefined => None,
            _ => {
                let Some(n) = count.as_num() else {
                    return Ok(None);
                };
                if n < 0.0 || n.fract() != 0.0 {
                    return Ok(None);
                }
                Some(n as usize)
            }
        };
        if matches!(value.unpack(), V::Str(_)) {
            return self.plain_string_iterable(pool, value, limit);
        }
        // The prototype first: most of what comes here is a program's own iterator.
        let Some(proto) = self.ordinary_proto(value) else { return Ok(None) };
        if proto == self.intrinsics[SET_PROTO] {
            let Some(store) = self.plain_store(pool, value, SET_STORE, SET_VALUES, false)? else {
                return Ok(None);
            };
            return Ok(Some(self.collection_take(store, 2, 1, Val::num(0.0), limit)?.0));
        }
        if proto == self.intrinsics[MAP_PROTO] {
            let Some(store) = self.plain_store(pool, value, MAP_STORE, MAP_ENTRIES, true)? else {
                return Ok(None);
            };
            return Ok(Some(self.collection_take(store, 5, 2, Val::num(0.0), limit)?.0));
        }
        if proto == self.intrinsics[SET_ITERATOR_PROTO] || proto == self.intrinsics[MAP_ITERATOR_PROTO] {
            return self.plain_collection_iterator(pool, value, limit);
        }
        // All of what `matchAll` gave; a pattern that takes a few goes on to call `return`.
        if limit.is_none() && self.has_shape_of(value, self.intrinsics[super::PLAIN_MATCH_ITERATOR]) {
            return self.match_drain(pool, value);
        }
        Ok(None)
    }

    fn ordinary_proto(&self, value: Val) -> Option<Val> {
        let rec = self.objects.get(value.as_object()?)?;
        (!rec.is_proxy()).then(|| Val::object(self.shapes.proto(rec.shape)))
    }

    /// Whether `value` is an object whose prototype is intrinsic `proto`.
    fn inherits(&self, value: Val, proto: usize) -> bool {
        self.ordinary_proto(value) == Some(self.intrinsics[proto])
    }

    /// The rest of a `Set` or `Map` iterator whose `next`, `Symbol.iterator` and chain
    /// are the prelude's, with no own properties besides its state.
    fn plain_collection_iterator(&mut self, pool: Pool<'_>, value: Val, limit: Option<usize>) -> Result<Option<Val>, RunError> {
        let V::Object(index) = value.unpack() else {
            return Ok(None);
        };
        let rec = self.object(index)?;
        if rec.is_proxy() || self.shapes.len(rec.shape) != 3 || self.shapes.property(rec.shape, RETURN).is_some() {
            return Ok(None);
        }
        let (stride, next_fn) = if self.inherits(value, SET_ITERATOR_PROTO) {
            if !self.set_iteration_holds() && !self.check_collection_iteration(pool, false)? {
                return Ok(None);
            }
            (1, SET_ITERATOR_NEXT)
        } else if self.inherits(value, MAP_ITERATOR_PROTO) {
            if !self.map_iteration_holds() && !self.check_collection_iteration(pool, true)? {
                return Ok(None);
            }
            (2, MAP_ITERATOR_NEXT)
        } else {
            return Ok(None);
        };
        if !self.inherits(self.intrinsics[if stride == 1 { SET_ITERATOR_PROTO } else { MAP_ITERATOR_PROTO }], ITERATOR_PROTO) {
            return Ok(None);
        }
        if self.intrinsics[ITERATOR_SELF] == Val::UNDEFINED {
            return Ok(None);
        }
        let symbol = self.key(pool, self.intrinsics[ITERATOR_SYMBOL])?;
        if self.data_get(value, symbol) != Some(self.intrinsics[ITERATOR_SELF]) {
            return Ok(None);
        }
        if self.data_get(value, NEXT) != Some(self.intrinsics[next_fn]) {
            return Ok(None);
        }
        self.collection_drain(pool, value, stride, limit)
    }

    /// Whether iterating `value` is reading a string by index: one of units of a byte each,
    /// none of them half a character, while string iteration is the prelude's.
    pub(crate) fn text_reads_by_index(&mut self, pool: Pool<'_>, value: Val) -> Result<bool, RunError> {
        let V::Str(text) = value.unpack() else {
            return Ok(false);
        };
        let narrow = match text {
            S::Const(id) => super::is_narrow(pool.get(id)),
            _ => matches!(units(pool, self, text).view(), View::One(_)),
        };
        Ok(narrow
            && self.intrinsics[STRING_ITERATOR] != Val::UNDEFINED
            && (self.string_iteration_holds() || self.check_string_iteration(pool)?))
    }

    /// The code points of primitive string `value`, when string iteration is the prelude's.
    fn plain_string_iterable(&mut self, pool: Pool<'_>, value: Val, limit: Option<usize>) -> Result<Option<Val>, RunError> {
        if self.intrinsics[STRING_ITERATOR] == Val::UNDEFINED {
            return Ok(None);
        }
        if !self.string_iteration_holds() && !self.check_string_iteration(pool)? {
            return Ok(None);
        }
        let V::Str(s) = value.unpack() else {
            return Ok(None);
        };
        let text: Vec<u16> = {
            let units = units(pool, self, s);
            let take = match limit {
                Some(n) => n.saturating_mul(2).min(units.len()),
                None => units.len(),
            };
            (0..take).map(|i| units.get(i).unwrap_or(0)).collect()
        };
        let mut out = Vec::new();
        let mut i = 0;
        while i < text.len() {
            if limit == Some(out.len()) {
                break;
            }
            let first = text[i];
            let mut size = 1;
            if (0xd800..=0xdbff).contains(&first) && i + 1 < text.len() && (0xdc00..=0xdfff).contains(&text[i + 1]) {
                size = 2;
            }
            out.push(self.alloc_str(&text[i..i + size])?);
            i += size;
        }
        Ok(Some(self.new_array(out.into_iter())?))
    }

    /// `new callee(...args)` for the constructor `direct` stands for, `this` being the new
    /// object. False, with nothing done, when only the prelude's can tell.
    pub(crate) fn direct_construct(&mut self, pool: Pool<'_>, direct: Direct, this: Val, args: &[Val]) -> Result<bool, RunError> {
        match direct {
            Direct::NewRegExp => self.construct_regexp(pool, this, args),
            Direct::NewDate if self.made_like(this, self.intrinsics[PLAIN_DATE]) => {
                let time = match args {
                    [] => self.date_now(),
                    &[value] => match value.unpack() {
                        V::Num(_) => value,
                        V::Str(_) => self.date_parse(pool, value)?,
                        _ => match self.date_value(value) {
                            Some(time) => time,
                            None => return Ok(false),
                        },
                    },
                    _ => match number_fields(args) {
                        Some((fields, len)) => Val::num(self.time_of(&fields[..len], true)),
                        None => return Ok(false),
                    },
                };
                // TimeClip.
                let time = time.as_num().filter(|time| time.abs() <= 8.64e15).map_or(f64::NAN, |time| time.trunc() + 0.0);
                self.fill(this, self.intrinsics[PLAIN_DATE], &[Val::num(time)])
            }
            Direct::NewMap => self.construct_collection(pool, this, args, PLAIN_MAP, 2, Some(MAP_SET)),
            Direct::NewSet => self.construct_collection(pool, this, args, PLAIN_SET, 1, Some(SET_ADD)),
            Direct::NewWeakMap => self.construct_collection(pool, this, args, PLAIN_WEAK_MAP, 2, None),
            Direct::NewWeakSet => self.construct_collection(pool, this, args, PLAIN_WEAK_SET, 1, None),
            Direct::NewWeakRef => self.construct_weak_ref(this, args),
            Direct::NewProxy => {
                let (Some(index), &[target, handler, ..]) = (this.as_object(), args) else { return Ok(false) };
                if self.object(index)?.is_proxy()
                    || !self.constructing.is_some_and(|(object, _)| object == this)
                    || target.is_function()
                    || self.constructor(target).is_some()
                {
                    return Ok(false);
                }
                self.new_proxy(pool, target, handler, Some(index)).map(|_| true)
            }
            Direct::NewTyped(kind) => self.construct_typed(pool, this, args, kind),
            _ => Ok(false),
        }
    }

    /// What `new Array(...args)` gives for `this`, an object of `Array.prototype` itself,
    /// when the length is short enough never to be sparse. `None`, with nothing done,
    /// when only the prelude's constructor can tell: a subclass, or a length to refuse.
    pub(crate) fn plain_new_array(&mut self, pool: Pool<'_>, this: Val, args: &[Val]) -> Result<Option<Val>, RunError> {
        if self.prototype_of(pool, this)? != self.intrinsics[ARRAY_PROTO] {
            return Ok(None);
        }
        self.array_of(args)
    }

    /// The plain array `Array` makes of `args`. None for a length that is none, which the
    /// prelude throws for.
    fn array_of(&mut self, args: &[Val]) -> Result<Option<Val>, RunError> {
        let &[length] = args else { return self.new_array(args.iter().copied()).map(Some) };
        let Some(length) = length.as_num() else { return self.new_array(args.iter().copied()).map(Some) };
        if !(0.0..=f64::from(super::sparse::GAP)).contains(&length) || length.fract() != 0.0 {
            return Ok(None);
        }
        let length = length as usize;
        let (array, start) = self.new_array_room(length, 0)?;
        self.slots.data[start..start + length].fill(Val::HOLE);
        if let Some(index) = array.as_array()
            && length > 0
        {
            self.arrays.items[index as usize].flags |= HOLEY;
        }
        Ok(Some(array))
    }

    /// A typed array of `kind` from a length, or over a buffer it fits in, given as plain
    /// numbers. False, with nothing done, when only the prelude's constructor can tell.
    fn construct_typed(&mut self, pool: Pool<'_>, this: Val, args: &[Val], kind: u8) -> Result<bool, RunError> {
        let (Some(element), V::Object(_)) = (ElementKind::from_code(kind), this.unpack()) else {
            return Ok(false);
        };
        let size = element.size();
        let arg = |at: usize| args.get(at).copied().unwrap_or(Val::UNDEFINED);
        let index = |value: Val| value.as_num().filter(|n| (0.0..=f64::from(u32::MAX)).contains(n) && n.fract() == 0.0).map(|n| n as usize);
        let source = arg(0);
        if let Some(count) = if source == Val::UNDEFINED { Some(0) } else { index(source) } {
            // More than this and the prelude checks the length first.
            if count > (1 << 30) / size {
                return Ok(false);
            }
            let Some(buffer) = self.host_buffer(count * size, false)? else {
                return Ok(false);
            };
            self.view_make(this, kind, buffer, 0.0, count as f64, false)?;
            return Ok(true);
        }
        if let Some(total) = self.buffer_len(source) {
            if self.buffer_detached(source) != Some(false) {
                return Ok(false);
            }
            let Some(offset) = (if arg(1) == Val::UNDEFINED { Some(0) } else { index(arg(1)) }) else {
                return Ok(false);
            };
            if offset % size != 0 || offset > total {
                return Ok(false);
            }
            let count = if arg(2) == Val::UNDEFINED {
                // A view of a resizable buffer follows the buffer's length.
                let resizable = match self.intrinsic_weak_store(BUFFER_MAX_BYTES, WEAK_MAP_STORE)? {
                    Some(store) => self.collection_has(pool, store, source)?,
                    None => true,
                };
                if resizable || total % size != 0 {
                    return Ok(false);
                }
                (total - offset) / size
            } else {
                match index(arg(2)) {
                    Some(count) if count <= (total - offset) / size => count,
                    _ => return Ok(false),
                }
            };
            self.view_make(this, kind, source, offset as f64, count as f64, false)?;
            self.view_show(this);
            return Ok(true);
        }
        if self.spreads_plainly(pool, source)?
            && let V::Array(src) = source.unpack()
        {
            return self.construct_typed_from_array(pool, this, kind, element, src);
        }
        if self.typed_array(source).is_some() {
            return self.construct_typed_from_typed(this, kind, element, source);
        }
        Ok(false)
    }

    /// `new Map()`, `new Set()`, `new WeakMap()` or `new WeakSet()` with no entries,
    /// `new Set(array)` and `new Map(array)` when iterating the array and `adder` (`add`,
    /// `set`) are the prelude's, and a map's pairs are arrays with both their elements,
    /// and `new Set(set)` / `new Map(map)` copied from a source that iterates plainly.
    /// False, with nothing done, when only the prelude's constructor can tell.
    fn construct_collection(
        &mut self,
        pool: Pool<'_>,
        this: Val,
        args: &[Val],
        template: usize,
        stride: u32,
        adder: Option<usize>,
    ) -> Result<bool, RunError> {
        let made = self.intrinsics[template];
        if !self.made_like(this, made) {
            return Ok(false);
        }
        let V::Object(index) = this.unpack() else {
            return Ok(false);
        };
        if (self.object(index)?.capacity as usize) < 1 {
            return Ok(false);
        }
        let mut src_array = None;
        let mut copy_from = None;
        match args {
            [] => {}
            [value] if matches!(value.unpack(), V::Undefined | V::Null) => {}
            [value] if let Some(adder) = adder => {
                let name = if adder == SET_ADD { ADD } else { SET };
                if self.data_get(this, name) != Some(self.intrinsics[adder]) {
                    return Ok(false);
                }
                if self.spreads_plainly(pool, *value)? {
                    let V::Array(src) = value.unpack() else {
                        return Ok(false);
                    };
                    if stride == 2 && !self.elements(src).iter().all(|&item| self.pair(item).is_some()) {
                        return Ok(false);
                    }
                    src_array = Some(src);
                } else if let Some(source) = self.copyable_store(pool, *value, stride)? {
                    copy_from = Some(source);
                } else {
                    return Ok(false);
                }
            }
            _ => return Ok(false),
        }
        let store = if let Some(source) = copy_from {
            self.collection_copy(pool, source, stride)?
        } else if let Some(src) = src_array {
            let len = self.elements(src).len();
            let store = self.collection_new_with(stride, len)?;
            for i in 0..len {
                let item = self.elements(src)[i];
                let (key, value) = if stride == 2 { self.pair(item).unwrap_or((item, item)) } else { (item, item) };
                self.collection_set(pool, store, key, value)?;
            }
            store
        } else {
            // Only the weak collections have no plain way to add. The others wait (`store_at`).
            if adder.is_none() { self.weak_collection(stride)? } else { Val::NULL }
        };
        self.fill(this, made, &[store])
    }

    /// The store of `value` when `new Set(value)` or `new Map(value)` can copy it: an
    /// own store of the right kind, iterating as the prelude defines.
    fn copyable_store(&mut self, pool: Pool<'_>, value: Val, stride: u32) -> Result<Option<Val>, RunError> {
        if stride == 1 {
            self.plain_store(pool, value, SET_STORE, SET_VALUES, false)
        } else {
            self.plain_store(pool, value, MAP_STORE, MAP_ENTRIES, true)
        }
    }

    /// `Object.fromEntries(entries)` for a plain array of pair arrays whose keys are
    /// strings, numbers or symbols. `None`, with nothing done, otherwise. Properties
    /// are defined, so `"__proto__"` is an own key and a setter on the prototype is
    /// not called.
    fn from_entries(&mut self, pool: Pool<'_>, entries: Val) -> Result<Option<Val>, RunError> {
        let Some(items) = self.plain_elements(pool, entries)? else {
            return Ok(None);
        };
        let mut pairs = Vec::with_capacity(items.len());
        for item in items {
            let Some((key, value)) = self.pair(item) else {
                return Ok(None);
            };
            if !matches!(key.unpack(), V::Str(_) | V::Num(_) | V::Symbol(_)) {
                return Ok(None);
            }
            pairs.push((key, value));
        }
        let out = self.new_object(pairs.len())?;
        for (key, value) in pairs {
            let atom = self.key(pool, key)?;
            self.define(pool, out, atom, value, shape::DATA)?;
        }
        Ok(Some(out))
    }

    /// Elements 0 and 1 of an array that has both and no accessors.
    fn pair(&self, item: Val) -> Option<(Val, Val)> {
        let V::Array(index) = item.unpack() else {
            return None;
        };
        self.arrays.get(index).filter(|rec| rec.flags & (HOLEY | INDEX_PROPS) == 0)?;
        match self.elements(index) {
            &[key, value, ..] => Some((key, value)),
            _ => None,
        }
    }

    /// The time of a `Date` with no more than `new Date` gives it.
    fn date_value(&self, date: Val) -> Option<Val> {
        let (V::Object(date), V::Object(made)) = (date.unpack(), self.intrinsics[PLAIN_DATE].unpack()) else {
            return None;
        };
        let date = self.objects.get(date)?;
        let plain = date.shape == self.objects.get(made)?.shape && !date.is_proxy();
        plain.then(|| self.slots.data[date.start as usize])
    }

    /// A plain `Date`'s setter given numbers, so that nothing of the program's runs.
    /// `None`: the prelude's, which also takes anything else.
    fn set_date(&mut self, date: Val, first: usize, args: &[Val], local: bool) -> Option<Val> {
        let time = self.date_value(date)?.as_num()?;
        let most = if first < 3 { 3 - first } else { 7 - first };
        let (args, len) = number_fields(&args[..args.len().min(most)])?;
        let Some(time) = self.time_set(time, first, &args[..len], local) else {
            return Some(Val::num(f64::NAN));
        };
        let start = self.objects.get(date.as_object()?)?.start;
        self.slots.data[start as usize] = Val::num(time);
        Some(Val::num(time))
    }

    /// The time of a plain `Date` as a `Number`, when `ToPrimitive(date, "number")` can
    /// only produce it (`Date.prototype`'s `valueOf` and `[Symbol.toPrimitive]` are still
    /// the original ones). Invalid dates give `NaN`.
    #[inline]
    pub(crate) fn plain_date_number(&mut self, pool: Pool<'_>, value: Val) -> Option<Val> {
        let time = self.date_value(value)?;
        if !self.date_numeric_holds() && !self.check_date_numeric(pool) {
            return None;
        }
        Some(time)
    }

    #[inline]
    fn date_numeric_holds(&self) -> bool {
        let Some(guard) = self.date_numeric else {
            return false;
        };
        let rec = self.objects.items[guard.proto as usize];
        if rec.shape != guard.shape {
            return false;
        }
        let start = rec.start as usize;
        self.slots.data[start + guard.value_of_slot as usize] == guard.value_of
            && self.slots.data[start + guard.to_primitive_slot as usize] == guard.to_primitive
    }

    #[cold]
    fn check_date_numeric(&mut self, pool: Pool<'_>) -> bool {
        self.date_numeric = None;
        let guard = self.intrinsics[DATE_GUARD];
        let to_primitive_sym = self.intrinsics[TO_PRIMITIVE_SYMBOL];
        if guard == Val::UNDEFINED || to_primitive_sym == Val::UNDEFINED {
            return false;
        }
        let Ok(to_primitive_atom) = self.key(pool, to_primitive_sym) else {
            return false;
        };
        // The guard has the prototype, its first structure and the values it had then.
        let V::Array(guard) = guard.unpack() else {
            return false;
        };
        let &[object, first, ..] = self.elements(guard) else {
            return false;
        };
        let (V::Object(proto), Some(first)) = (object.unpack(), first.as_num()) else {
            return false;
        };
        let Some(rec) = self.objects.get(proto).copied() else {
            return false;
        };
        // The slot and value of a method which is still the original.
        let mut original = |atom| {
            let (was, _) = self.shapes.property(first as u32, atom)?;
            let (slot, flags) = self.shapes.property(rec.shape, atom)?;
            let value = self.slots.data[(rec.start + slot) as usize];
            (flags & shape::ACCESSOR == 0 && self.elements(guard).get(was as usize + 2) == Some(&value)).then_some((slot, value))
        };
        let (Some((value_of_slot, value_of)), Some((to_primitive_slot, to_primitive))) = (original(VALUE_OF), original(to_primitive_atom)) else {
            return false;
        };
        self.date_numeric = Some(DateNumeric { proto, shape: rec.shape, value_of_slot, value_of, to_primitive_slot, to_primitive });
        true
    }

    /// Array index and holey flag when `CreateListFromArrayLike` can read `list` directly
    /// from its element storage without running user code.
    #[inline]
    pub(crate) fn apply_array(&self, list: Val) -> Option<(u32, bool)> {
        let index = list.as_array()?;
        let rec = self.arrays.get(index)?;
        if rec.flags & INDEX_PROPS != 0 {
            return None;
        }
        if rec.flags & HOLEY == 0 {
            return Some((index, false));
        }
        if self.proto_indices || rec.flags & CUSTOM_PROTO != 0 {
            return None;
        }
        let (V::Object(ap), V::Object(op)) =
            (self.intrinsics[ARRAY_PROTO].unpack(), self.intrinsics[OBJECT_PROTO].unpack())
        else {
            return None;
        };
        let ap_rec = self.objects.get(ap)?;
        if ap_rec.is_proxy() || self.shapes.proto(ap_rec.shape) != op {
            return None;
        }
        Some((index, true))
    }

    /// Direct element slice for an unmodified `arguments` object whose shape is cached in
    /// `arguments_shapes` and whose `length` property still matches its element count.
    #[inline]
    pub(crate) fn arguments_elements(&self, list: Val) -> Option<&[Val]> {
        let index = list.as_object()?;
        let rec = self.objects.get(index)?;
        if rec.is_proxy() || self.arguments_shapes.is_empty() {
            return None;
        }
        let (slot, flags) = self.shapes.peek(rec.shape, LENGTH)?;
        if flags & shape::ACCESSOR != 0 {
            return None;
        }
        let len = self.slots.data.get((rec.start + slot) as usize)?.as_num()?;
        if !(0.0..f64::from(ARGUMENT_SHAPES as u32)).contains(&len) {
            return None;
        }
        let count = len as usize;
        for place in [count, ARGUMENT_SHAPES + count] {
            if let Some(&(template, shape)) = self.arguments_shapes.get(place)
                && shape == rec.shape
                && template != NO_SHAPE
            {
                let own = self.shapes.len(template) as usize;
                let start = rec.start as usize + own;
                return self.slots.data.get(start..start + count);
            }
        }
        None
    }

    /// Adds to `out` what CreateListFromArrayLike makes of `list`. False when that may run
    /// code or fail, `out` then being of no use.
    pub(crate) fn list_values(&mut self, pool: Pool<'_>, list: Val, out: &mut Vec<Val>) -> bool {
        if let Some((index, holey)) = self.apply_array(list) {
            if holey {
                out.extend(self.elements(index).iter().map(|v| v.unhole()));
            } else {
                out.extend_from_slice(self.elements(index));
            }
            return true;
        }
        match list.unpack() {
            // An `arguments` object, or another with all its elements its own.
            V::Object(index) => {
                let Some(rec) = self.objects.get(index).copied().filter(|rec| !rec.is_proxy()) else {
                    return false;
                };
                let own = |heap: &mut Heap, atom: u32| match heap.shapes.property(rec.shape, atom) {
                    Some((slot, flags)) if flags & shape::ACCESSOR == 0 => heap.slots.data.get((rec.start + slot) as usize).copied(),
                    _ => None,
                };
                let Some(len) = own(self, LENGTH).and_then(Val::as_num).filter(|len| (0.0..=f64::from(MAX_ARRAY)).contains(len)) else {
                    return false;
                };
                for i in 0..len as u32 {
                    let Some(value) = self.key(pool, Val::num(f64::from(i))).ok().and_then(|atom| own(self, atom)) else {
                        return false;
                    };
                    out.push(value);
                }
                true
            }
            _ => false,
        }
    }

    /// Whether object `value` neither has nor inherits the property of symbol `which`. False
    /// when a proxy would have to tell.
    fn lacks(&mut self, pool: Pool<'_>, value: Val, which: usize) -> bool {
        let found = self.key(pool, self.intrinsics[which]).and_then(|atom| self.has(pool, value, atom));
        if found.is_err() {
            self.pending = None;
        }
        matches!(found, Ok(false))
    }

    /// `target.concat(...args)` for a plain array, when each array in it has all its elements
    /// and nothing says what to spread (`Symbol.isConcatSpreadable`).
    fn joined_parts(&mut self, pool: Pool<'_>, target: Val, args: &[Val]) -> Result<Option<Val>, RunError> {
        if !matches!(target.unpack(), V::Array(_)) || !self.plain_array_species(target) {
            return Ok(None);
        }
        let mut len = 0;
        for part in std::iter::once(target).chain(args.iter().copied()) {
            let object = matches!(part.unpack(), V::Array(_) | V::Object(_) | V::Fn(_) | V::Closure(_));
            if object && !self.lacks(pool, part, SPREADABLE_SYMBOL) {
                return Ok(None);
            }
            match part.unpack() {
                V::Array(index) => {
                    if self.arrays.get(index).is_none_or(|rec| rec.flags & (HOLEY | INDEX_PROPS) != 0) {
                        return Ok(None);
                    }
                    len += self.elements(index).len();
                }
                _ => len += 1,
            }
        }
        if len > MAX_ARRAY as usize {
            return Ok(None);
        }
        let (out, mut to) = self.new_array_room(len, 0)?;
        for part in std::iter::once(target).chain(args.iter().copied()) {
            if let V::Array(index) = part.unpack() {
                let rec = self.array(index)?;
                let from = rec.start as usize..(rec.start + rec.len) as usize;
                self.slots.data.copy_within(from, to);
                to += rec.len as usize;
            } else {
                self.slots.data[to] = part;
                to += 1;
            }
        }
        Ok(Some(out))
    }

    /// `target.flat(depth)` for plain arrays without index accessors or custom prototypes.
    fn array_flat(&mut self, target: Val, depth: Val) -> Result<Option<Val>, RunError> {
        let V::Array(root) = target.unpack() else {
            return Ok(None);
        };
        let Some(rec) = self.arrays.get(root).copied() else {
            return Ok(None);
        };
        if self.proto_indices
            || rec.flags & (INDEX_PROPS | CUSTOM_PROTO) != 0
            || !self.plain_array_species(target)
        {
            return Ok(None);
        }
        const MAX_STACK: usize = 64;
        let max_depth = match depth.unpack() {
            V::Undefined => 1,
            V::Num(n) if n.is_nan() || n <= 0.0 => 0,
            V::Num(n) if n >= MAX_STACK as f64 => MAX_STACK,
            V::Num(n) => n.trunc() as usize,
            _ => return Ok(None),
        };
        let array_proto = self.intrinsics[ARRAY_PROTO];
        let mut out = Vec::with_capacity(if rec.flags & HOLEY == 0 { rec.len as usize } else { 0 });
        let mut stack = Vec::with_capacity(max_depth + 1);
        stack.push((root, 0usize));
        while let Some(&(array, pos)) = stack.last() {
            let elements = self.elements(array);
            if pos >= elements.len() {
                stack.pop();
                continue;
            }
            let item = elements[pos];
            if let Some(top) = stack.last_mut() {
                top.1 = pos + 1;
            }
            if item == Val::HOLE {
                continue;
            }
            if stack.len() <= max_depth {
                match item.unpack() {
                    V::Array(inner) => {
                        if self.arrays.get(inner).is_none_or(|rec| rec.flags & (INDEX_PROPS | CUSTOM_PROTO) != 0)
                            || stack.len() >= MAX_STACK
                        {
                            return Ok(None);
                        }
                        stack.push((inner, 0));
                        continue;
                    }
                    V::Object(obj)
                        if item == array_proto
                            || self.objects.get(obj).is_none_or(|rec| rec.is_proxy()) =>
                    {
                        return Ok(None);
                    }
                    _ => {}
                }
            }
            if out.len() >= MAX_ARRAY as usize {
                return Ok(None);
            }
            out.push(item);
        }
        self.new_array(out.into_iter()).map(Some)
    }

    /// `value`, when it is an array with nothing set on its elements and no holes.
    fn plain_items(&self, value: Val) -> Option<u32> {
        let index = value.as_array()?;
        (self.array(index).ok()?.flags & !CUSTOM_PROTO == 0).then_some(index)
    }

    /// `position` in an array of `len`; `undefined` is `missing`. `None` for anything but
    /// a number, which the prelude converts.
    fn place(&self, pool: Pool<'_>, position: Val, len: usize, missing: usize) -> Result<Option<usize>, RunError> {
        match position.unpack() {
            V::Undefined => Ok(Some(missing)),
            V::Num(_) => self.relative(pool, position, len).map(Some),
            _ => Ok(None),
        }
    }

    /// `target.fill(value, start, end)`.
    fn array_fill(&mut self, pool: Pool<'_>, target: Val, args: &[Val]) -> Result<Option<Val>, RunError> {
        let arg = |i: usize| args.get(i).copied().unwrap_or(Val::UNDEFINED);
        let Some(index) = target.as_array() else { return Ok(None) };
        let rec = self.array(index)?;
        // A hole is filled as `array[i] = value` fills it: a prototype with indices may object.
        if rec.flags & !(HOLEY | CUSTOM_PROTO) != 0 || rec.flags & HOLEY != 0 && (self.proto_indices || rec.flags & CUSTOM_PROTO != 0) {
            return Ok(None);
        }
        let len = rec.len as usize;
        let (Some(from), Some(to)) = (self.place(pool, arg(1), len, 0)?, self.place(pool, arg(2), len, len)?) else {
            return Ok(None);
        };
        if from < to {
            self.slots.data[rec.start as usize..][from..to].fill(arg(0));
            if from == 0 && to == len {
                self.arrays.items[index as usize].flags &= !HOLEY;
            }
        }
        Ok(Some(target))
    }

    /// `target.with(at, value)`. The prelude throws for a position outside.
    fn array_with(&mut self, target: Val, at: Val, value: Val) -> Result<Option<Val>, RunError> {
        let Some(index) = self.plain_items(target) else { return Ok(None) };
        let Some(at) = at.as_num().map(f64::trunc) else { return Ok(None) };
        let mut items = self.elements(index).to_vec();
        let at = if at < 0.0 { at + items.len() as f64 } else { at };
        if !(0.0..items.len() as f64).contains(&at) {
            return Ok(None);
        }
        items[at as usize] = value;
        self.new_array(items.into_iter()).map(Some)
    }

    /// Where `splice(start, count)` cuts an array of `len`, and how much: `place`'s `None`.
    fn cut(&self, pool: Pool<'_>, len: usize, args: &[Val]) -> Result<Option<(usize, usize)>, RunError> {
        let Some(&start) = args.first() else { return Ok(Some((len, 0))) };
        let Some(from) = self.place(pool, start, len, 0)? else { return Ok(None) };
        Ok(match args.get(1).map(|count| (*count == Val::UNDEFINED, count.as_num())) {
            None => Some((from, len - from)),
            Some((true, _)) => Some((from, 0)),
            Some((_, Some(n))) => Some((from, n.max(0.0).min((len - from) as f64) as usize)),
            Some((_, None)) => None,
        })
    }

    /// `target.splice(start, count, ...items)`.
    fn array_splice(&mut self, pool: Pool<'_>, target: Val, args: &[Val]) -> Result<Option<Val>, RunError> {
        let Some(index) = self.plain_items(target) else { return Ok(None) };
        let len = self.array(index)?.len as usize;
        let Some((from, count)) = self.cut(pool, len, args)? else { return Ok(None) };
        if !self.plain_array_species(target) {
            return Ok(None);
        }
        let removed = self.elements(index)[from..from + count].to_vec();
        if !self.splice_elements(target, from, count, args.get(2..).unwrap_or_default())? {
            return Ok(None);
        }
        self.new_array(removed.into_iter()).map(Some)
    }

    /// `target.toSpliced(start, count, ...items)`.
    fn array_to_spliced(&mut self, pool: Pool<'_>, target: Val, args: &[Val]) -> Result<Option<Val>, RunError> {
        let Some(index) = self.plain_items(target) else { return Ok(None) };
        let len = self.array(index)?.len as usize;
        let Some((from, count)) = self.cut(pool, len, args)? else { return Ok(None) };
        let added = args.get(2..).unwrap_or_default();
        let mut items = Vec::with_capacity(len - count + added.len());
        let old = self.elements(index);
        items.extend_from_slice(&old[..from]);
        items.extend_from_slice(added);
        items.extend_from_slice(&old[from + count..]);
        self.new_array(items.into_iter()).map(Some)
    }

    /// `target.bind(thisArg, ...args)` for a function that inherits from `Function.prototype`,
    /// with own data `name` and `length`, a string and a number.
    fn bind_function(&mut self, pool: Pool<'_>, target: Val, args: &[Val]) -> Result<Option<Val>, RunError> {
        let props = match self.function_props(target) {
            Some(props) => props,
            None => match self.function_object(pool, target)? {
                Some(props) => props,
                None => return Ok(None),
            },
        };
        let rec = self.object(props)?;
        if self.bind_shape.0 != rec.shape {
            if rec.is_proxy() || self.intrinsics[FUNCTION_PROTO].as_object() != Some(self.shapes.proto(rec.shape)) {
                return Ok(None);
            }
            let mut data = |atom| self.shapes.property(rec.shape, atom).filter(|(_, flags)| flags & shape::ACCESSOR == 0);
            let (Some((name, _)), Some((length, _))) = (data(NAME), data(LENGTH)) else {
                return Ok(None);
            };
            self.bind_shape = (rec.shape, name, length);
        }
        let (_, name, length) = self.bind_shape;
        let name = self.slots.data[(rec.start + name) as usize];
        let length = self.slots.data[(rec.start + length) as usize];
        let (V::Str(_), V::Num(count)) = (name.unpack(), length.unpack()) else {
            return Ok(None);
        };
        let this = args.first().copied().unwrap_or(Val::UNDEFINED);
        let first = args.get(1..).unwrap_or(&[]);
        let (parts, start) = self.new_array_room(4 + first.len(), 0)?;
        let slots = &mut self.slots.data[start..start + 4 + first.len()];
        slots[..4].copy_from_slice(&[target, this, name, Val::num(count.trunc())]);
        slots[4..].copy_from_slice(first);
        self.new_bound(pool, parts).map(Some)
    }

    /// The bound function of `parts` (see `ClosureRec::bound`). Its properties wait for their
    /// first use.
    pub(crate) fn new_bound(&mut self, pool: Pool<'_>, parts: Val) -> Result<Val, RunError> {
        let V::Array(bound) = parts.unpack() else { return Err(Fault::ClosureRange.into()) };
        let target = self.elements(bound).first().copied().unwrap_or(Val::UNDEFINED);
        let runs = self.intrinsics[if self.constructible(pool, target) { BOUND_CONSTRUCTOR } else { BOUND_ARROW }];
        let func = match runs.unpack() {
            V::Fn(func) => func,
            V::Closure(index) => self.closure(index).ok_or(Fault::ClosureRange)?.func,
            _ => return Err(Fault::ClosureRange.into()),
        };
        let made = self.new_closure(func, &[])?;
        if let V::Closure(index) = made.unpack() {
            self.closures.items[index as usize].bound = bound;
        }
        Ok(made)
    }

    /// The object with the properties of closure `closure`, the bound function of `parts`: its
    /// target's `length` less what is bound, and its `name`.
    pub(super) fn bound_object(&mut self, pool: Pool<'_>, closure: u32, parts: u32) -> Result<u32, RunError> {
        let &[_, _, name, length, ref first @ ..] = self.elements(parts) else {
            return Err(Fault::ClosureRange.into());
        };
        let left = length.as_num().unwrap_or(0.0) - first.len() as f64;
        let name = self.bound_name(pool, name)?;
        let props = self.new_object_proto(self.intrinsics[FUNCTION_PROTO])?;
        let V::Object(index) = props.unpack() else {
            unreachable!("new_object_proto makes an object")
        };
        self.add_property(index, LENGTH, Val::num(if left > 0.0 { left } else { 0.0 }), shape::CONFIGURABLE)?;
        self.add_property(index, NAME, name, shape::CONFIGURABLE)?;
        self.closures.items[closure as usize].props = index;
        Ok(index)
    }

    /// `text.split(separator, limit)`.
    pub(crate) fn split(&mut self, pool: Pool<'_>, s: S, separator: Option<S>, limit: usize) -> Result<Val, RunError> {
        if limit == 0 {
            return self.new_array(std::iter::empty());
        }
        // Each character of a one-byte text is a value itself.
        if separator.is_some_and(|separator| units(pool, self, separator).len() == 0)
            && let View::One(bytes) = units(pool, self, s).view()
        {
            let characters: Vec<Val> =
                bytes.iter().take(limit).map(|&byte| Short::new(&[byte]).map_or(Val::str(crate::value::EMPTY), Val::short)).collect();
            return self.new_array(characters.into_iter());
        }
        let mut parts = std::mem::take(&mut self.split_parts);
        parts.clear();
        let text = units(pool, self, s);
        let len = text.len();
        match separator.map(|separator| units(pool, self, separator)) {
            None => parts.push((0, len)),
            Some(separator) if separator.len() == 0 => {
                parts.extend((0..len.min(limit)).map(|i| (i, i + 1)));
            }
            Some(separator) if separator.len() == 1 => {
                let sep = separator.get(0).unwrap_or(0);
                let mut start = 0;
                match text.view() {
                    View::One(bytes) => {
                        if let Ok(sep_b) = u8::try_from(sep) {
                            for i in memchr::memchr_iter(sep_b, bytes) {
                                parts.push((start, i));
                                start = i + 1;
                                if parts.len() == limit {
                                    break;
                                }
                            }
                        }
                    }
                    View::Two(words) => {
                        for (i, &w) in words.iter().enumerate() {
                            if w == sep {
                                parts.push((start, i));
                                start = i + 1;
                                if parts.len() == limit {
                                    break;
                                }
                            }
                        }
                    }
                }
                if parts.len() < limit {
                    parts.push((start, len));
                }
            }
            Some(separator) => {
                let mut start = 0;
                while parts.len() < limit
                    && let Some(at) = text.find(separator, start)
                {
                    parts.push((start, at));
                    start = at + separator.len();
                }
                if parts.len() < limit {
                    parts.push((start, len));
                }
            }
        }
        let out = self.array_of_ranges(pool, s, &parts);
        // A very long text's buffer is not kept.
        if parts.capacity() <= 4096 {
            self.split_parts = parts;
        }
        out
    }

    /// An array of the pieces of `s` at `ranges`. Nothing is collected before an instruction
    /// ends, so the pieces need no root meanwhile.
    fn array_of_ranges(&mut self, pool: Pool<'_>, s: S, ranges: &[(usize, usize)]) -> Result<Val, RunError> {
        let out = self.new_array((0..ranges.len()).map(|_| Val::UNDEFINED))?;
        let V::Array(index) = out.unpack() else {
            return Ok(out);
        };
        let start = self.arrays.items[index as usize].start as usize;
        for (i, &(from, to)) in ranges.iter().enumerate() {
            let piece = self.substring(pool, s, from, to)?;
            self.slots.data[start + i] = piece;
        }
        Ok(out)
    }

    /// `String.prototype.repeat` on a primitive string with a number or undefined `count`.
    fn repeat_string(&mut self, pool: Pool<'_>, target: Val, count: Val) -> Result<Option<Val>, RunError> {
        // A receiver or a count that would be converted, and a count that throws, are the
        // prelude's.
        let V::Str(text) = target.unpack() else {
            return Ok(None);
        };
        let count = match count.unpack() {
            V::Undefined => 0.0,
            V::Num(n) if n.is_nan() => 0.0,
            V::Num(n) => n.trunc(),
            _ => return Ok(None),
        };
        if count < 0.0 || count == f64::INFINITY {
            return Ok(None);
        }
        let text_u = units(pool, self, text);
        let len = text_u.len();
        if count == 0.0 || len == 0 {
            return Ok(Some(Val::str(crate::value::EMPTY)));
        }
        if count == 1.0 {
            return Ok(Some(target));
        }
        if count > (super::MAX_STR_LEN / len) as f64 {
            return Ok(None);
        }
        let total = len * count as usize;
        let wide = match text_u.view() {
            View::One(_) => false,
            View::Two(w) => !crate::value::is_narrow(w),
        };
        if !wide && total <= crate::value::MAX_SHORT {
            let mut buf = [0u8; crate::value::MAX_SHORT];
            Self::write_narrow_units(text_u, &mut buf[..len]);
            Self::tile(&mut buf[..total], len);
            if let Some(short) = crate::value::Short::new(&buf[..total]) {
                return Ok(Some(Val::short(short)));
            }
        }
        let block = self.new_block(total, wide)?;
        let base = self.blocks.items[block as usize].start as usize;
        if wide {
            self.copy_str_into_units(pool, text, len, base);
            Self::tile(&mut self.units.data[base..base + total], len);
        } else {
            self.copy_str_into_bytes(pool, text, len, base);
            Self::tile(&mut self.bytes.data[base..base + total], len);
        }
        self.string_prefix(block, total).map(Some)
    }

    /// The string of a few `args`, all numbers, each the code point `point` makes of it. One
    /// it makes none of is the prelude's to throw for.
    fn from_codes(&mut self, args: &[Val], point: impl Fn(f64) -> Option<u32>) -> Result<Option<Val>, RunError> {
        const MOST: usize = 8;
        if args.len() > MOST {
            return Ok(None);
        }
        let mut text = [0u16; 2 * MOST];
        let mut len = 0;
        for arg in args {
            let Some(point) = arg.as_num().and_then(&point) else { return Ok(None) };
            if let Some(high) = point.checked_sub(0x10000) {
                text[len] = 0xd800 | (high >> 10) as u16;
                text[len + 1] = 0xdc00 | (high & 0x3ff) as u16;
                len += 2;
            } else {
                text[len] = point as u16;
                len += 1;
            }
        }
        self.alloc_str(&text[..len]).map(Some)
    }

    /// `String.prototype.substring` of a primitive string, its positions numbers or missing.
    fn plain_substring(&mut self, pool: Pool<'_>, target: Val, start: Val, end: Val) -> Result<Option<Val>, RunError> {
        let V::Str(text) = target.unpack() else {
            return Ok(None);
        };
        let len = units(pool, self, text).len();
        // Other than numbers convert in the prelude.
        let position = |value: Val| match value.as_int() {
            Some(n) => Some(usize::try_from(n).unwrap_or(0).min(len)),
            // NaN is 0.
            None => value.as_num().map(|n| (n as usize).min(len)),
        };
        let Some(start) = position(start) else {
            return Ok(None);
        };
        let end = if end == Val::UNDEFINED { Some(len) } else { position(end) };
        let Some(end) = end else {
            return Ok(None);
        };
        let (start, end) = (start.min(end), start.max(end));
        if start == 0 && end == len {
            return Ok(Some(target));
        }
        self.substring(pool, text, start, end).map(Some)
    }

    /// `String.prototype.padStart` (`start` true) and `padEnd` on a primitive string with
    /// number/undefined `max_len` and string/undefined `fill`.
    fn pad_string(
        &mut self,
        pool: Pool<'_>,
        target: Val,
        max_len: Val,
        fill: Val,
        start: bool,
    ) -> Result<Option<Val>, RunError> {
        let V::Str(text) = target.unpack() else {
            return Ok(None);
        };
        let limit = match max_len.unpack() {
            V::Undefined => 0.0,
            V::Num(n) if n.is_nan() || n <= 0.0 => 0.0,
            V::Num(n) => n.trunc(),
            _ => return Ok(None),
        };
        let filler = match fill.unpack() {
            V::Undefined => None,
            V::Str(s) => Some(s),
            _ => return Ok(None),
        };
        let text_u = units(pool, self, text);
        let text_len = text_u.len();
        if limit <= text_len as f64 {
            return Ok(Some(target));
        }
        let fill_len = match filler {
            None => 1,
            Some(s) => units(pool, self, s).len(),
        };
        if fill_len == 0 {
            return Ok(Some(target));
        }
        if limit > super::MAX_STR_LEN as f64 {
            return Ok(None);
        }
        let total = limit as usize;
        let pad = total - text_len;
        let text_wide = match text_u.view() {
            View::One(_) => false,
            View::Two(w) => !crate::value::is_narrow(w),
        };
        let fill_wide = match filler {
            None => false,
            Some(s) => match units(pool, self, s).view() {
                View::One(_) => false,
                View::Two(w) => !crate::value::is_narrow(&w[..pad.min(w.len())]),
            },
        };
        let wide = text_wide || fill_wide;
        let (pad_at, text_at) = if start { (0, pad) } else { (text_len, 0) };
        if !wide && total <= crate::value::MAX_SHORT {
            let mut buf = [0u8; crate::value::MAX_SHORT];
            Self::write_narrow_units(text_u, &mut buf[text_at..text_at + text_len]);
            match filler {
                None => buf[pad_at..pad_at + pad].fill(b' '),
                Some(s) => {
                    let chunk = pad.min(fill_len);
                    Self::write_narrow_units(units(pool, self, s), &mut buf[pad_at..pad_at + chunk]);
                    Self::tile(&mut buf[pad_at..pad_at + pad], chunk);
                }
            }
            if let Some(short) = crate::value::Short::new(&buf[..total]) {
                return Ok(Some(Val::short(short)));
            }
        }
        let block = self.new_block(total, wide)?;
        let base = self.blocks.items[block as usize].start as usize;
        if wide {
            self.copy_str_into_units(pool, text, text_len, base + text_at);
            match filler {
                None => self.units.data[base + pad_at..base + pad_at + pad].fill(u16::from(b' ')),
                Some(s) => {
                    let chunk = pad.min(fill_len);
                    self.copy_str_into_units(pool, s, chunk, base + pad_at);
                    Self::tile(&mut self.units.data[base + pad_at..base + pad_at + pad], chunk);
                }
            }
        } else {
            self.copy_str_into_bytes(pool, text, text_len, base + text_at);
            match filler {
                None => self.bytes.data[base + pad_at..base + pad_at + pad].fill(b' '),
                Some(s) => {
                    let chunk = pad.min(fill_len);
                    self.copy_str_into_bytes(pool, s, chunk, base + pad_at);
                    Self::tile(&mut self.bytes.data[base + pad_at..base + pad_at + pad], chunk);
                }
            }
        }
        self.string_prefix(block, total).map(Some)
    }

    fn write_narrow_units(u: Units<'_>, dst: &mut [u8]) {
        match u.view() {
            View::One(b) => dst.copy_from_slice(&b[..dst.len()]),
            View::Two(w) => crate::value::narrow(&w[..dst.len()], dst),
        }
    }

    fn tile<T: Copy>(dst: &mut [T], chunk: usize) {
        if chunk == 1 {
            let unit = dst[0];
            dst.fill(unit);
            return;
        }
        let mut filled = chunk;
        while filled < dst.len() {
            let n = filled.min(dst.len() - filled);
            dst.copy_within(0..n, filled);
            filled += n;
        }
    }

    fn copy_str_into_bytes(&mut self, pool: Pool<'_>, s: S, len: usize, at: usize) {
        match s {
            S::Const(id) => crate::value::narrow(&pool.get(id)[..len], &mut self.bytes.data[at..at + len]),
            S::Short(short) => self.bytes.data[at..at + len].copy_from_slice(&short.bytes()[..len]),
            S::Heap { block, .. } => {
                let rec = self.blocks.items[block as usize];
                let from = rec.start as usize;
                if rec.wide() {
                    crate::value::narrow(&self.units.data[from..from + len], &mut self.bytes.data[at..at + len]);
                } else {
                    self.bytes.data.copy_within(from..from + len, at);
                }
            }
        }
    }

    fn copy_str_into_units(&mut self, pool: Pool<'_>, s: S, len: usize, at: usize) {
        match s {
            S::Const(id) => self.units.data[at..at + len].copy_from_slice(&pool.get(id)[..len]),
            S::Short(short) => crate::value::widen(&short.bytes()[..len], &mut self.units.data[at..at + len]),
            S::Heap { block, .. } => {
                let rec = self.blocks.items[block as usize];
                let from = rec.start as usize;
                if rec.wide() {
                    self.units.data.copy_within(from..from + len, at);
                } else {
                    crate::value::widen(&self.bytes.data[from..from + len], &mut self.units.data[at..at + len]);
                }
            }
        }
    }

    pub(crate) fn array_len(&self, array: u32) -> u32 {
        self.arrays.get(array).map_or(0, |rec| self.len_of(array, rec))
    }

    /// Element `i` of array `array`; `None` past its end and for a hole, and for those of a
    /// sparse one. No calls, for the threaded handlers.
    #[inline(always)]
    pub(crate) fn array_item(&self, array: u32, i: u32) -> Option<Val> {
        let rec = self.arrays.get(array).filter(|rec| i < rec.len)?;
        self.slots.data.get((rec.start + i) as usize).copied().filter(|&item| item != Val::HOLE)
    }

    /// Element `i` of array `array`, sparse or not; `None` past its end and for a hole.
    pub(crate) fn own_item(&self, array: u32, i: u32) -> Option<Val> {
        self.item_of(array, self.arrays.get(array)?, i)
    }

    /// Writes element `i` of `made`, an array that long no program has seen. `None`, with
    /// nothing done, when it is sparse. No calls, for the threaded handlers.
    #[inline(always)]
    pub(crate) fn put_item(&mut self, made: Val, i: u32, item: Val) -> Option<()> {
        let rec = self.arrays.get(made.as_array()?).filter(|rec| i < rec.len)?;
        *self.slots.data.get_mut((rec.start + i) as usize)? = item;
        Some(())
    }

    /// [`put_item`](Self::put_item), of a sparse array too.
    pub(crate) fn put_own_item(&mut self, made: Val, i: u32, item: Val) {
        if let V::Array(array) = made.unpack() {
            self.put_held(array, i, item);
        }
    }

    /// Makes elements `from` to `to` of such an array holes.
    pub(crate) fn leave_holes(&mut self, made: Val, from: u32, to: u32) {
        if let V::Array(array) = made.unpack()
            && let Some(rec) = self.arrays.get_mut(array)
            && rec.flags & super::SPARSE == 0
        {
            rec.flags |= super::HOLEY;
            let start = rec.start as usize;
            self.slots.data[start + from as usize..start + to as usize].fill(Val::HOLE);
        }
    }

    /// An array of `len` elements for `put_item` and `leave_holes` to give it.
    pub(crate) fn new_array_long(&mut self, len: u32) -> Result<Val, RunError> {
        if len <= MAX_ARRAY {
            return self.new_array((0..len).map(|_| Val::UNDEFINED));
        }
        let array = self.new_array(std::iter::empty())?;
        if let V::Array(index) = array.unpack() {
            self.set_len(index, len)?;
        }
        Ok(array)
    }

    pub(crate) fn push_item(&mut self, made: Val, item: Val) -> Result<(), RunError> {
        match made.unpack() {
            V::Array(array) if self.push_fast(made, item).is_none() => self.set_element(array, self.array_len(array), item),
            _ => Ok(()),
        }
    }

    /// Appends what `flatMap`'s callback gave to `made`, an array's items one by one. False,
    /// with nothing done, when only the prelude's `flatten` can: a proxy, or an array with
    /// holes or accessors.
    pub(crate) fn push_mapped(&mut self, made: Val, given: Val) -> Result<bool, RunError> {
        match given.unpack() {
            V::Array(array) => {
                if self.array(array)?.flags & (HOLEY | INDEX_PROPS) != 0 {
                    return Ok(false);
                }
                self.append_array(made, given)?;
            }
            V::Object(_) if self.proxy_id(given).is_some() => return Ok(false),
            _ => self.push_item(made, given)?,
        }
        Ok(true)
    }

    /// [Heap::push_mapped] where `made` has room. `None`, with nothing done, otherwise.
    #[inline]
    pub(crate) fn push_mapped_fast(&mut self, made: Val, given: Val) -> Option<()> {
        let V::Array(from) = given.unpack() else {
            if given.as_object().is_some() && self.proxy_id(given).is_some() {
                return None;
            }
            return self.push_fast(made, given).map(|_| ());
        };
        let from = *self.arrays.get(from)?;
        let inherited = self.proto_indices;
        let into = self.arrays.get_mut(made.as_array()?)?;
        let len = into.len.checked_add(from.len)?;
        if from.flags & (HOLEY | INDEX_PROPS) != 0 || into.flags != 0 || inherited || len > into.capacity {
            return None;
        }
        let (start, at) = (from.start as usize, (into.start + into.len) as usize);
        into.len = len;
        self.slots.data.copy_within(start..start + from.len as usize, at);
        Some(())
    }

    /// [`has_own`](Self::has_own) where the structure says it at once: an object with nothing of
    /// the host's, that is no proxy, and a name looked up before.
    #[inline]
    pub(crate) fn has_own_plain(&mut self, target: Val, key: Val) -> Option<bool> {
        let (V::Object(index), V::Str(_)) = (target.unpack(), key.unpack()) else { return None };
        let rec = self.objects.get(index).filter(|rec| !rec.is_host() && !rec.is_proxy())?;
        let shape = rec.shape;
        let atom = self.known_key(key)?;
        Some(self.shapes.property(shape, atom).is_some())
    }

    fn has_own(&mut self, pool: Pool<'_>, target: Val, key: Val) -> Result<Option<Val>, RunError> {
        if let Some(has) = self.has_own_plain(target, key) {
            return Ok(Some(Val::bool(has)));
        }
        let plain = matches!(target.unpack(), V::Object(_) | V::Array(_) | V::Fn(_) | V::Closure(_))
            && matches!(key.unpack(), V::Str(_) | V::Symbol(_) | V::Num(_))
            && self.proxy_id(target).is_none();
        if !plain {
            return Ok(None);
        }
        let atom = self.key(pool, key)?;
        Ok(Some(Val::bool(self.own_flags(pool, target, atom)?.is_some())))
    }

    /// The entries of the `Map` or `Set` `target`: its own private property `kind`.
    pub(crate) fn store_of(&mut self, pool: Pool<'_>, target: Val, kind: usize) -> Result<Option<Val>, RunError> {
        let V::Object(index) = target.unpack() else {
            return Ok(None);
        };
        let rec = self.object(index)?;
        if rec.is_proxy() {
            return Ok(None);
        }
        // Fast path for a plain collection or `WeakRef`: the store is slot 0 of the template shape.
        let template = match kind {
            MAP_STORE => self.intrinsics[PLAIN_MAP],
            SET_STORE => self.intrinsics[PLAIN_SET],
            WEAK_REF_TARGET => self.intrinsics[PLAIN_WEAK_REF],
            WEAK_MAP_STORE => self.intrinsics[PLAIN_WEAK_MAP],
            WEAK_SET_STORE => self.intrinsics[PLAIN_WEAK_SET],
            _ => Val::UNDEFINED,
        };
        if let V::Object(tmpl) = template.unpack()
            && self.objects.items[tmpl as usize].shape == rec.shape
        {
            return self.store_at(rec.start as usize, kind).map(Some);
        }
        let atom = self.key(pool, self.intrinsics[kind])?;
        let Some((slot, _)) = self.shapes.property(rec.shape, atom) else { return Ok(None) };
        self.store_at((rec.start + slot) as usize, kind).map(Some)
    }

    /// The store in slot `at` of a collection of `kind`. A new `Map` or `Set` holds `null`
    /// there until something asks for it: many stay empty.
    #[inline(always)]
    pub(super) fn store_at(&mut self, at: usize, kind: usize) -> Result<Val, RunError> {
        let store = self.slots.data[at];
        if store != Val::NULL {
            return Ok(store);
        }
        let made = self.collection_new(if kind == MAP_STORE { 2 } else { 1 })?;
        self.slots.data[at] = made;
        Ok(made)
    }

    /// Whether `target` is a plain `Map` (or a `Set`) that nothing asked for its store yet.
    #[inline]
    fn awaits_store(&self, target: Val, map: bool) -> bool {
        let plain = self.intrinsics[if map { PLAIN_MAP } else { PLAIN_SET }];
        let (V::Object(index), V::Object(plain)) = (target.unpack(), plain.unpack()) else {
            return false;
        };
        let (Some(rec), Some(plain)) = (self.objects.get(index), self.objects.get(plain)) else {
            return false;
        };
        rec.shape == plain.shape && !rec.is_proxy() && self.slots.data[rec.start as usize] == Val::NULL
    }

    /// The store of `Map` or `Set` `value`.
    pub(crate) fn collection_store(&mut self, pool: Pool<'_>, value: Val) -> Result<Option<Val>, RunError> {
        match self.store_of(pool, value, MAP_STORE)? {
            None => self.store_of(pool, value, SET_STORE),
            store => Ok(store),
        }
    }

    /// The structure and slots of `value` when it is an object like `{}` makes.
    fn plain_object(&self, value: Val) -> Option<(u32, usize)> {
        let (V::Object(index), V::Object(proto)) = (value.unpack(), self.intrinsics[OBJECT_PROTO].unpack()) else {
            return None;
        };
        let rec = self.objects.get(index)?;
        let plain = !rec.is_proxy() && self.shapes.proto(rec.shape) == proto && self.typed_array(value).is_none();
        plain.then_some((rec.shape, rec.start as usize))
    }

    /// `Object.defineProperty(target, key, descriptor)` for a property an ordinary object or
    /// a function lacks and can gain, when reading the descriptor runs no code.
    fn define_new(&mut self, pool: Pool<'_>, target: Val, key: Val, descriptor: Val) -> Result<Option<Val>, RunError> {
        let ordinary = matches!(target.unpack(), V::Object(_) | V::Fn(_) | V::Closure(_))
            && target != self.intrinsics[ARRAY_PROTO]
            && self.proxy_id(target).is_none()
            && self.typed_array(target).is_none();
        if !ordinary || !matches!(key.unpack(), V::Str(_) | V::Symbol(_) | V::Num(_)) {
            return Ok(None);
        }
        let (Some((shape, start)), V::Object(proto)) = (self.plain_object(descriptor), self.intrinsics[OBJECT_PROTO].unpack())
        else {
            return Ok(None);
        };
        let inherited = self.object(proto)?.shape;
        let mut fields = [None; 6];
        for (field, atom) in fields.iter_mut().zip([ENUMERABLE, CONFIGURABLE, VALUE, WRITABLE, GET, SET]) {
            if let Some((slot, flags)) = self.shapes.property(shape, atom) {
                let value = self.slots.data[start + slot as usize];
                if flags & shape::ACCESSOR != 0 || value == Val::UNINIT {
                    return Ok(None);
                }
                *field = Some(value);
            } else if self.shapes.property(inherited, atom).is_some() {
                return Ok(None);
            }
        }
        let [enumerable, configurable, value, writable, get, set] = fields;
        let accessor = get.is_some() || set.is_some();
        let callable = |f: Option<Val>| f.is_none_or(|f| f == Val::UNDEFINED || f.is_function());
        if accessor && (value.is_some() || writable.is_some() || !callable(get) || !callable(set)) {
            return Ok(None);
        }
        let V::Object(index) = self.as_object(pool, target)?.unpack() else {
            return Ok(None);
        };
        let atom = self.key(pool, key)?;
        let own = self.object(index)?.shape;
        if !self.shapes.extensible(own) || self.shapes.property(own, atom).is_some() {
            return Ok(None);
        }
        let flag = |field: Option<Val>, flag: u8| if field.is_some_and(Val::truthy) { flag } else { 0 };
        let flags = flag(enumerable, shape::ENUMERABLE) | flag(configurable, shape::CONFIGURABLE);
        if accessor {
            let or_undefined = |f: Option<Val>| f.unwrap_or(Val::UNDEFINED);
            self.define_accessor(pool, target, atom, or_undefined(get), or_undefined(set), 3, flags)?;
        } else {
            let flags = flags | flag(writable, shape::WRITABLE);
            self.define(pool, target, atom, value.unwrap_or(Val::UNDEFINED), flags)?;
        }
        Ok(Some(target))
    }

    /// The `arguments` object of a call with `values`: `made`, the one for none, and the
    /// values by their index.
    pub(crate) fn arguments_object(&mut self, pool: Pool<'_>, made: Val, values: Val) -> Result<Val, RunError> {
        let (V::Object(made), V::Array(values)) = (made.unpack(), values.unpack()) else {
            return Err(RunError::Fault(Fault::NotObject));
        };
        let made = self.object(made)?;
        let (own, count) = (self.shapes.len(made.shape) as usize, self.array_len(values));
        let object = self.new_object(own + count as usize)?;
        let V::Object(index) = object.unpack() else {
            return Ok(object);
        };
        let start = self.object(index)?.start as usize;
        self.slots.data.copy_within(made.start as usize..made.start as usize + own, start);
        // By count, two places each: one for each template (mapped or not).
        let places = [count as usize, ARGUMENT_SHAPES + count as usize];
        let known = places
            .iter()
            .filter_map(|&place| self.arguments_shapes.get(place).copied())
            .find(|&(template, shape)| template == made.shape && shape != NO_SHAPE)
            .map(|(_, shape)| shape);
        self.objects.items[index as usize].shape = made.shape;
        if let Some(slot) = self.shapes.slot(made.shape, LENGTH) {
            self.slots.data[start + slot as usize] = Val::num(f64::from(count));
        }
        if let Some(shape) = known {
            let from = self.arrays.items[values as usize].start as usize;
            self.slots.data.copy_within(from..from + count as usize, start + own);
            self.objects.items[index as usize].shape = shape;
            return Ok(object);
        }
        for i in 0..count {
            let atom = self.key(pool, Val::num(f64::from(i)))?;
            let value = self.elements(values)[i as usize];
            self.add_property(index, atom, value, shape::DATA)?;
        }
        if (count as usize) < ARGUMENT_SHAPES {
            self.arguments_shapes.resize(2 * ARGUMENT_SHAPES, (NO_SHAPE, NO_SHAPE));
            let free = places
                .into_iter()
                .find(|&place| self.arguments_shapes[place].0 == NO_SHAPE)
                .unwrap_or(places[0]);
            self.arguments_shapes[free] = (made.shape, self.objects.items[index as usize].shape);
        }
        Ok(object)
    }

    /// `Object.assign` onto an ordinary object or an array where no JavaScript would run.
    fn assign(&mut self, pool: Pool<'_>, args: &[Val]) -> Result<Option<Val>, RunError> {
        let Some((&target, sources)) = args.split_first() else {
            return Ok(None);
        };
        if !matches!(target.unpack(), V::Object(_) | V::Array(_)) {
            return Ok(None);
        }
        for &source in sources {
            if source != Val::UNDEFINED && source != Val::NULL && !self.copy_data(pool, target, source, Copying::Set)? {
                return Ok(None);
            }
        }
        Ok(Some(target))
    }

    /// Whether `value` is a direct built-in registered as `want`.
    fn is_direct(&self, value: Val, want: Direct) -> bool {
        let func = match value.unpack() {
            V::Fn(func) => func,
            V::Closure(index) => match self.closure(index) {
                Some(rec) => rec.func,
                None => return false,
            },
            _ => return false,
        };
        self.direct(func).is_some_and(|entry| entry.direct == want)
    }

    /// Whether `Set.prototype`'s `size`, `has`, `keys` and iterator chain are unpatched.
    fn set_proto_plain(&mut self, pool: Pool<'_>) -> Result<bool, RunError> {
        if !matches!(self.intrinsics[PLAIN_SET].unpack(), V::Object(_)) {
            return Ok(false);
        }
        let V::Object(proto_idx) = self.intrinsics[SET_PROTO].unpack() else {
            return Ok(false);
        };
        if !self.set_iteration_holds() && !self.check_collection_iteration(pool, false)? {
            return Ok(false);
        }
        let proto_rec = self.object(proto_idx)?;
        if proto_rec.is_proxy() {
            return Ok(false);
        }
        const SIZE_UNITS: [u16; 4] = [b's' as u16, b'i' as u16, b'z' as u16, b'e' as u16];
        const HAS_UNITS: [u16; 3] = [b'h' as u16, b'a' as u16, b's' as u16];
        const KEYS_UNITS: [u16; 4] = [b'k' as u16, b'e' as u16, b'y' as u16, b's' as u16];
        let size_atom = self.atom(pool, &SIZE_UNITS);
        let Some((slot, flags)) = self.shapes.property(proto_rec.shape, size_atom) else {
            return Ok(false);
        };
        if flags & shape::ACCESSOR == 0 {
            return Ok(false);
        }
        let getter = match self.slots.data[(proto_rec.start + slot) as usize].unpack() {
            V::Array(arr) => self.elements(arr).first().copied().unwrap_or(Val::UNDEFINED),
            _ => Val::UNDEFINED,
        };
        if !self.is_direct(getter, Direct::SetSize) {
            return Ok(false);
        }
        let has_atom = self.atom(pool, &HAS_UNITS);
        let Some((slot, flags)) = self.shapes.property(proto_rec.shape, has_atom) else {
            return Ok(false);
        };
        if flags & shape::ACCESSOR != 0 || !self.is_direct(self.slots.data[(proto_rec.start + slot) as usize], Direct::SetHas) {
            return Ok(false);
        }
        let keys_atom = self.atom(pool, &KEYS_UNITS);
        let Some((slot, flags)) = self.shapes.property(proto_rec.shape, keys_atom) else {
            return Ok(false);
        };
        if flags & shape::ACCESSOR != 0 || self.slots.data[(proto_rec.start + slot) as usize] != self.intrinsics[SET_VALUES] {
            return Ok(false);
        }
        Ok(true)
    }

    /// `Set.prototype.union` and the other six ES2025 set methods when `this` is a `Set`
    /// and `other` is a plain `Set` with unpatched `size`, `has`, `keys` and iterator.
    fn direct_set_op(&mut self, pool: Pool<'_>, op: SetOp, target: Val, other: Val) -> Result<Option<Val>, RunError> {
        let Some(this_store) = self.store_of(pool, target, SET_STORE)? else {
            return Ok(None);
        };
        if !self.inherits(other, SET_PROTO) {
            return Ok(None);
        }
        let Some(other_store) = self.store_of(pool, other, SET_STORE)? else {
            return Ok(None);
        };
        let V::Object(other_idx) = other.unpack() else {
            return Ok(None);
        };
        let other_shape = self.object(other_idx)?.shape;
        let plain_shape = self.intrinsics[PLAIN_SET]
            .as_object()
            .and_then(|i| self.objects.get(i))
            .map(|rec| rec.shape);
        if Some(other_shape) != plain_shape {
            const SIZE_UNITS: [u16; 4] = [b's' as u16, b'i' as u16, b'z' as u16, b'e' as u16];
            const HAS_UNITS: [u16; 3] = [b'h' as u16, b'a' as u16, b's' as u16];
            const KEYS_UNITS: [u16; 4] = [b'k' as u16, b'e' as u16, b'y' as u16, b's' as u16];
            for name in [&SIZE_UNITS[..], &HAS_UNITS[..], &KEYS_UNITS[..]] {
                let atom = self.atom(pool, name);
                if self.shapes.property(other_shape, atom).is_some() {
                    return Ok(None);
                }
            }
        }
        if !self.set_proto_plain(pool)? {
            return Ok(None);
        }
        match self.set_store_op(pool, op, this_store, other_store)? {
            Err(flag) => Ok(Some(Val::bool(flag))),
            Ok(out_store) => {
                let out = self.new_object(1)?;
                if !self.fill(out, self.intrinsics[PLAIN_SET], &[out_store])? {
                    return Ok(None);
                }
                Ok(Some(out))
            }
        }
    }

    /// `encodeURI` (`component` false) and `encodeURIComponent` (`component` true) on a
    /// primitive string. Returns `Ok(None)` on non-strings, lone surrogates, or overflow.
    fn uri_encode(&mut self, pool: Pool<'_>, value: Val, component: bool) -> Result<Option<Val>, RunError> {
        let V::Str(text) = value.unpack() else {
            return Ok(None);
        };
        let out = {
            let u = units(pool, self, text);
            match u.view() {
                View::One(bytes) => {
                    if bytes.iter().all(|&b| uri_unescaped(b, component)) {
                        return Ok(Some(value));
                    }
                    let mut out = Vec::with_capacity(bytes.len() + 16);
                    for &b in bytes {
                        if uri_unescaped(b, component) {
                            out.push(b);
                        } else if b < 0x80 {
                            push_pct(&mut out, b);
                        } else {
                            push_pct(&mut out, 0xC0 | (b >> 6));
                            push_pct(&mut out, 0x80 | (b & 0x3F));
                        }
                    }
                    out
                }
                View::Two(words) => {
                    if words.iter().all(|&w| w < 0x80 && uri_unescaped(w as u8, component)) {
                        return Ok(Some(value));
                    }
                    let mut out = Vec::with_capacity(words.len() + 16);
                    let mut k = 0;
                    while k < words.len() {
                        let unit = words[k];
                        if unit < 0x80 && uri_unescaped(unit as u8, component) {
                            out.push(unit as u8);
                            k += 1;
                            continue;
                        }
                        if (0xDC00..=0xDFFF).contains(&unit) {
                            return Ok(None);
                        }
                        let cp: u32 = if (0xD800..=0xDBFF).contains(&unit) {
                            let Some(&next) = words.get(k + 1) else {
                                return Ok(None);
                            };
                            if !(0xDC00..=0xDFFF).contains(&next) {
                                return Ok(None);
                            }
                            k += 2;
                            ((u32::from(unit) - 0xD800) << 10) + (u32::from(next) - 0xDC00) + 0x10000
                        } else {
                            k += 1;
                            u32::from(unit)
                        };
                        if cp < 0x80 {
                            push_pct(&mut out, cp as u8);
                        } else if cp < 0x800 {
                            push_pct(&mut out, 0xC0 | (cp >> 6) as u8);
                            push_pct(&mut out, 0x80 | (cp & 0x3F) as u8);
                        } else if cp < 0x10000 {
                            push_pct(&mut out, 0xE0 | (cp >> 12) as u8);
                            push_pct(&mut out, 0x80 | ((cp >> 6) & 0x3F) as u8);
                            push_pct(&mut out, 0x80 | (cp & 0x3F) as u8);
                        } else {
                            push_pct(&mut out, 0xF0 | (cp >> 18) as u8);
                            push_pct(&mut out, 0x80 | ((cp >> 12) & 0x3F) as u8);
                            push_pct(&mut out, 0x80 | ((cp >> 6) & 0x3F) as u8);
                            push_pct(&mut out, 0x80 | (cp & 0x3F) as u8);
                        }
                    }
                    out
                }
            }
        };
        if out.len() > super::MAX_STR_LEN {
            return Ok(None);
        }
        self.alloc_bytes(&out).map(Some)
    }

    /// `decodeURI` (`component` false) and `decodeURIComponent` (`component` true) on a
    /// primitive string. Returns `Ok(None)` on non-strings or malformed `%` sequences.
    fn uri_decode(&mut self, pool: Pool<'_>, value: Val, component: bool) -> Result<Option<Val>, RunError> {
        let V::Str(text) = value.unpack() else {
            return Ok(None);
        };
        let len = {
            let src = units(pool, self, text);
            if src.find(Units::One(b"%"), 0).is_none() {
                return Ok(Some(value));
            }
            src.len()
        };
        let mut out = self.take_text_buf(len);
        let ok = {
            let src = units(pool, self, text);
            let pct_byte = |at: usize| -> Option<u8> {
                if src.get(at) != Some(u16::from(b'%')) {
                    return None;
                }
                let hi = hex_nibble(src.get(at + 1)?)?;
                let lo = hex_nibble(src.get(at + 2)?)?;
                Some((hi << 4) | lo)
            };
            let mut k = 0;
            let mut ok = true;
            while k < len {
                let u = src.get(k).unwrap_or(0);
                if u != u16::from(b'%') {
                    if u < 256 {
                        out.push_byte(u as u8);
                    } else {
                        out.push_units(&[u]);
                    }
                    k += 1;
                    continue;
                }
                let Some(first) = pct_byte(k) else {
                    ok = false;
                    break;
                };
                if first < 0x80 {
                    if !component && uri_reserved_or_hash(first) {
                        out.push_part(src, k..k + 3);
                    } else {
                        out.push_byte(first);
                    }
                    k += 3;
                    continue;
                }
                let (count, mut cp, min_cp) = if first & 0xE0 == 0xC0 {
                    (2usize, u32::from(first & 0x1F), 0x80u32)
                } else if first & 0xF0 == 0xE0 {
                    (3usize, u32::from(first & 0x0F), 0x800u32)
                } else if first & 0xF8 == 0xF0 {
                    (4usize, u32::from(first & 0x07), 0x10000u32)
                } else {
                    ok = false;
                    break;
                };
                if k + 3 * count > len {
                    ok = false;
                    break;
                }
                for j in 1..count {
                    let Some(octet) = pct_byte(k + 3 * j) else {
                        ok = false;
                        break;
                    };
                    if octet & 0xC0 != 0x80 {
                        ok = false;
                        break;
                    }
                    cp = (cp << 6) | u32::from(octet & 0x3F);
                }
                if !ok || cp < min_cp || cp > 0x10FFFF || (0xD800..=0xDFFF).contains(&cp) {
                    ok = false;
                    break;
                }
                if cp < 0x100 {
                    out.push_byte(cp as u8);
                } else if cp < 0x10000 {
                    out.push_units(&[cp as u16]);
                } else {
                    let v = cp - 0x10000;
                    out.push_units(&[(0xD800 + (v >> 10)) as u16, (0xDC00 + (v & 0x3FF)) as u16]);
                }
                k += 3 * count;
            }
            ok
        };
        if !ok {
            self.text_buf = out;
            return Ok(None);
        }
        out.finish(self).map(Some)
    }

    /// A new, empty `Map` with `PLAIN_MAP`'s shape.
    pub(crate) fn new_map(&mut self) -> Result<Option<Val>, RunError> {
        let made = self.intrinsics[PLAIN_MAP];
        if !matches!(made.unpack(), V::Object(_)) {
            return Ok(None);
        }
        let out = self.new_object(1)?;
        if !self.fill(out, made, &[Val::NULL])? {
            return Ok(None);
        }
        Ok(Some(out))
    }

    /// Appends `item` to group `key` of the null-prototype object `groups` (`Object.groupBy`).
    pub(crate) fn group_add(&mut self, pool: Pool<'_>, groups: Val, key: Val, item: Val) -> Result<(), RunError> {
        let atom = self.key(pool, key)?;
        let V::Object(index) = groups.unpack() else {
            return Err(RunError::Fault(Fault::NotObject));
        };
        let rec = self.object(index)?;
        if let Some((slot, _)) = self.shapes.property(rec.shape, atom) {
            let arr = self.slots.data[(rec.start + slot) as usize];
            return self.push_item(arr, item);
        }
        let arr = self.new_array_reserving(std::iter::once(item), 4)?;
        self.add_property(index, atom, arr, shape::DATA).map(drop)
    }

    /// [`Heap::group_add`] without allocating or interning: for an existing group whose
    /// key is already cached and whose array has room. `None`, with nothing done, otherwise.
    #[cfg_attr(not(feature = "threaded"), allow(dead_code))]
    #[inline(always)]
    pub(crate) fn group_add_fast(&mut self, groups: Val, key: Val, item: Val) -> Option<()> {
        let atom = self.cheap_key(key)?;
        let index = groups.as_object()?;
        let rec = *self.objects.get(index)?;
        let slot = self.shapes.peek_existing(rec.shape, atom)?;
        let arr = *self.slots.data.get((rec.start + slot) as usize)?;
        self.push_fast(arr, item).map(|_| ())
    }

    /// `Object.getOwnPropertyDescriptor(target, key)` for an ordinary, non-proxy,
    /// non-typed-array object or a plain array and a primitive key, when not an `EXPORT`.
    fn direct_own_descriptor(&mut self, pool: Pool<'_>, target: Val, key: Val) -> Result<Option<Val>, RunError> {
        if matches!(key.unpack(), V::Object(_) | V::Array(_) | V::Fn(_) | V::Closure(_)) {
            return Ok(None);
        }
        match target.unpack() {
            V::Object(index) => {
                let rec = self.object(index)?;
                // The global object's and host objects' properties are left to the prelude's reads.
                if rec.is_proxy() || rec.is_host() || self.is_global_object(target) {
                    return Ok(None);
                }
                let atom = self.key(pool, key)?;
                if self.may_map(pool, index, atom)? {
                    return Ok(None);
                }
                self.descriptor_on_object(index, atom)
            }
            V::Array(index) => {
                let rec = self.array(index)?;
                if let Some(i) = array_index(key) {
                    if rec.flags & INDEX_PROPS != 0 {
                        return Ok(None);
                    }
                    if i >= rec.len {
                        return Ok(Some(Val::UNDEFINED));
                    }
                    let val = self.slots.data[(rec.start + i) as usize];
                    if val == Val::HOLE {
                        return Ok(Some(Val::UNDEFINED));
                    }
                    let writable = rec.flags & FROZEN == 0;
                    let configurable = rec.flags & (SEALED | FROZEN) == 0;
                    return self.data_descriptor(val, writable, true, configurable);
                }
                let atom = self.key(pool, key)?;
                if atom == LENGTH {
                    let writable = rec.flags & (FROZEN | LENGTH_FIXED) == 0;
                    return self.data_descriptor(Val::num(f64::from(self.len_of(index, &rec))), writable, false, false);
                }
                if let Some(i) = index_name(self.atoms.name(pool, atom)) {
                    if rec.flags & INDEX_PROPS != 0 {
                        return Ok(None);
                    }
                    if i >= rec.len {
                        return Ok(Some(Val::UNDEFINED));
                    }
                    let val = self.slots.data[(rec.start + i) as usize];
                    if val == Val::HOLE {
                        return Ok(Some(Val::UNDEFINED));
                    }
                    let writable = rec.flags & FROZEN == 0;
                    let configurable = rec.flags & (SEALED | FROZEN) == 0;
                    return self.data_descriptor(val, writable, true, configurable);
                }
                if rec.props == NO_OBJECT {
                    return Ok(Some(Val::UNDEFINED));
                }
                self.descriptor_on_object(rec.props, atom)
            }
            _ => Ok(None),
        }
    }

    fn data_descriptor(&mut self, value: Val, writable: bool, enumerable: bool, configurable: bool) -> Result<Option<Val>, RunError> {
        let out = self.new_object(4)?;
        let slots = [value, Val::bool(writable), Val::bool(enumerable), Val::bool(configurable)];
        if !self.fill(out, self.intrinsics[PLAIN_DATA_DESC], &slots)? {
            return Ok(None);
        }
        Ok(Some(out))
    }

    /// `Object.getOwnPropertyDescriptors(target)` of an object that keeps its properties as a
    /// plain one does.
    fn direct_own_descriptors(&mut self, pool: Pool<'_>, target: Val) -> Result<Option<Val>, RunError> {
        let V::Object(index) = target.unpack() else {
            return Ok(None);
        };
        if !self.reflect_plain(index)? || self.typed_array(target).is_some() {
            return Ok(None);
        }
        let properties = self.shapes.properties(self.object(index)?.shape);
        let out = self.new_object(properties.len())?;
        let V::Object(to) = out.unpack() else {
            return Ok(None);
        };
        for (atom, _) in self.key_order(pool, properties.iter().map(|&(atom, _)| atom)) {
            if self.private_atoms.contains(&atom) {
                continue;
            }
            let Some(descriptor) = self.descriptor_on_object(index, atom)? else {
                return Ok(None);
            };
            self.add_property(to, atom, descriptor, shape::DATA)?;
        }
        Ok(Some(out))
    }

    fn descriptor_on_object(&mut self, index: u32, atom: u32) -> Result<Option<Val>, RunError> {
        let rec = self.object(index)?;
        let Some((slot, flags)) = self.shapes.property(rec.shape, atom) else {
            return Ok(Some(Val::UNDEFINED));
        };
        if flags & shape::EXPORT != 0 {
            return Ok(None);
        }
        let value = self.slots.data[(rec.start + slot) as usize];
        if value == Val::UNINIT {
            return Ok(None);
        }
        if flags & shape::ACCESSOR != 0 {
            let V::Array(pair) = value.unpack() else {
                return Ok(None);
            };
            let elems = self.elements(pair);
            let get = elems.first().copied().unwrap_or(Val::UNDEFINED);
            let set = elems.get(1).copied().unwrap_or(Val::UNDEFINED);
            let slots = [get, set, Val::bool(flags & shape::ENUMERABLE != 0), Val::bool(flags & shape::CONFIGURABLE != 0)];
            let out = self.new_object(4)?;
            if !self.fill(out, self.intrinsics[PLAIN_ACCESSOR_DESC], &slots)? {
                return Ok(None);
            }
            return Ok(Some(out));
        }
        self.data_descriptor(
            value,
            flags & shape::WRITABLE != 0,
            flags & shape::ENUMERABLE != 0,
            flags & shape::CONFIGURABLE != 0,
        )
    }

    fn property_is_enumerable(&mut self, pool: Pool<'_>, target: Val, key: Val) -> Result<Option<Val>, RunError> {
        let plain = matches!(target.unpack(), V::Object(_) | V::Array(_) | V::Fn(_) | V::Closure(_))
            && matches!(key.unpack(), V::Str(_) | V::Symbol(_) | V::Num(_))
            && self.proxy_id(target).is_none();
        if !plain {
            return Ok(None);
        }
        let atom = self.key(pool, key)?;
        Ok(Some(Val::bool(self.own_flags(pool, target, atom)?.is_some_and(|flags| flags & shape::ENUMERABLE != 0))))
    }

    /// `Function.prototype[Symbol.hasInstance](value)` for a non-proxy, non-bound
    /// callable whose `prototype` is a plain data object and whose chain has no proxies.
    fn direct_has_instance(&mut self, target: Val, value: Val) -> Result<Option<Val>, RunError> {
        if self.proxy_id(target).is_some() {
            return Ok(None);
        }
        let callable = self.constructor(target).is_some() || matches!(target.unpack(), V::Fn(_) | V::Closure(_));
        if !callable {
            return Ok(Some(Val::FALSE));
        }
        if matches!(target.unpack(), V::Fn(_) | V::Closure(_)) && self.function_props(target).is_none() {
            return Ok(None);
        }
        // A bound function asks its target.
        if self.bound_parts(target).is_some() {
            return Ok(None);
        }
        let ReadonlyProp::Value(proto) = self.readonly_prop(target, PROTOTYPE) else {
            return Ok(None);
        };
        let V::Object(proto_idx) = proto.unpack() else {
            return Ok(None);
        };
        let mut current = match value.unpack() {
            V::Object(index) => {
                let rec = self.object(index)?;
                if rec.is_proxy() {
                    return Ok(None);
                }
                self.shapes.proto(rec.shape)
            }
            V::Array(index) => match self.array_proto(index)?.unpack() {
                V::Object(proto) => proto,
                V::Null => shape::NO_PROTO,
                _ => return Ok(None),
            },
            V::Fn(_) | V::Closure(_) => {
                if self.proxy_id(value).is_some() {
                    return Ok(None);
                }
                let Some(props) = self.function_props(value) else {
                    return Ok(None);
                };
                self.shapes.proto(self.object(props)?.shape)
            }
            _ => return Ok(Some(Val::FALSE)),
        };
        while current != shape::NO_PROTO {
            if current == proto_idx {
                return Ok(Some(Val::TRUE));
            }
            let rec = self.object(current)?;
            if rec.is_proxy() {
                return Ok(None);
            }
            current = self.shapes.proto(rec.shape);
        }
        Ok(Some(Val::FALSE))
    }

    /// Whether `value`, which is no proxy, has the private member named by intrinsic
    /// `which`; `None` for a proxy, which the prelude answers.
    fn direct_has_slot(&self, value: Val, which: usize) -> Option<Val> {
        if self.proxy_id(value).is_some() {
            return None;
        }
        let atom = self.intrinsic_symbol_atom(which)?;
        let has = match value.unpack() {
            V::Object(index) => self.shapes.peek(self.objects.get(index)?.shape, atom).is_some(),
            V::Array(index) => {
                let props = self.arrays.get(index)?.props;
                props != NO_OBJECT && self.shapes.peek(self.objects.get(props)?.shape, atom).is_some()
            }
            V::Fn(_) | V::Closure(_) => self
                .function_props(value)
                .and_then(|props| self.objects.get(props))
                .is_some_and(|rec| self.shapes.peek(rec.shape, atom).is_some()),
            _ => false,
        };
        Some(Val::bool(has))
    }

    /// `internalBinding('util').getOwnNonIndexProperties(object, filter)` for a non-proxy
    /// array or object without `EXPORT` properties.
    fn direct_own_non_index_properties(&mut self, pool: Pool<'_>, target: Val, filter_val: Val) -> Result<Option<Val>, RunError> {
        let filter = match filter_val.unpack() {
            V::Undefined => 0u32,
            V::Num(n) => native::to_uint32(n),
            _ => return Ok(None),
        };
        let matches_filter = |flags: u8| {
            (filter & 1 == 0 || flags & shape::WRITABLE != 0)
                && (filter & 2 == 0 || flags & shape::ENUMERABLE != 0)
                && (filter & 4 == 0 || flags & shape::CONFIGURABLE != 0)
        };
        let skip_strings = filter & 8 != 0;
        let skip_symbols = filter & 16 != 0;
        match target.unpack() {
            V::Array(index) => {
                let rec = self.array(index)?;
                let len_flags = if rec.flags & (FROZEN | LENGTH_FIXED) != 0 { 0 } else { shape::WRITABLE };
                let include_length = !skip_strings && matches_filter(len_flags);
                if rec.props == NO_OBJECT {
                    return if include_length {
                        let len_str = self.alloc_bytes(b"length")?;
                        self.new_array(std::iter::once(len_str)).map(Some)
                    } else {
                        self.new_array(std::iter::empty()).map(Some)
                    };
                }
                let mut keys = Vec::new();
                if include_length {
                    keys.push(self.alloc_bytes(b"length")?);
                }
                let props_shape = self.object(rec.props)?.shape;
                if !self.collect_non_index_keys(pool, props_shape, skip_strings, skip_symbols, matches_filter, &mut keys)? {
                    return Ok(None);
                }
                self.new_array(keys.into_iter()).map(Some)
            }
            V::Object(index) => {
                let rec = self.object(index)?;
                if rec.is_proxy() || self.is_global_object(target) {
                    return Ok(None);
                }
                let mut keys = Vec::new();
                if !self.collect_non_index_keys(pool, rec.shape, skip_strings, skip_symbols, matches_filter, &mut keys)? {
                    return Ok(None);
                }
                self.new_array(keys.into_iter()).map(Some)
            }
            _ => Ok(None),
        }
    }

    fn collect_non_index_keys(
        &mut self,
        pool: Pool<'_>,
        shape: u32,
        skip_strings: bool,
        skip_symbols: bool,
        matches_filter: impl Fn(u8) -> bool,
        keys: &mut Vec<Val>,
    ) -> Result<bool, RunError> {
        let properties = self.shapes.properties(shape);
        if !skip_strings {
            let mut buf = Vec::new();
            for &(atom, flags) in &properties {
                if self.is_symbol_atom(atom) {
                    continue;
                }
                if flags & shape::EXPORT != 0 {
                    return Ok(false);
                }
                if index_name(self.atoms.name(pool, atom)).is_some() {
                    continue;
                }
                if matches_filter(flags) {
                    buf.clear();
                    buf.extend_from_slice(self.atoms.name(pool, atom));
                    keys.push(self.alloc_str(&buf)?);
                }
            }
        }
        if !skip_symbols {
            for &(atom, flags) in &properties {
                if self.is_private_atom(atom) {
                    continue;
                }
                let Some(sym) = self.atom_symbol(atom) else {
                    continue;
                };
                if flags & shape::EXPORT != 0 {
                    return Ok(false);
                }
                if matches_filter(flags) {
                    keys.push(sym);
                }
            }
        }
        Ok(true)
    }

    /// `String.prototype.lastIndexOf(searchString, position)` on a primitive string.
    fn string_last_index_of(&self, pool: Pool<'_>, target: Val, args: &[Val]) -> Result<Option<Val>, RunError> {
        let V::Str(s) = target.unpack() else {
            return Ok(None);
        };
        let arg = |i: usize| args.get(i).copied().unwrap_or(Val::UNDEFINED);
        let search = arg(0);
        if matches!(search.unpack(), V::Object(_) | V::Array(_) | V::Fn(_) | V::Closure(_) | V::Symbol(_)) {
            return Ok(None);
        }
        let pos_arg = arg(1);
        let pos = if args.len() <= 1 || pos_arg == Val::UNDEFINED {
            f64::INFINITY
        } else {
            let n = match pos_arg.unpack() {
                V::Num(n) => n,
                V::Bool(_) | V::Null | V::Str(_) => to_number(pool, self, pos_arg)?,
                _ => return Ok(None),
            };
            if n.is_nan() { f64::INFINITY } else { n.trunc() }
        };
        let converted;
        let needle = match search.unpack() {
            V::Str(needle) => units(pool, self, needle),
            _ => {
                converted = self.to_units(pool, search)?;
                Units::Two(&converted)
            }
        };
        let text = units(pool, self, s);
        let len = text.len();
        let max_at = if pos <= 0.0 {
            0
        } else if pos >= len as f64 {
            len
        } else {
            pos as usize
        };
        Ok(Some(match text.rfind(needle, max_at) {
            Some(at) => Val::num(at as f64),
            None => Val::num(-1.0),
        }))
    }

    /// `new WeakRef(target)` for an object, array or function target on a plain `WeakRef`
    /// instance. False, with nothing done, for symbols, invalid targets, or subclasses.
    fn construct_weak_ref(&mut self, this: Val, args: &[Val]) -> Result<bool, RunError> {
        let made = self.intrinsics[PLAIN_WEAK_REF];
        if !self.made_like(this, made) {
            return Ok(false);
        }
        let V::Object(index) = this.unpack() else {
            return Ok(false);
        };
        if (self.object(index)?.capacity as usize) < 1 {
            return Ok(false);
        }
        let target = args.first().copied().unwrap_or(Val::UNDEFINED);
        if !matches!(target.unpack(), V::Object(_) | V::Array(_) | V::Fn(_) | V::Closure(_)) {
            return Ok(false);
        }
        let store = self.weak_new(target)?;
        self.fill(this, made, &[store])
    }

    /// `target.unshift(...items)` on a plain, unrestricted, packed array.
    fn array_unshift(&mut self, target: Val, args: &[Val]) -> Result<Option<Val>, RunError> {
        let V::Array(index) = target.unpack() else {
            return Ok(None);
        };
        let rec = self.array(index)?;
        if args.is_empty() {
            if rec.flags & !CUSTOM_PROTO != 0 {
                return Ok(None);
            }
            return Ok(Some(Val::count(rec.len)));
        }
        if self.proto_indices || rec.flags & !HOLEY != 0 {
            return Ok(None);
        }
        let Some(total) = (rec.len as usize).checked_add(args.len()).filter(|&total| total <= MAX_ARRAY as usize) else {
            return Ok(None);
        };
        if !self.splice_elements(target, 0, 0, args)? {
            return Ok(None);
        }
        Ok(Some(Val::count(total as u32)))
    }

    /// `target.shift()` on a plain, unrestricted, packed array.
    fn array_shift(&mut self, target: Val) -> Result<Option<Val>, RunError> {
        let V::Array(index) = target.unpack() else {
            return Ok(None);
        };
        let rec = self.array(index)?;
        if !self.moves_whole(rec) {
            return Ok(None);
        }
        if rec.len == 0 {
            return Ok(Some(Val::UNDEFINED));
        }
        self.shift_element(index).map(Some)
    }

    /// Property `atom` of plain object `object` by the cache all sites share, filled when it
    /// has none: `undefined` when absent, `None` when it takes more to tell.
    pub(crate) fn shared_data(&mut self, object: Val, atom: u32) -> Result<Option<Val>, RunError> {
        let V::Object(index) = object.unpack() else { return Ok(None) };
        if !self.hostless(object) || self.proxy_id(object).is_some() {
            return Ok(None);
        }
        if let Some((value, _)) = self.get_shared(object, atom) {
            return Ok(Some(value).filter(|&value| value != Val::UNINIT));
        }
        if self.is_global_object(object) || self.callable_protos.contains_key(&index) || !self.reflect_plain(index)? {
            return Ok(None);
        }
        let shape = self.object(index)?.shape;
        self.find(shape, atom)?;
        Ok(self.get_shared(object, atom).map(|(value, _)| value).filter(|&value| value != Val::UNINIT))
    }

    /// What proxy `proxy` holds under `atom` when neither its handler nor that of a proxy it
    /// stands for has a `get`, and it is data. Whom it is read for then makes no difference.
    pub(crate) fn get_trapless(&mut self, pool: Pool<'_>, proxy: Val, atom: u32) -> Result<Option<Val>, RunError> {
        let Some(target) = self.behind(proxy, &[GET])? else { return Ok(None) };
        let key = self.atom_to_val(pool, atom)?;
        self.direct_reflect_get(pool, &[target, key])
    }

    /// Whether proxy `proxy` has `atom`, likewise without a `has`.
    pub(crate) fn has_trapless(&mut self, pool: Pool<'_>, proxy: Val, atom: u32) -> Result<Option<bool>, RunError> {
        let has = self.proxy_trap_atoms(pool)[2];
        let Some(target) = self.behind(proxy, &[has])? else { return Ok(None) };
        let key = self.atom_to_val(pool, atom)?;
        Ok(self.direct_reflect_has(pool, &[target, key])?.map(|found| found == Val::TRUE))
    }

    /// The object behind proxy `proxy`, and those it stands for, when no handler on the way
    /// has a trap of `traps`; `None` when one may, or is revoked.
    fn behind(&mut self, proxy: Val, traps: &[u32]) -> Result<Option<Val>, RunError> {
        let mut at = proxy;
        while let Some((target, handler)) = self.proxy_record(at) {
            if !self.trapless(handler, traps)? {
                return Ok(None);
            }
            at = target;
        }
        Ok(Some(at))
    }

    /// Whether handler `handler` is a plain object without a property of `atoms`, its own or
    /// inherited.
    fn trapless(&mut self, handler: Val, atoms: &[u32]) -> Result<bool, RunError> {
        let V::Object(mut holder) = handler.unpack() else { return Ok(false) };
        while holder != shape::NO_PROTO {
            if self.callable_protos.contains_key(&holder) || !self.reflect_plain(holder)? {
                return Ok(false);
            }
            let shape = self.object(holder)?.shape;
            if atoms.iter().any(|&atom| self.shapes.property(shape, atom).is_some()) {
                return Ok(false);
            }
            holder = self.shapes.proto(shape);
        }
        Ok(true)
    }

    /// `Reflect.get(target, key, receiver)` on an ordinary non-host object or plain array with
    /// a primitive key and no accessors/exports on the path: data is the same for every receiver.
    fn direct_reflect_get(&mut self, pool: Pool<'_>, args: &[Val]) -> Result<Option<Val>, RunError> {
        let target = args.first().copied().unwrap_or(Val::UNDEFINED);
        let key = args.get(1).copied().unwrap_or(Val::UNDEFINED);
        if !is_primitive_key(key) {
            return Ok(None);
        }
        let (atom, mut holder) = match target.unpack() {
            V::Object(index) => (self.key(pool, key)?, index),
            V::Array(index) => {
                let rec = self.array(index)?;
                if let Some(i) = array_index(key) {
                    if rec.flags & INDEX_PROPS != 0 {
                        return Ok(None);
                    }
                    if i < rec.len {
                        let val = self.slots.data[(rec.start + i) as usize];
                        if val != Val::HOLE {
                            return Ok(Some(val));
                        }
                    } else if !self.proto_indices && rec.flags & CUSTOM_PROTO == 0 {
                        return Ok(Some(Val::UNDEFINED));
                    }
                    return Ok(None);
                }
                let atom = self.key(pool, key)?;
                if atom == LENGTH {
                    return Ok(Some(Val::num(f64::from(self.len_of(index, &rec)))));
                }
                if index_name(self.atoms.name(pool, atom)).is_some() {
                    return Ok(None);
                }
                if rec.props != NO_OBJECT {
                    let props = self.object(rec.props)?;
                    if let Some((slot, flags)) = self.shapes.property(props.shape, atom) {
                        if flags & (shape::ACCESSOR | shape::EXPORT) != 0 {
                            return Ok(None);
                        }
                        let val = self.slots.data[(props.start + slot) as usize];
                        if val == Val::UNINIT {
                            return Ok(None);
                        }
                        return Ok(Some(val));
                    }
                }
                let proto = match self.array_proto(index)?.unpack() {
                    V::Object(proto) => proto,
                    V::Null => shape::NO_PROTO,
                    _ => return Ok(None),
                };
                (atom, proto)
            }
            _ => return Ok(None),
        };
        while holder != shape::NO_PROTO {
            let rec = self.object(holder)?;
            if self.callable_protos.contains_key(&holder) || !self.keeps_plainly(holder)? {
                return Ok(None);
            }
            if let Some((slot, flags)) = self.shapes.property(rec.shape, atom) {
                if flags & (shape::ACCESSOR | shape::EXPORT) != 0 || self.may_map(pool, holder, atom)? {
                    return Ok(None);
                }
                let val = self.slots.data[(rec.start + slot) as usize];
                if val == Val::UNINIT {
                    return Ok(None);
                }
                return Ok(Some(val));
            }
            holder = self.shapes.proto(rec.shape);
        }
        Ok(Some(Val::UNDEFINED))
    }

    /// `Reflect.set(target, key, value, receiver)` on an ordinary non-proxy, non-host
    /// object with a primitive key and data properties only, for itself or for a proxy of it that
    /// leaves its properties to it.
    fn direct_reflect_set(&mut self, pool: Pool<'_>, args: &[Val]) -> Result<Option<Val>, RunError> {
        let target = args.first().copied().unwrap_or(Val::UNDEFINED);
        let V::Object(index) = target.unpack() else {
            return Ok(None);
        };
        if let Some(&receiver) = args.get(3)
            && receiver != target
        {
            let [_, descriptor, _, define, _] = self.proxy_trap_atoms(pool);
            let own = match self.proxy_record(receiver) {
                Some((of, handler)) => of == target && self.trapless(handler, &[descriptor, define])?,
                None => false,
            };
            if !own {
                return Ok(None);
            }
        }
        let key = args.get(1).copied().unwrap_or(Val::UNDEFINED);
        if !is_primitive_key(key) {
            return Ok(None);
        }
        if self.object(index)?.is_proxy() {
            let value = args.get(2).copied().unwrap_or(Val::UNDEFINED);
            let atom = self.key(pool, key)?;
            return Ok(self.try_proxy_set_trapless(pool, target, atom, value)?.then_some(Val::TRUE));
        }
        if target == self.intrinsics[ARRAY_PROTO] || target == self.intrinsics[OBJECT_PROTO] || !self.reflect_plain(index)? {
            return Ok(None);
        }
        let rec = self.object(index)?;
        let value = args.get(2).copied().unwrap_or(Val::UNDEFINED);
        let atom = self.key(pool, key)?;
        if let Some((slot, flags)) = self.shapes.property(rec.shape, atom) {
            if flags & (shape::ACCESSOR | shape::EXPORT) != 0 {
                return Ok(None);
            }
            if flags & shape::WRITABLE == 0 {
                return Ok(Some(Val::FALSE));
            }
            self.slots.data[(rec.start + slot) as usize] = value;
            return Ok(Some(Val::TRUE));
        }
        let mut holder = self.shapes.proto(rec.shape);
        while holder != shape::NO_PROTO {
            let proto = self.object(holder)?;
            if self.callable_protos.contains_key(&holder) || !self.reflect_plain(holder)? {
                return Ok(None);
            }
            if let Some((_, flags)) = self.shapes.property(proto.shape, atom) {
                if flags & (shape::ACCESSOR | shape::EXPORT) != 0 {
                    return Ok(None);
                }
                if flags & shape::WRITABLE == 0 {
                    return Ok(Some(Val::FALSE));
                }
                break;
            }
            holder = self.shapes.proto(proto.shape);
        }
        if !self.shapes.extensible(rec.shape) {
            return Ok(Some(Val::FALSE));
        }
        self.add_own(pool, index, atom, value, shape::DATA)?;
        Ok(Some(Val::TRUE))
    }

    /// `Reflect.has(target, key)` on an ordinary non-proxy, non-host object with a
    /// primitive key and no proxies, hosts, arrays, or exports on the lookup path.
    fn direct_reflect_has(&mut self, pool: Pool<'_>, args: &[Val]) -> Result<Option<Val>, RunError> {
        let target = args.first().copied().unwrap_or(Val::UNDEFINED);
        let V::Object(index) = target.unpack() else {
            return Ok(None);
        };
        let key = args.get(1).copied().unwrap_or(Val::UNDEFINED);
        if !is_primitive_key(key) {
            return Ok(None);
        }
        if !self.reflect_plain(index)? {
            return Ok(None);
        }
        let atom = self.key(pool, key)?;
        let mut holder = index;
        while holder != shape::NO_PROTO {
            let rec = self.object(holder)?;
            if self.callable_protos.contains_key(&holder) || !self.reflect_plain(holder)? {
                return Ok(None);
            }
            if let Some((_, flags)) = self.shapes.property(rec.shape, atom) {
                if flags & shape::EXPORT != 0 {
                    return Ok(None);
                }
                return Ok(Some(Val::TRUE));
            }
            holder = self.shapes.proto(rec.shape);
        }
        Ok(Some(Val::FALSE))
    }

    /// `Reflect.ownKeys(target)` without a proxy: what the prelude's `allOwnKeys` reads.
    fn direct_reflect_own_keys(&mut self, pool: Pool<'_>, target: Val) -> Result<Option<Val>, RunError> {
        if !matches!(target.unpack(), V::Object(_) | V::Array(_) | V::Fn(_) | V::Closure(_)) || self.proxy_id(target).is_some() {
            return Ok(None);
        }
        let mut keys = self.own_names(pool, target, super::Names::All)?;
        keys.extend(self.own_symbols(pool, target)?);
        self.new_array(keys.into_iter()).map(Some)
    }

    /// `Reflect.getPrototypeOf(target)` for any non-proxy object, array, or function.
    fn direct_reflect_get_prototype_of(&mut self, pool: Pool<'_>, target: Val) -> Result<Option<Val>, RunError> {
        if !matches!(target.unpack(), V::Object(_) | V::Array(_) | V::Fn(_) | V::Closure(_)) || self.proxy_id(target).is_some() {
            return Ok(None);
        }
        self.prototype_of(pool, target).map(Some)
    }

    /// Whether object `index` keeps its own properties as a plain object does, for the
    /// `Reflect` directs: no proxy, host, class, global or `arguments` object.
    fn reflect_plain(&mut self, index: u32) -> Result<bool, RunError> {
        Ok(self.keeps_plainly(index)? && self.arguments_map(index)?.is_none())
    }

    /// [reflect_plain](Self::reflect_plain), or a sloppy function's `arguments`.
    fn keeps_plainly(&self, index: u32) -> Result<bool, RunError> {
        let value = Val::object(index);
        let rec = self.object(index)?;
        Ok(!rec.is_proxy()
            && !rec.is_host()
            && !self.is_global_object(value)
            && self.constructor(value).is_none())
    }

    /// Handler `handler`'s `apply`, when that is data, for stack traces.
    pub(crate) fn apply_trap(&self, handler: Val) -> Option<Val> {
        self.data_get_readonly(handler, self.proxy_traps?[4])
    }

    /// The atoms of `set`, `getOwnPropertyDescriptor`, `has`, `defineProperty` and `apply`.
    pub(crate) fn proxy_trap_atoms(&mut self, pool: Pool<'_>) -> [u32; 5] {
        *self.proxy_traps.get_or_insert_with(|| {
            ["set", "getOwnPropertyDescriptor", "has", "defineProperty", "apply"].map(|name| {
                let name: Vec<u16> = name.encode_utf16().collect();
                self.atoms.intern(pool, &name)
            })
        })
    }

    /// Direct `[[Set]]` on a non-revoked ordinary `Proxy` whose plain handler has none of
    /// `set`, `getOwnPropertyDescriptor`, or `defineProperty` on its prototype chain,
    /// targeting a plain ordinary object. Returns `Ok(true)` when written, or `Ok(false)`
    /// with nothing changed when the prelude must handle it.
    pub(crate) fn try_proxy_set_trapless(
        &mut self,
        pool: Pool<'_>,
        proxy: Val,
        atom: u32,
        value: Val,
    ) -> Result<bool, RunError> {
        if self.private_atoms.contains(&atom) {
            return Ok(false);
        }
        let [set, descriptor, _, define, _] = self.proxy_trap_atoms(pool);
        let Some(target) = self.behind(proxy, &[set, descriptor, define])? else { return Ok(false) };
        let V::Object(target_idx) = target.unpack() else {
            return Ok(false);
        };
        if target == self.intrinsics[ARRAY_PROTO]
            || target == self.intrinsics[OBJECT_PROTO]
            || self.callable_protos.contains_key(&target_idx)
            || !self.reflect_plain(target_idx)?
        {
            return Ok(false);
        }
        let target_rec = self.object(target_idx)?;
        if let Some((slot, flags)) = self.shapes.property(target_rec.shape, atom) {
            if flags & (shape::ACCESSOR | shape::EXPORT) != 0 || flags & shape::WRITABLE == 0 {
                return Ok(false);
            }
            self.slots.data[(target_rec.start + slot) as usize] = value;
            return Ok(true);
        }
        let mut proto_holder = self.shapes.proto(target_rec.shape);
        while proto_holder != shape::NO_PROTO {
            if self.callable_protos.contains_key(&proto_holder) || !self.reflect_plain(proto_holder)? {
                return Ok(false);
            }
            let proto = self.object(proto_holder)?;
            if let Some((_, flags)) = self.shapes.property(proto.shape, atom) {
                if flags & (shape::ACCESSOR | shape::EXPORT) != 0 || flags & shape::WRITABLE == 0 {
                    return Ok(false);
                }
                break;
            }
            proto_holder = self.shapes.proto(proto.shape);
        }
        if !self.shapes.extensible(target_rec.shape) {
            return Ok(false);
        }
        self.add_own(pool, target_idx, atom, value, shape::DATA)?;
        Ok(true)
    }

    /// Whether the iterator helper intrinsics are registered.
    fn iter_helper_ready(&self) -> bool {
        self.intrinsics[PLAIN_ITER_RECORD] != Val::UNDEFINED
    }

    /// Start index in `slots.data` of a `HelperState` object matching `PLAIN_HELPER_STATE`.
    #[inline(always)]
    fn helper_state_start(&self, state: Val) -> Option<usize> {
        let rec = self.objects.get(state.as_object()?)?;
        let tmpl = self.objects.get(self.intrinsics[PLAIN_HELPER_STATE].as_object()?)?;
        (rec.shape == tmpl.shape).then_some(rec.start as usize)
    }

    /// Start index in `slots.data` of an `IterRecord` object matching `PLAIN_ITER_RECORD`.
    #[inline(always)]
    fn iter_record_start(&self, record: Val) -> Option<usize> {
        let rec = self.objects.get(record.as_object()?)?;
        let tmpl = self.objects.get(self.intrinsics[PLAIN_ITER_RECORD].as_object()?)?;
        (rec.shape == tmpl.shape).then_some(rec.start as usize)
    }

    /// Private `helperSlot` value on `helper`, when `helper` is a non-proxy object with it.
    fn helper_state_of(&mut self, pool: Pool<'_>, helper: Val) -> Result<Option<Val>, RunError> {
        let Some(rec) = helper.as_object().and_then(|i| self.objects.get(i)).copied() else {
            return Ok(None);
        };
        if rec.is_proxy() {
            return Ok(None);
        }
        let atom = self.key(pool, self.intrinsics[HELPER_SLOT])?;
        Ok(self.shapes.property(rec.shape, atom).map(|(slot, _)| self.slots.data[(rec.start + slot) as usize]))
    }

    /// Slot indices `(iterated, next_index, kind)` of an `ArrayIterator` in `slots.data`.
    fn array_iter_slots(&mut self, pool: Pool<'_>, iterator: Val) -> Result<Option<(usize, usize, usize)>, RunError> {
        let Some(rec) = iterator.as_object().and_then(|i| self.objects.get(i)).copied() else {
            return Ok(None);
        };
        if rec.is_proxy() {
            return Ok(None);
        }
        let start = rec.start as usize;
        if let Some(sample) = self.intrinsics[PLAIN_ARRAY_ITERATOR].as_object().and_then(|i| self.objects.get(i))
            && rec.shape == sample.shape
        {
            return Ok(Some((start, start + 1, start + 2)));
        }
        let mut slots = [0usize; 3];
        for (slot, symbol) in slots.iter_mut().zip([ITERATED_SLOT, NEXT_INDEX_SLOT, KIND_SLOT]) {
            let atom = self.key(pool, self.intrinsics[symbol])?;
            let Some((at, _)) = self.shapes.property(rec.shape, atom) else {
                return Ok(None);
            };
            *slot = start + at as usize;
        }
        Ok(Some((slots[0], slots[1], slots[2])))
    }

    /// Inspects `target` for a chain of built-in `map`/`filter`/`take`/`drop` helpers over
    /// an `ArrayIterator` whose source is a real array. Returns `(source, stages)` with
    /// `stages` ordered innermost to outermost, or `None` with nothing done.
    pub(crate) fn iter_chain_inspect(&mut self, pool: Pool<'_>, target: Val) -> Result<Option<(Val, Vec<(Val, Val)>)>, RunError> {
        use helper_slot::*;
        if !self.iter_helper_ready() {
            return Ok(None);
        }
        let V::Object(index) = target.unpack() else {
            return Ok(None);
        };
        if self.object(index)?.is_proxy() {
            return Ok(None);
        }
        let Some(outer_next) = self.data_get(target, NEXT) else {
            return Ok(None);
        };
        let array_next = self.intrinsics[ARRAY_ITERATOR_NEXT];
        if outer_next == array_next {
            let Some((iter_slot, _, _)) = self.array_iter_slots(pool, target)? else {
                return Ok(None);
            };
            if !matches!(self.slots.data[iter_slot].unpack(), V::Array(_)) {
                return Ok(None);
            }
            return Ok(Some((target, Vec::new())));
        }
        let helper_next = self.intrinsics[HELPER_NEXT];
        if outer_next != helper_next {
            return Ok(None);
        }
        let mut stages = Vec::new();
        let mut cur = target;
        let source = loop {
            if stages.len() >= 64 {
                return Ok(None);
            }
            let Some(state) = self.helper_state_of(pool, cur)? else {
                return Ok(None);
            };
            let Some(s_start) = self.helper_state_start(state) else {
                return Ok(None);
            };
            let kind = match self.slots.data[s_start + KIND].as_int() {
                Some(k) if (KIND_MAP..=KIND_DROP).contains(&k) => k,
                _ => return Ok(None),
            };
            if self.slots.data[s_start + RUNNING] != Val::FALSE
                || self.slots.data[s_start + PHASE].as_int() == Some(PHASE_DONE)
            {
                return Ok(None);
            }
            if matches!(kind, KIND_TAKE | KIND_DROP) && self.slots.data[s_start + LEFT].as_num().is_none() {
                return Ok(None);
            }
            let record = self.slots.data[s_start + RECORD];
            let Some(r_start) = self.iter_record_start(record) else {
                return Ok(None);
            };
            let next_iter = self.slots.data[r_start + REC_ITERATOR];
            let next_fn = self.slots.data[r_start + REC_NEXT];
            let next_src = self.slots.data[r_start + REC_SOURCE];
            stages.push((cur, state));
            if next_fn == helper_next {
                if self.helper_state_of(pool, next_iter)? != Some(next_src) {
                    return Ok(None);
                }
                cur = next_iter;
            } else if next_fn == array_next {
                if next_src != next_iter {
                    return Ok(None);
                }
                let Some((iter_slot, _, _)) = self.array_iter_slots(pool, next_iter)? else {
                    return Ok(None);
                };
                if !matches!(self.slots.data[iter_slot].unpack(), V::Array(_)) {
                    return Ok(None);
                }
                break next_iter;
            } else {
                return Ok(None);
            }
        };
        stages.reverse();
        Ok(Some((source, stages)))
    }

    #[inline(always)]
    pub(crate) fn helper_slot_get(&self, state: Val, field: usize) -> Option<Val> {
        Some(self.slots.data[self.helper_state_start(state)? + field])
    }

    #[inline(always)]
    pub(crate) fn helper_slot_set(&mut self, state: Val, field: usize, value: Val) -> bool {
        let Some(start) = self.helper_state_start(state) else {
            return false;
        };
        self.slots.data[start + field] = value;
        true
    }

    pub(crate) fn helper_return_is_default(&mut self, helper: Val) -> bool {
        self.data_get(helper, RETURN) == Some(self.intrinsics[HELPER_RETURN])
    }

    pub(crate) fn source_return_is_absent(&mut self, source: Val) -> bool {
        matches!(self.data_get(source, RETURN), Some(v) if v == Val::UNDEFINED || v == Val::NULL)
    }

    /// Advances `ArrayIterator` `source` by one step, as `arrayAdvance` does.
    pub(crate) fn array_iter_pull(&mut self, pool: Pool<'_>, source: Val) -> Result<ArrayIterPull, RunError> {
        let Some((iter_slot, next_slot, kind_slot)) = self.array_iter_slots(pool, source)? else {
            return Ok(ArrayIterPull::Done);
        };
        let items = self.slots.data[iter_slot];
        let V::Array(arr_idx) = items.unpack() else {
            return Ok(ArrayIterPull::Done);
        };
        let idx = self.slots.data[next_slot].as_num().unwrap_or(0.0) as u32;
        let len = self.array_len(arr_idx);
        if idx >= len {
            self.slots.data[iter_slot] = Val::UNDEFINED;
            return Ok(ArrayIterPull::Done);
        }
        self.slots.data[next_slot] = Val::count(idx + 1);
        let kind = self.slots.data[kind_slot].as_num().unwrap_or(0.0) as u32;
        if kind == 1 {
            return Ok(ArrayIterPull::Item(Val::count(idx)));
        }
        match self.own_item(arr_idx, idx) {
            Some(val) if kind == 0 => Ok(ArrayIterPull::Item(val)),
            Some(val) => Ok(ArrayIterPull::Item(self.new_array([Val::count(idx), val].into_iter())?)),
            None => Ok(ArrayIterPull::Missing { items, index: idx, kind }),
        }
    }

    /// `target.toLowerCase()` or `target.toUpperCase()` for primitive ASCII and Latin-1 strings.
    /// Declines non-strings, non-Latin-1 units, and `toUpperCase` of U+00B5, U+00DF, or U+00FF.
    pub(crate) fn change_case_latin1(&mut self, pool: Pool<'_>, target: Val, upper: bool) -> Result<Option<Val>, RunError> {
        let V::Str(s) = target.unpack() else {
            return Ok(None);
        };
        match s {
            S::Short(text) => {
                let bytes = text.bytes();
                let changed = if upper {
                    let ascii = bytes.is_ascii();
                    if !ascii && bytes.iter().any(|&b| is_latin1_upper_special(b)) {
                        return Ok(None);
                    }
                    bytes.iter().any(|&b| if ascii { b.is_ascii_lowercase() } else { is_latin1_lower(b) })
                } else {
                    bytes.iter().any(|&b| is_latin1_upper(b))
                };
                if !changed {
                    return Ok(Some(target));
                }
                let mut out = [0u8; MAX_SHORT];
                for (dst, &b) in out[..bytes.len()].iter_mut().zip(bytes) {
                    *dst = if upper { latin1_to_upper(b) } else { latin1_to_lower(b) };
                }
                Ok(Some(Short::new(&out[..bytes.len()]).map_or(Val::str(crate::value::EMPTY), Val::short)))
            }
            S::Const(id) => {
                let words = pool.get(id);
                let Some(changed) = check_wide_latin1_case(words, upper) else {
                    return Ok(None);
                };
                if !changed {
                    return Ok(Some(target));
                }
                let len = words.len();
                if len <= MAX_SHORT {
                    return Ok(Some(short_latin1_case_from_words(words, upper)));
                }
                let block = self.new_block(len, false)?;
                let dst_start = self.blocks.items[block as usize].start as usize;
                write_latin1_case_from_words(words, &mut self.bytes.data[dst_start..dst_start + len], upper);
                self.string_prefix(block, len).map(Some)
            }
            S::Heap { block: src_block, len } => {
                let rec = self.blocks.items[src_block as usize];
                let src_start = rec.start as usize;
                let len = (if len == LONG_STR { rec.used } else { len }) as usize;
                if rec.wide() {
                    let words = &self.units.data[src_start..src_start + len];
                    let Some(changed) = check_wide_latin1_case(words, upper) else {
                        return Ok(None);
                    };
                    if !changed {
                        return Ok(Some(target));
                    }
                    if len <= MAX_SHORT {
                        return Ok(Some(short_latin1_case_from_words(words, upper)));
                    }
                    let dst_block = self.new_block(len, false)?;
                    let dst_start = self.blocks.items[dst_block as usize].start as usize;
                    write_latin1_case_from_words(
                        &self.units.data[src_start..src_start + len],
                        &mut self.bytes.data[dst_start..dst_start + len],
                        upper,
                    );
                    self.string_prefix(dst_block, len).map(Some)
                } else {
                    let bytes = &self.bytes.data[src_start..src_start + len];
                    let (first, ascii) = if upper {
                        let ascii = bytes.is_ascii();
                        if !ascii && bytes.iter().any(|&b| is_latin1_upper_special(b)) {
                            return Ok(None);
                        }
                        let first = bytes.iter().position(|&b| if ascii { b.is_ascii_lowercase() } else { is_latin1_lower(b) });
                        (first, ascii)
                    } else {
                        (bytes.iter().position(|&b| is_latin1_upper(b)), false)
                    };
                    let Some(first) = first else {
                        return Ok(Some(target));
                    };
                    if len <= MAX_SHORT {
                        let mut out = [0u8; MAX_SHORT];
                        for (dst, &b) in out[..len].iter_mut().zip(bytes) {
                            *dst = if upper { latin1_to_upper(b) } else { latin1_to_lower(b) };
                        }
                        return Ok(Some(Short::new(&out[..len]).map_or(Val::str(crate::value::EMPTY), Val::short)));
                    }
                    let dst_block = self.new_block(len, false)?;
                    let dst_start = self.blocks.items[dst_block as usize].start as usize;
                    self.bytes.data.copy_within(src_start..src_start + len, dst_start);
                    let tail = &mut self.bytes.data[dst_start + first..dst_start + len];
                    if upper {
                        if ascii {
                            tail.make_ascii_uppercase();
                        } else {
                            for b in tail {
                                *b = latin1_to_upper(*b);
                            }
                        }
                    } else {
                        for b in tail {
                            *b = latin1_to_lower(*b);
                        }
                    }
                    self.string_prefix(dst_block, len).map(Some)
                }
            }
        }
    }
}

#[inline(always)]
fn is_latin1_upper(b: u8) -> bool {
    b.is_ascii_uppercase() || (0xC0..=0xDE).contains(&b) && b != 0xD7
}

#[inline(always)]
fn is_latin1_lower(b: u8) -> bool {
    b.is_ascii_lowercase() || (0xE0..=0xFE).contains(&b) && b != 0xF7
}

/// Latin-1 bytes whose `toUpperCase` leaves 1-to-1 Latin-1:
/// U+00B5 -> U+039C, U+00DF -> "SS", U+00FF -> U+0178.
#[inline(always)]
fn is_latin1_upper_special(b: u8) -> bool {
    matches!(b, 0xB5 | 0xDF | 0xFF)
}

#[inline(always)]
fn latin1_to_lower(b: u8) -> u8 {
    if is_latin1_upper(b) { b | 0x20 } else { b }
}

#[inline(always)]
fn latin1_to_upper(b: u8) -> u8 {
    if is_latin1_lower(b) { b & !0x20 } else { b }
}

/// `None` if `words` has a unit above 0xFF or a special `toUpperCase` Latin-1 unit;
/// otherwise whether any unit changes case.
fn check_wide_latin1_case(words: &[u16], upper: bool) -> Option<bool> {
    let or_all = words.iter().fold(0u16, |all, &u| all | u);
    if or_all >= 256 {
        return None;
    }
    let ascii = or_all < 128;
    if upper {
        if !ascii && words.iter().any(|&u| is_latin1_upper_special(u as u8)) {
            return None;
        }
        Some(words.iter().any(|&u| if ascii { (u as u8).is_ascii_lowercase() } else { is_latin1_lower(u as u8) }))
    } else {
        Some(words.iter().any(|&u| if ascii { (u as u8).is_ascii_uppercase() } else { is_latin1_upper(u as u8) }))
    }
}

fn short_latin1_case_from_words(words: &[u16], upper: bool) -> Val {
    let mut out = [0u8; MAX_SHORT];
    write_latin1_case_from_words(words, &mut out[..words.len()], upper);
    Short::new(&out[..words.len()]).map_or(Val::str(crate::value::EMPTY), Val::short)
}

fn write_latin1_case_from_words(words: &[u16], dst: &mut [u8], upper: bool) {
    if upper {
        for (d, &u) in dst.iter_mut().zip(words) {
            *d = latin1_to_upper(u as u8);
        }
    } else {
        for (d, &u) in dst.iter_mut().zip(words) {
            *d = latin1_to_lower(u as u8);
        }
    }
}

/// Slot offsets and constants for `HelperState` and `IterRecord` in `builtins/iterator_helpers.ts`.
pub(crate) mod helper_slot {
    pub(crate) const KIND: usize = 0;
    pub(crate) const PHASE: usize = 2;
    pub(crate) const RUNNING: usize = 3;
    pub(crate) const RECORD: usize = 4;
    pub(crate) const MAPPER: usize = 5;
    pub(crate) const INDEX: usize = 6;
    pub(crate) const LEFT: usize = 7;

    pub(crate) const KIND_MAP: i32 = 0;
    pub(crate) const KIND_FILTER: i32 = 1;
    pub(crate) const KIND_TAKE: i32 = 2;
    pub(crate) const KIND_DROP: i32 = 3;

    pub(crate) const PHASE_YIELD: i32 = 1;
    pub(crate) const PHASE_DONE: i32 = 2;

    pub(crate) const REC_ITERATOR: usize = 0;
    pub(crate) const REC_NEXT: usize = 1;
    pub(crate) const REC_SOURCE: usize = 3;
}

/// Outcome of advancing an `ArrayIterator` one step.
pub(crate) enum ArrayIterPull {
    Done,
    Item(Val),
    /// Element `index` of `items` is a hole or accessor; `kind` is 0 (`values`) or 2 (`entries`).
    Missing { items: Val, index: u32, kind: u32 },
}

/// Whether `key` converts to a property key without running JavaScript.
#[inline]
fn is_primitive_key(key: Val) -> bool {
    matches!(
        key.unpack(),
        V::Str(_) | V::Symbol(_) | V::Num(_) | V::Bool(_) | V::Undefined | V::Null | V::BigInt(_)
    )
}

fn uri_reserved_or_hash(b: u8) -> bool {
    matches!(b, b';' | b'/' | b'?' | b':' | b'@' | b'&' | b'=' | b'+' | b'$' | b',' | b'#')
}

fn uri_unescaped(b: u8, component: bool) -> bool {
    b.is_ascii_alphanumeric()
        || matches!(b, b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')')
        || (!component && uri_reserved_or_hash(b))
}

fn push_pct(out: &mut Vec<u8>, byte: u8) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    out.push(b'%');
    out.push(HEX[(byte >> 4) as usize]);
    out.push(HEX[(byte & 0xF) as usize]);
}

fn hex_nibble(unit: u16) -> Option<u8> {
    match unit {
        0x30..=0x39 => Some((unit - 0x30) as u8),
        0x41..=0x46 => Some((unit - 0x37) as u8),
        0x61..=0x66 => Some((unit - 0x57) as u8),
        _ => None,
    }
}

/// How many argument counts [`Heap::arguments_object`] remembers the structure of.
const ARGUMENT_SHAPES: usize = 16;
