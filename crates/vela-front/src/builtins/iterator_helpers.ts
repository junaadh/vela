// `Iterator`, its helpers, `Iterator.from` and `Iterator.concat`. `Iterator.prototype` is
// `%IteratorPrototype%` (`IteratorBase.prototype`). Helpers are state objects, so
// `return` before the first `next` still closes the underlying iterator.
// Part of the prelude: see `builtins` in vela-front/src/lib.rs for the order.

const helperSlot: unique symbol = __vela_native("newPrivateSymbol", "IteratorHelper");
const wrapSlot: unique symbol = __vela_native("newPrivateSymbol", "WrapForValidIterator");

const IteratorHelperPrototype: object = __vela_native("createObject", IteratorBase.prototype);
const WrapForValidIteratorPrototype: object = __vela_native("createObject", IteratorBase.prototype);

// Kept from load: a program that replaces these does not change what the setters do.
const iteratorOwnDescriptor = Object.getOwnPropertyDescriptor;
const iteratorDefineOwn = Object.defineProperty;

const START = 0;
const YIELD = 1;
const DONE = 2;
const MAP = 0;
const FILTER = 1;
const TAKE = 2;
const DROP = 3;
const FLATMAP = 4;
const CONCAT = 5;

interface IterRecord {
  iterator: object;
  next: unknown;
  pull: (source: unknown) => unknown;
  source: unknown;
}

interface ConcatItem {
  iterable: object;
  method: unknown;
}

interface HelperState {
  kind: number;
  step: (state: HelperState) => unknown;
  phase: number;
  running: boolean;
  record: IterRecord | undefined;
  mapper: unknown;
  index: number;
  left: number;
  inner: IterRecord | undefined;
  items: ConcatItem[] | undefined;
  at: number;
  opened: boolean;
}

interface WrapState {
  record: IterRecord;
}

const doneResult = (): IteratorResult<undefined> => ({ value: undefined, done: true });

// V8's incompatible-receiver text: a data `@@toStringTag`, else `#<Object>` on a plain
// object, else `[object Object]`. Accessors such as `Iterator.prototype`'s tag are skipped.
function helperReceiver(value: unknown): string {
  if (value === null || (typeof value !== "object" && typeof value !== "function")) {
    return shownText(value);
  }
  let at: object | null = value;
  while (at !== null) {
    const flags = __vela_native("propertyFlags", at, Symbol.toStringTag);
    if (flags >= 0) {
      if ((flags & 8) === 0) {
        const tag = (at as Properties)[Symbol.toStringTag];
        if (typeof tag === "string") {
          return "[object " + tag + "]";
        }
      }
      break;
    }
    at = __vela_native("prototypeOf", at);
  }
  return __vela_native("prototypeOf", value) === Object.prototype ? "#<Object>" : "[object Object]";
}

function helperState(receiver: unknown, method: string): HelperState {
  if (!isObject(receiver) || !__vela_native("privateHas", receiver, helperSlot)) {
    throw new TypeError(
      "Method Iterator Helper.prototype." + method + " called on incompatible receiver " + helperReceiver(receiver),
    );
  }
  return __vela_native("privateGet", receiver, helperSlot) as HelperState;
}

function wrapState(receiver: unknown, method: string): WrapState {
  if (!isObject(receiver) || !__vela_native("privateHas", receiver, wrapSlot)) {
    throw new TypeError(
      "Method %WrapForValidIteratorPrototype%." + method + " called on incompatible receiver " + helperReceiver(receiver),
    );
  }
  return __vela_native("privateGet", receiver, wrapSlot) as WrapState;
}

function iteratorObject(value: unknown, message: string): object {
  if (!isObject(value)) {
    throw new TypeError(message);
  }
  return value;
}

// Generic pull: runs the iterator protocol and reads `value` only when not done.
function pullGeneric(source: unknown): unknown {
  const step = iteratorStep(source as IterRecord);
  return step === undefined ? ITERATION_END : step.value;
}

// GetIteratorDirect: `next` is read once, and not checked until it is called.
function iteratorDirect(iterator: object): IterRecord {
  const next = (iterator as Properties).next;
  if (next === arrayIteratorNext && isArrayIterator(iterator)) {
    return { iterator, next, pull: arrayAdvance, source: iterator };
  }
  if (next === helperNext && __vela_native("privateHas", iterator, helperSlot)) {
    return {
      iterator,
      next,
      pull: pullHelper,
      source: __vela_native("privateGet", iterator, helperSlot),
    };
  }
  const record: IterRecord = { iterator, next, pull: pullGeneric, source: undefined };
  record.source = record;
  return record;
}

function notCallable(value: unknown, key: string, owner: object): never {
  throw new TypeError(
    "'" + shownText(value) + "' returned for property '" + key + "' of object '" + describeReceiver(owner) + "' is not a function",
  );
}

// IteratorClose after a throw: `return` errors are dropped.
function closeAbrupt(iterator: object): void {
  try {
    const close = (iterator as Properties).return;
    if (close !== undefined && close !== null) {
      __vela_call(close, iterator);
    }
  } catch (ignored) {
    // The original throw wins.
  }
}

// IteratorClose after a normal completion: `return` must give an object.
function closeNormal(iterator: object): void {
  const close = (iterator as Properties).return;
  if (close === undefined || close === null) {
    return;
  }
  if (typeof close !== "function") {
    notCallable(close, "return", iterator);
  }
  const result = __vela_call(close, iterator);
  if (!isObject(result)) {
    throw new TypeError("return called on non-object");
  }
}

function closeAbruptThen(iterator: object, error: unknown): never {
  closeAbrupt(iterator);
  throw error;
}

// One step: the result object, or `undefined` when `done` is true. `value` is left unread.
function iteratorStep(record: IterRecord): Properties | undefined {
  if (typeof record.next !== "function") {
    throw new TypeError(shownValue(record.next) + " is not a function");
  }
  const result = __vela_call(record.next, record.iterator);
  if (!isObject(result)) {
    throw new TypeError("Iterator result " + shownText(result) + " is not an object");
  }
  return (result as Properties).done ? undefined : (result as Properties);
}

// One step without reading `value` on a generic iterator (used by `drop`).
function iteratorSkip(record: IterRecord): boolean {
  if (record.pull === pullGeneric) {
    return iteratorStep(record) !== undefined;
  }
  const pull = record.pull;
  return pull(record.source) !== ITERATION_END;
}

function requireCallable(iterator: object, fn: unknown, flat: boolean): void {
  if (typeof fn === "function") {
    return;
  }
  closeAbruptThen(
    iterator,
    new TypeError(flat ? "Iterator.prototype.flatMap is not a function" : shownValue(fn) + " is not a function"),
  );
}

// ToNumber, then NaN, a finite value past 2^53-1, or a negative integer closes and throws.
function iteratorLimit(iterator: object, limit: unknown): number {
  let number: number;
  try {
    number = toNumber(limit);
  } catch (error) {
    closeAbruptThen(iterator, error);
  }
  const integer = number !== number ? number : __vela_native("trunc", number);
  if (number !== number || (number - number === 0 && number > 9007199254740991) || integer < 0) {
    closeAbruptThen(iterator, new RangeError(shownText(limit) + " must be positive"));
  }
  return integer;
}

function makeHelper(state: HelperState): object {
  const helper = __vela_native("createObject", IteratorHelperPrototype);
  __vela_native("privateAdd", helper, helperSlot, state);
  return helper;
}

function freshHelper(
  kind: number,
  step: (state: HelperState) => unknown,
  record: IterRecord,
  mapper: unknown,
  left: number,
): object {
  return makeHelper({
    kind,
    step,
    phase: START,
    running: false,
    record,
    mapper,
    index: 0,
    left,
    inner: undefined,
    items: undefined,
    at: 0,
    opened: false,
  });
}

function closeHelper(state: HelperState): void {
  if (state.kind === FLATMAP && state.inner !== undefined) {
    const inner = state.inner;
    state.inner = undefined;
    try {
      closeNormal(inner.iterator);
    } catch (error) {
      if (state.record !== undefined) {
        closeAbrupt(state.record.iterator);
      }
      throw error;
    }
  }
  if (state.kind === CONCAT) {
    if (state.opened && state.record !== undefined) {
      closeNormal(state.record.iterator);
    }
    return;
  }
  if (state.record !== undefined) {
    closeNormal(state.record.iterator);
  }
}

function openConcat(state: HelperState): boolean {
  const items = state.items as ConcatItem[];
  if (state.at >= items.length) {
    return false;
  }
  const item = items[state.at];
  const iterator = __vela_call(item.method, item.iterable);
  if (!isObject(iterator)) {
    throw new TypeError(shownText(iterator) + " is not iterable");
  }
  state.record = iteratorDirect(iterator);
  state.opened = true;
  return true;
}

function stepConcat(state: HelperState): unknown {
  for (;;) {
    if (state.record === undefined && !openConcat(state)) {
      state.phase = DONE;
      return ITERATION_END;
    }
    const record = state.record as IterRecord;
    const pull = record.pull;
    const value = pull(record.source);
    if (value === ITERATION_END) {
      state.record = undefined;
      state.at++;
      continue;
    }
    state.phase = YIELD;
    return value;
  }
}

function stepTake(state: HelperState): unknown {
  const record = state.record as IterRecord;
  if (state.left === 0) {
    state.phase = DONE;
    closeNormal(record.iterator);
    return ITERATION_END;
  }
  const pull = record.pull;
  const value = pull(record.source);
  if (value === ITERATION_END) {
    state.phase = DONE;
    return ITERATION_END;
  }
  state.left--;
  state.phase = YIELD;
  return value;
}

function stepDrop(state: HelperState): unknown {
  const record = state.record as IterRecord;
  while (state.left > 0) {
    if (!iteratorSkip(record)) {
      state.phase = DONE;
      return ITERATION_END;
    }
    state.left--;
  }
  const pull = record.pull;
  const value = pull(record.source);
  if (value === ITERATION_END) {
    state.phase = DONE;
    return ITERATION_END;
  }
  state.phase = YIELD;
  return value;
}

function stepFlatMap(state: HelperState): unknown {
  const record = state.record as IterRecord;
  const pull = record.pull;
  const source = record.source;
  for (;;) {
    if (state.inner !== undefined) {
      const inner = state.inner;
      const innerPull = inner.pull;
      let innerValue: unknown;
      try {
        innerValue = innerPull(inner.source);
      } catch (error) {
        state.inner = undefined;
        closeAbruptThen(record.iterator, error);
      }
      if (innerValue !== ITERATION_END) {
        state.phase = YIELD;
        return innerValue;
      }
      state.inner = undefined;
    }
    const value = pull(source);
    if (value === ITERATION_END) {
      state.phase = DONE;
      return ITERATION_END;
    }
    let mapped: unknown;
    try {
      mapped = __vela_call(state.mapper, undefined, value, state.index++);
    } catch (error) {
      closeAbruptThen(record.iterator, error);
    }
    if (!isObject(mapped)) {
      closeAbruptThen(record.iterator, new TypeError("Iterator.prototype.flatMap called on non-object"));
    }
    try {
      state.inner = flattenable(mapped, false);
    } catch (error) {
      closeAbruptThen(record.iterator, error);
    }
  }
}

function stepMap(state: HelperState): unknown {
  const record = state.record as IterRecord;
  const pull = record.pull;
  const value = pull(record.source);
  if (value === ITERATION_END) {
    state.phase = DONE;
    return ITERATION_END;
  }
  const index = state.index++;
  let mapped: unknown;
  try {
    mapped = __vela_call(state.mapper, undefined, value, index);
  } catch (error) {
    closeAbruptThen(record.iterator, error);
  }
  state.phase = YIELD;
  return mapped;
}

function stepFilter(state: HelperState): unknown {
  const record = state.record as IterRecord;
  const pull = record.pull;
  const source = record.source;
  for (;;) {
    const value = pull(source);
    if (value === ITERATION_END) {
      state.phase = DONE;
      return ITERATION_END;
    }
    const index = state.index++;
    let kept: unknown;
    try {
      kept = __vela_call(state.mapper, undefined, value, index);
    } catch (error) {
      closeAbruptThen(record.iterator, error);
    }
    if (kept) {
      state.phase = YIELD;
      return value;
    }
  }
}

function pullHelper(source: unknown): unknown {
  const state = source as HelperState;
  if (state.running) {
    throw new TypeError("Generator is already running");
  }
  if (state.phase === DONE) {
    return ITERATION_END;
  }
  state.running = true;
  let value: unknown;
  try {
    const step = state.step;
    value = step(state);
  } catch (error) {
    // A throw from `next` or from reading the result does not close the underlying iterator.
    state.phase = DONE;
    state.running = false;
    throw error;
  }
  state.running = false;
  return value;
}

// Drain a built-in iterator helper straight into `out` for spread, avoiding result objects.
function drainHelper(iterator: unknown, next: unknown, out: unknown[]): boolean {
  if (next !== helperNext || !__vela_native("privateHas", iterator, helperSlot)) {
    return false;
  }
  const state = __vela_native("privateGet", iterator, helperSlot) as HelperState;
  for (;;) {
    const value = pullHelper(state);
    if (value === ITERATION_END) {
      return true;
    }
    __vela_native("appendElement", out, value);
  }
}

const helperNext = {
  next(this: unknown): IteratorResult<unknown> {
    const value = pullHelper(helperState(this, "next"));
    if (value === ITERATION_END) {
      return doneResult();
    }
    return { value, done: false };
  },
}.next;

const helperReturn = {
  return(this: unknown): IteratorResult<undefined> {
    const state = helperState(this, "return");
    if (state.running) {
      throw new TypeError("Generator is already running");
    }
    if (state.phase === DONE) {
      return doneResult();
    }
    if (state.phase === START) {
      state.phase = DONE;
      if (state.kind !== CONCAT) {
        closeHelper(state);
      }
      return doneResult();
    }
    state.running = true;
    state.phase = DONE;
    try {
      closeHelper(state);
      return doneResult();
    } finally {
      state.running = false;
    }
  },
}.return;

// GetIteratorFlattenable. `strings` is Iterator.from; flatMap rejects every primitive.
function flattenable(value: unknown, strings: boolean): IterRecord {
  let iterator: unknown = value;
  if (!isObject(value)) {
    if (strings && typeof value === "string") {
      iterator = getIterator(value);
    } else {
      throw new TypeError((strings ? "Iterator.from" : "Iterator.prototype.flatMap") + " called on non-object");
    }
  } else {
    const method = (value as Properties)[Symbol.iterator];
    if (method !== undefined && method !== null) {
      if (typeof method !== "function") {
        notCallable(method, "Symbol(Symbol.iterator)", value);
      }
      iterator = __vela_call(method, value);
      if (!isObject(iterator)) {
        throw new TypeError(describeReceiver(value) + " is not iterable");
      }
    }
  }
  return iteratorDirect(iterator as object);
}

function inheritsIteratorPrototype(value: object): boolean {
  let proto = __vela_native("prototypeOf", value);
  while (proto !== null) {
    if (proto === IteratorBase.prototype) {
      return true;
    }
    proto = __vela_native("prototypeOf", proto);
  }
  return false;
}

function wrapIterator(record: IterRecord): object {
  const wrap = __vela_native("createObject", WrapForValidIteratorPrototype);
  __vela_native("privateAdd", wrap, wrapSlot, { record });
  return wrap;
}

const wrapNext = {
  next(this: unknown): unknown {
    const state = wrapState(this, "next");
    if (typeof state.record.next !== "function") {
      throw new TypeError(shownValue(state.record.next) + " is not a function");
    }
    return __vela_call(state.record.next, state.record.iterator);
  },
}.next;

const wrapReturn = {
  return(this: unknown): unknown {
    const state = wrapState(this, "return");
    const close = (state.record.iterator as Properties).return;
    if (close === undefined || close === null) {
      return doneResult();
    }
    if (typeof close !== "function") {
      notCallable(close, "return", state.record.iterator);
    }
    return __vela_call(close, state.record.iterator);
  },
}.return;

const Iterator = function Iterator(this: unknown): void {
  if (new.target === undefined) {
    throw new TypeError("Constructor Iterator requires 'new'");
  }
  if (new.target === Iterator) {
    throw new TypeError("Abstract class Iterator not directly constructable");
  }
};
__vela_native("defineProperty", Iterator, "prototype", IteratorBase.prototype, 1);
__vela_native("defineProperty", Iterator, "prototype", IteratorBase.prototype, 0);
__vela_native("classCall", Iterator, 1);

const iteratorFrom = {
  from(this: unknown, value: unknown): unknown {
    const record = flattenable(value, true);
    if (inheritsIteratorPrototype(record.iterator)) {
      return record.iterator;
    }
    return wrapIterator(record);
  },
}.from;

const iteratorConcat = {
  concat(this: unknown, ...items: unknown[]): object {
    const opened: ConcatItem[] = [];
    for (let i = 0; i < items.length; i++) {
      const item = items[i];
      if (!isObject(item)) {
        throw new TypeError("Iterator.concat called on non-object");
      }
      const method = (item as Properties)[Symbol.iterator];
      if (method === undefined || method === null) {
        throw new TypeError(describeReceiver(item) + " is not iterable");
      }
      if (typeof method !== "function") {
        notCallable(method, "Symbol(Symbol.iterator)", item);
      }
      __vela_native("appendElement", opened, { iterable: item, method });
    }
    return makeHelper({
      kind: CONCAT,
      step: stepConcat,
      phase: START,
      running: false,
      record: undefined,
      mapper: undefined,
      index: 0,
      left: 0,
      inner: undefined,
      items: opened,
      at: 0,
      opened: false,
    });
  },
}.concat;

function iteratorMethod(name: string, fn: unknown, length: number): void {
  __vela_native("defineProperty", fn, "name", name, 4);
  __vela_native("defineProperty", fn, "length", length, 4);
  __vela_native("defineProperty", IteratorBase.prototype, name, fn, 5);
}

function lazyHelper(
  target: unknown,
  mapper: unknown,
  kind: number,
  step: (state: HelperState) => unknown,
  name: string,
  flat: boolean,
): object {
  const iterator = iteratorObject(target, "Iterator.prototype." + name + " called on non-object");
  requireCallable(iterator, mapper, flat);
  return freshHelper(kind, step, iteratorDirect(iterator), mapper, 0);
}

const iteratorMap = {
  map(this: unknown, mapper: unknown): object {
    return lazyHelper(this, mapper, MAP, stepMap, "map", false);
  },
}.map;
const iteratorFilter = {
  filter(this: unknown, mapper: unknown): object {
    return lazyHelper(this, mapper, FILTER, stepFilter, "filter", false);
  },
}.filter;
const iteratorFlatMap = {
  flatMap(this: unknown, mapper: unknown): object {
    return lazyHelper(this, mapper, FLATMAP, stepFlatMap, "flatMap", true);
  },
}.flatMap;

const iteratorTake = {
  take(this: unknown, limit: unknown): object {
    const iterator = iteratorObject(this, "Iterator.prototype.take called on non-object");
    const left = iteratorLimit(iterator, limit);
    return freshHelper(TAKE, stepTake, iteratorDirect(iterator), undefined, left);
  },
}.take;
const iteratorDrop = {
  drop(this: unknown, limit: unknown): object {
    const iterator = iteratorObject(this, "Iterator.prototype.drop called on non-object");
    const left = iteratorLimit(iterator, limit);
    return freshHelper(DROP, stepDrop, iteratorDirect(iterator), undefined, left);
  },
}.drop;

function consume(target: unknown, name: string): { iterator: object; record: IterRecord } {
  const iterator = iteratorObject(target, "Iterator.prototype." + name + " called on non-object");
  return { iterator, record: iteratorDirect(iterator) };
}

const iteratorToArray = {
  toArray(this: unknown): unknown[] {
    const { record } = consume(this, "toArray");
    const pull = record.pull;
    const source = record.source;
    const out: unknown[] = [];
    for (;;) {
      const value = pull(source);
      if (value === ITERATION_END) {
        return out;
      }
      __vela_native("appendElement", out, value);
    }
  },
}.toArray;

const iteratorForEach = {
  forEach(this: unknown, fn: unknown): void {
    const iterator = iteratorObject(this, "Iterator.prototype.forEach called on non-object");
    requireCallable(iterator, fn, false);
    const record = iteratorDirect(iterator);
    const pull = record.pull;
    const source = record.source;
    for (let index = 0; ; index++) {
      const value = pull(source);
      if (value === ITERATION_END) {
        return;
      }
      try {
        __vela_call(fn, undefined, value, index);
      } catch (error) {
        closeAbruptThen(record.iterator, error);
      }
    }
  },
}.forEach;

const iteratorSome = {
  some(this: unknown, fn: unknown): boolean {
    return predicate(this, fn, "some", true);
  },
}.some;
const iteratorEvery = {
  every(this: unknown, fn: unknown): boolean {
    return predicate(this, fn, "every", false);
  },
}.every;
function predicate(self: unknown, fn: unknown, name: string, want: boolean): boolean {
  const iterator = iteratorObject(self, "Iterator.prototype." + name + " called on non-object");
  requireCallable(iterator, fn, false);
  const record = iteratorDirect(iterator);
  const pull = record.pull;
  const source = record.source;
  for (let index = 0; ; index++) {
    const value = pull(source);
    if (value === ITERATION_END) {
      return !want;
    }
    let matched: unknown;
    try {
      matched = __vela_call(fn, undefined, value, index);
    } catch (error) {
      closeAbruptThen(record.iterator, error);
    }
    if (!!matched === want) {
      closeNormal(record.iterator);
      return want;
    }
  }
}

const iteratorFind = {
  find(this: unknown, fn: unknown): unknown {
    const iterator = iteratorObject(this, "Iterator.prototype.find called on non-object");
    requireCallable(iterator, fn, false);
    const record = iteratorDirect(iterator);
    const pull = record.pull;
    const source = record.source;
    for (let index = 0; ; index++) {
      const value = pull(source);
      if (value === ITERATION_END) {
        return undefined;
      }
      let matched: unknown;
      try {
        matched = __vela_call(fn, undefined, value, index);
      } catch (error) {
        closeAbruptThen(record.iterator, error);
      }
      if (matched) {
        closeNormal(record.iterator);
        return value;
      }
    }
  },
}.find;

const iteratorReduce = {
  reduce(this: unknown, reducer: unknown, initial?: unknown): unknown {
    const iterator = iteratorObject(this, "Iterator.prototype.reduce called on non-object");
    requireCallable(iterator, reducer, false);
    const record = iteratorDirect(iterator);
    const pull = record.pull;
    const source = record.source;
    let index = 0;
    let acc = initial;
    if (arguments.length < 2) {
      const first = pull(source);
      if (first === ITERATION_END) {
        throw new TypeError("Reduce of a done iterator with no initial value");
      }
      acc = first;
      index = 1;
    }
    for (;;) {
      const value = pull(source);
      if (value === ITERATION_END) {
        return acc;
      }
      try {
        acc = __vela_call(reducer, undefined, acc, value, index++);
      } catch (error) {
        closeAbruptThen(record.iterator, error);
      }
    }
  },
}.reduce;

const iteratorDispose = {
  dispose(this: unknown): void {
    const close = (this as Properties).return;
    if (close === undefined || close === null) {
      return;
    }
    if (typeof close !== "function") {
      notCallable(close, "return", this as object);
    }
    __vela_call(close, this);
  },
}.dispose;

function setterThatIgnores(key: PropertyKey, callLabel: string, assignLabel: string): (this: unknown, value: unknown) => void {
  const accessor = { set(this: unknown, value: unknown): void {
    if (!isObject(this)) {
      throw new TypeError("set Iterator.prototype" + callLabel + " called on non-object");
    }
    if (this === IteratorBase.prototype) {
      throw new TypeError("Cannot assign to read only property '" + assignLabel + "' of object '[object Object]'");
    }
    if (iteratorOwnDescriptor(this, key) === undefined) {
      iteratorDefineOwn(this, key, { __proto__: null, value, writable: true, enumerable: true, configurable: true } as PropertyDescriptor);
    } else {
      (this as Properties)[key] = value;
    }
  } };
  return accessor.set;
}

const getIteratorConstructor = {
  get(this: unknown): unknown {
    return Iterator;
  },
}.get;
const getIteratorTag = {
  tag(this: unknown): string {
    return "Iterator";
  },
}.tag;

const setIteratorConstructor = setterThatIgnores("constructor", ".constructor", "constructor");
const setIteratorTag = setterThatIgnores(Symbol.toStringTag, "[Symbol.toStringTag]", "Symbol(Symbol.toStringTag)");
nameByKey(getIteratorConstructor, "constructor", "get");
nameByKey(setIteratorConstructor, "constructor", "set");
nameByKey(getIteratorTag, Symbol.toStringTag, "get");
nameByKey(setIteratorTag, Symbol.toStringTag, "set");
__vela_native("defineAccessor", IteratorBase.prototype, "constructor", getIteratorConstructor, setIteratorConstructor, 3, 4);
iteratorMethod("reduce", iteratorReduce, 1);
iteratorMethod("toArray", iteratorToArray, 0);
iteratorMethod("forEach", iteratorForEach, 1);
iteratorMethod("some", iteratorSome, 1);
iteratorMethod("every", iteratorEvery, 1);
iteratorMethod("find", iteratorFind, 1);
iteratorMethod("map", iteratorMap, 1);
iteratorMethod("filter", iteratorFilter, 1);
iteratorMethod("take", iteratorTake, 1);
iteratorMethod("drop", iteratorDrop, 1);
iteratorMethod("flatMap", iteratorFlatMap, 1);
__vela_native("defineAccessor", IteratorBase.prototype, Symbol.toStringTag, getIteratorTag, setIteratorTag, 3, 4);
nameByKey(iteratorDispose, Symbol.dispose, "");
__vela_native("defineProperty", iteratorDispose, "length", 0, 4);
__vela_native("defineProperty", IteratorBase.prototype, Symbol.dispose, iteratorDispose, 5);

__vela_native("defineProperty", helperNext, "name", "next", 4);
__vela_native("defineProperty", helperReturn, "name", "return", 4);
__vela_native("defineProperty", IteratorHelperPrototype, "next", helperNext, 5);
__vela_native("defineProperty", IteratorHelperPrototype, "return", helperReturn, 5);
__vela_native("defineProperty", IteratorHelperPrototype, Symbol.toStringTag, "Iterator Helper", 4);
__vela_native("defineProperty", wrapNext, "name", "next", 4);
__vela_native("defineProperty", wrapReturn, "name", "return", 4);
__vela_native("defineProperty", WrapForValidIteratorPrototype, "next", wrapNext, 5);
__vela_native("defineProperty", WrapForValidIteratorPrototype, "return", wrapReturn, 5);

__vela_native("defineProperty", iteratorFrom, "name", "from", 4);
__vela_native("defineProperty", iteratorFrom, "length", 1, 4);
__vela_native("defineProperty", iteratorConcat, "name", "concat", 4);
__vela_native("defineProperty", iteratorConcat, "length", 0, 4);
__vela_native("defineProperty", Iterator, "from", iteratorFrom, 5);
__vela_native("defineProperty", Iterator, "concat", iteratorConcat, 5);

// The built-in iterators' classes are Vela's own: a program sees `Iterator`.
for (const made of [ArrayIterator, StringIterator, MapIterator, SetIterator, RegExpStringIterator]) {
  __vela_native("deleteProperty", made.prototype, "constructor");
}
