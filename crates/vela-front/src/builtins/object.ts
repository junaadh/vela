// `Object` and `Object.prototype`, which every other prototype inherits from.
// Part of the prelude: see `builtins` in vela-front/src/lib.rs for the order.

// `Object.prototype` and `Function.prototype` come first: every prototype made after
// them inherits from them (the VM's intrinsics 10 and 9).
// A property descriptor, as `defineProperty` reads one.
interface PropertyDescriptor {
  value?: unknown;
  writable?: boolean;
  enumerable?: boolean;
  configurable?: boolean;
  get?: unknown;
  set?: unknown;
}

// Any object's properties, by key: what the generic `Object.*` functions index.
type Properties = Record<PropertyKey, unknown>;

// CreateDataProperty: an own, writable, enumerable, configurable `key`. Unlike
// `target[key] = value`, no setter up the prototype chain runs.
const createDataProperty = (target: object, key: PropertyKey, value: unknown): void => {
  __vela_native("defineProperty", target, key, value, 7);
};

// Object-literal methods are enumerable; built-in namespace methods are not.
function hideOwnFunctions(owner: object): void {
  const rec = owner as Record<string, unknown>;
  const keys = __vela_native("ownNames", owner) as string[];
  for (let i = 0; i < keys.length; i++) {
    const key = keys[i];
    if (typeof rec[key] === "function") {
      __vela_native("defineProperty", owner, key, rec[key], 5);
    }
  }
}

// The VM exposes the pair only to the prelude. Keep trap calls here so their
// getters, results and exceptions follow the usual JavaScript call path.
// `key`: what the operation asks of the object, "" for all it has.
function proxyPair(value: unknown, operation: string, key?: PropertyKey): [object, Properties] | undefined {
  let pair = __vela_native("proxyRecord", value);
  if (pair === undefined) return undefined;
  if (pair[1] === deferredHandler && key !== undefined && asksModule(key)) {
    evaluateDeferred(pair[0] as object);
    pair = __vela_native("proxyRecord", value);
    if (pair === undefined) return undefined;
  }
  if (pair[1] === null) throw new TypeError("Cannot perform '" + operation + "' on a proxy that has been revoked");
  return pair as [object, Properties];
}

function trapRefused(trap: unknown, handler: unknown, name: string): never {
  throw new TypeError("'" + shownReceiver(trap) + "' returned for property '" + name + "' of object '" + shownReceiver(handler) + "' is not a function");
}

/** V8's words for a trap `name` whose answer its target does not allow. */
function trapLied(name: string, how: string): never {
  throw new TypeError("'" + name + "' on proxy: " + how);
}

function trapFalsish(name: string, key: PropertyKey): never {
  throw new TypeError("'" + name + "' on proxy: trap returned falsish for property '" + shownText(key) + "'");
}

function extensible(value: unknown): boolean {
  const pair = proxyPair(value, "isExtensible");
  if (pair === undefined) return !__vela_native("restricted", value, 1);
  const [target, handler] = pair;
  const trap = handler.isExtensible;
  if (trap === undefined || trap === null) return extensible(target);
  if (typeof trap !== "function") trapRefused(trap, handler, "isExtensible");
  const result = !!__vela_call(trap, handler, target);
  if (result !== extensible(target)) trapLied("isExtensible", "trap result does not reflect extensibility of proxy target (which is '" + !result + "')");
  return result;
}

// With `strict` a trap that refuses is an error.
function preventExtensions(value: unknown, strict = false): boolean {
  const pair = proxyPair(value, "preventExtensions");
  if (pair === undefined) {
    __vela_native("restrict", value, 1);
    return true;
  }
  const [target, handler] = pair;
  const trap = handler.preventExtensions;
  if (trap === undefined || trap === null) return preventExtensions(target, strict);
  if (typeof trap !== "function") trapRefused(trap, handler, "preventExtensions");
  if (!__vela_call(trap, handler, target)) return strict ? trapLied("preventExtensions", "trap returned falsish") : false;
  if (extensible(target)) trapLied("preventExtensions", "trap returned truish but the proxy target is extensible");
  return true;
}

// [[SetPrototypeOf]]: whether it was allowed. With `falsish` a refusal throws what says
// why; it is the end of V8's message for a trap that refused.
function changePrototype(value: object, proto: object | null, falsish?: string): boolean {
  if (proto !== null && !isObject(proto)) throw new TypeError("Object prototype may only be an Object or null: " + shownText(proto));
  const pair = proxyPair(value, "setPrototypeOf");
  if (pair === undefined) {
    if (objectPrototype(value) === proto) return true;
    if (falsish !== undefined) {
      if (value === Object.prototype) {
        throw new TypeError("Immutable prototype object 'Object.prototype' cannot have their prototype set");
      }
      if (!extensible(value)) throw new TypeError(describeReceiver(value) + " is not extensible");
      __vela_native("setPrototype", value, proto);
      return true;
    }
    try {
      __vela_native("setPrototype", value, proto);
      return true;
    } catch (error) {
      if (error instanceof TypeError) return false;
      throw error;
    }
  }
  const [target, handler] = pair;
  const trap = handler.setPrototypeOf;
  if (trap === undefined || trap === null) return changePrototype(target, proto, falsish);
  if (typeof trap !== "function") trapRefused(trap, handler, "setPrototypeOf");
  if (!__vela_call(trap, handler, target, proto)) {
    if (falsish === undefined) return false;
    throw new TypeError("'setPrototypeOf' on proxy: trap returned falsish" + falsish);
  }
  if (!extensible(target) && proto !== objectPrototype(target)) {
    throw new TypeError("'setPrototypeOf' on proxy: trap returned truish for setting a new prototype on the non-extensible proxy target");
  }
  return true;
}

// Read each supplied field once, in ToPropertyDescriptor order. Missing
// fields must stay absent for defineProperty, even when their default is false.
function readDescriptor(input: unknown): PropertyDescriptor {
  if (!isObject(input)) throw new TypeError("Property description must be an object: " + shownText(input));
  const source = input as PropertyDescriptor;
  const desc: PropertyDescriptor = __vela_native("createObject", null);
  if ("enumerable" in source) desc.enumerable = !!source.enumerable;
  if ("configurable" in source) desc.configurable = !!source.configurable;
  if ("value" in source) desc.value = source.value;
  if ("writable" in source) desc.writable = !!source.writable;
  if ("get" in source) {
    desc.get = source.get;
    if (desc.get !== undefined && typeof desc.get !== "function") throw new TypeError("Getter must be a function: " + shownReceiver(desc.get));
  }
  if ("set" in source) {
    desc.set = source.set;
    if (desc.set !== undefined && typeof desc.set !== "function") throw new TypeError("Setter must be a function: " + shownReceiver(desc.set));
  }
  if (("get" in desc || "set" in desc) && ("value" in desc || "writable" in desc)) {
    throw new TypeError("Invalid property descriptor. Cannot both specify accessors and a value or writable attribute, " + shownReceiver(input));
  }
  return desc;
}

// Both descriptor traps must respect fixed properties on the target. Even a
// writable, non-configurable property cannot be reported read-only until the
// trap has actually made that change.
function checkDescriptor(old: PropertyDescriptor | undefined, desc: PropertyDescriptor, open: boolean, key: PropertyKey, defines: boolean): void {
  const trap = defines ? "defineProperty" : "getOwnPropertyDescriptor";
  const name = "'" + shownText(key) + "'";
  const incompatible = (): never => trapLied(trap, defines
    ? "trap returned truish for adding property " + name + "  that is incompatible with the existing property in the proxy target"
    : "trap returned descriptor for property " + name + " that is incompatible with the existing property in the proxy target");
  if (!old && !open) {
    if (defines) trapLied(trap, "trap returned truish for adding property " + name + "  to the non-extensible proxy target");
    incompatible();
  }
  if (!old || old.configurable) {
    if (desc.configurable === false) {
      trapLied(trap, (defines ? "trap returned truish for defining non-configurable property " : "trap reported non-configurability for property ") +
        name + " which is either non-existent or configurable in the proxy target");
    }
    return;
  }
  if (desc.configurable || ("enumerable" in desc && desc.enumerable !== old.enumerable)) incompatible();
  if ("value" in old) {
    if ("get" in desc || "set" in desc ||
        (!old.writable && (desc.writable || ("value" in desc && !sameValue(old.value, desc.value))))) {
      incompatible();
    }
    if (old.writable && desc.writable === false) {
      trapLied(trap, defines
        ? "trap returned truish for defining non-configurable property " + name + " which cannot be non-writable, unless there exists a corresponding non-configurable, non-writable own property of the target object."
        : "trap reported non-configurable and non-writable for property " + name + " which is non-configurable, writable in the proxy target");
    }
  } else if ("value" in desc || "writable" in desc ||
      ("get" in desc && desc.get !== old.get) || ("set" in desc && desc.set !== old.set)) {
    incompatible();
  }
}

function ownDescriptor(value: unknown, key: PropertyKey): PropertyDescriptor | undefined {
  const pair = proxyPair(value, "getOwnPropertyDescriptor", key);
  if (pair === undefined) return ordinaryDescriptor(value, key);
  const [target, handler] = pair;
  const trap = handler.getOwnPropertyDescriptor;
  if (trap === undefined || trap === null) return ownDescriptor(target, key);
  if (typeof trap !== "function") trapRefused(trap, handler, "getOwnPropertyDescriptor");
  const result = __vela_call(trap, handler, target, key);
  if (result !== undefined && !isObject(result)) {
    trapLied("getOwnPropertyDescriptor", "trap returned neither object nor undefined for property '" + shownText(key) + "'");
  }
  const old = ownDescriptor(target, key);
  if (result === undefined) {
    if (old && !old.configurable) {
      trapLied("getOwnPropertyDescriptor", "trap returned undefined for property '" + shownText(key) + "' which is non-configurable in the proxy target");
    }
    if (old && !extensible(target)) {
      trapLied("getOwnPropertyDescriptor", "trap returned undefined for property '" + shownText(key) + "' which exists in the non-extensible proxy target");
    }
    return undefined;
  }
  const open = extensible(target);
  const d = readDescriptor(result);
  const desc = "get" in d || "set" in d
    ? { get: d.get, set: d.set, enumerable: !!d.enumerable, configurable: !!d.configurable }
    : { value: d.value, writable: !!d.writable, enumerable: !!d.enumerable, configurable: !!d.configurable };
  checkDescriptor(old, desc, open, key, false);
  return desc;
}

function ownFlags(value: unknown, key: PropertyKey): number {
  if (__vela_native("proxyRecord", value) === undefined) {
    const flags = __vela_native("propertyFlags", value, key);
    // EXPORT is a data property: writable, with enumerable and configurable from the flags.
    if (flags >= 0 && (flags & 16) !== 0) return (flags & 6) | 1;
    return flags;
  }
  const desc = ownDescriptor(value, key);
  if (desc === undefined) return -1;
  return (desc.writable ? 1 : 0) | (desc.enumerable ? 2 : 0) | (desc.configurable ? 4 : 0) | ("get" in desc ? 8 : 0);
}

// [[DefineOwnProperty]]: whether it was allowed, or with `strict` the error that says why not.
function defineOwn(value: object, key: PropertyKey, desc: PropertyDescriptor, strict = false): boolean {
  const pair = proxyPair(value, "defineProperty", key);
  if (pair === undefined) {
    if (strict) {
      ordinaryDefine(value, key, desc);
      return true;
    }
    const index = __vela_native("typedIndex", value, key);
    if (index !== undefined) return defineTypedElement(value, key, index, desc, false);
    try {
      ordinaryDefine(value, key, desc);
      return true;
    } catch (error) {
      if (error instanceof TypeError) return false;
      throw error;
    }
  }
  const [target, handler] = pair;
  const trap = handler.defineProperty;
  if (trap === undefined || trap === null) return defineOwn(target, key, desc, strict);
  if (typeof trap !== "function") trapRefused(trap, handler, "defineProperty");
  // Mutating the trap's argument cannot change the request we validate.
  const copy: PropertyDescriptor = {};
  // FromPropertyDescriptor emits the data or accessor fields first.
  if ("value" in desc) copy.value = desc.value;
  if ("writable" in desc) copy.writable = desc.writable;
  if ("get" in desc) copy.get = desc.get;
  if ("set" in desc) copy.set = desc.set;
  if ("enumerable" in desc) copy.enumerable = desc.enumerable;
  if ("configurable" in desc) copy.configurable = desc.configurable;
  if (!__vela_call(trap, handler, target, key, copy)) return strict ? trapFalsish("defineProperty", key) : false;
  checkDescriptor(ownDescriptor(target, key), desc, extensible(target), key, true);
  return true;
}

/** An object with interceptors, V8's or one that stands for it, refuses in V8's words. */
function refuseIntercepted(value: unknown, how: string): void {
  if (__vela_call(weakSetHas, interceptedObjects, value as object)) throw new TypeError("Cannot " + how);
}

function setIntegrity<T>(value: T, frozen: boolean): T {
  if (__vela_native("proxyRecord", value) === undefined) {
    refuseElementViews(value, frozen ? "freeze" : "seal");
    if ((value as unknown) === globalObject) {
      // Its lazy properties cannot take their values once they are fixed.
      for (const key of allOwnKeys(value)) {
        if ((__vela_native("propertyFlags", value, key) & 16) !== 0) void (value as Properties)[key];
      }
    }
    return __vela_native("restrict", value, frozen ? 3 : 2);
  }
  refuseIntercepted(value, frozen ? "freeze" : "seal");
  preventExtensions(value, true);
  for (const key of allOwnKeys(value)) {
    const desc: PropertyDescriptor = { configurable: false };
    if (frozen) {
      const old = ownDescriptor(value, key);
      if (!old) continue;
      if ("value" in old) desc.writable = false;
    }
    defineOwn(value as object, key, desc, true);
  }
  return value;
}

function testIntegrity(value: unknown, frozen: boolean): boolean {
  if (__vela_native("proxyRecord", value) === undefined) {
    if (frozen && hasElementViews(value)) return false;
    return __vela_native("restricted", value, frozen ? 3 : 2);
  }
  if (extensible(value)) return false;
  for (const key of allOwnKeys(value)) {
    const desc = ownDescriptor(value, key);
    if (desc && (desc.configurable || (frozen && desc.writable))) return false;
  }
  return true;
}

// DefinePropertyOrThrow, for a key and a descriptor already read.
function defineOrThrow<T extends object>(target: T, key: PropertyKey, desc: PropertyDescriptor): T {
  if (__vela_native("proxyRecord", target) === undefined) return ordinaryDefine(target, key, desc);
  defineOwn(target, key, desc, true);
  return target;
}

// `value` as an array's length. An object converts twice, as ArraySetLength is written.
function arrayLength(value: unknown): number {
  const length = toNumber(value) >>> 0;
  if (length !== toNumber(value)) {
    throw new RangeError("Invalid array length");
  }
  return length;
}

// ArraySetLength, for `Object.defineProperty(array, "length", descriptor)`. False leaves
// it to `ordinaryDefine`: a length that becomes read-only.
function defineLength(array: unknown[], descriptor: PropertyDescriptor): boolean {
  const writable = (__vela_native("propertyFlags", array, "length") & 1) !== 0;
  const fixed = "get" in descriptor || "set" in descriptor || descriptor.configurable || descriptor.enumerable;
  let length = array.length;
  if ("value" in descriptor) {
    length = arrayLength(descriptor.value);
  }
  if (fixed || (!writable && (length !== array.length || descriptor.writable))) {
    throw new TypeError("Cannot redefine property: length");
  }
  if (writable && descriptor.writable === false) {
    return false;
  }
  if (length !== array.length) {
    array.length = length;
  }
  return true;
}

// A typed array's [[DefineOwnProperty]] of element `index`, below 0 for a number that is none:
// elements keep their attributes. Whether it was allowed, or with `strict` the error.
function defineTypedElement(target: object, key: PropertyKey, index: number, descriptor: PropertyDescriptor, strict: boolean): boolean {
  if (index < 0) {
    if (strict) throw new TypeError("Invalid typed array index");
    return false;
  }
  const changes = "get" in descriptor || "set" in descriptor ||
    ("configurable" in descriptor && !descriptor.configurable) ||
    ("enumerable" in descriptor && !descriptor.enumerable) ||
    ("writable" in descriptor && !descriptor.writable);
  if (changes) {
    if (strict) throw new TypeError("Cannot redefine property: " + shownText(key));
    return false;
  }
  if ("value" in descriptor) (target as Properties)[index] = descriptor.value;
  return true;
}

function ordinaryDefine<T>(target: T, key: PropertyKey, descriptor: PropertyDescriptor): T {
  if (key === "length" && __vela_native("arrayItself", target) && defineLength(target, descriptor)) {
    return target;
  }
  const index = __vela_native("typedIndex", target, key);
  if (index !== undefined) {
    defineTypedElement(target as object, key, index, descriptor, true);
    return target;
  }
  const old = __vela_native("propertyFlags", target, key);
  const had = old >= 0;
  // A configurable EXPORT property is a writable data property holding the loaded value.
  // A non-configurable one is a namespace export and stays an accessor.
  const exportData = had && (old & 16) !== 0 && (old & 4) !== 0;
  if ("get" in descriptor || "set" in descriptor) {
    // A data property has no getter or setter to keep.
    const which = exportData ? 3 : ("get" in descriptor ? 1 : 0) | ("set" in descriptor ? 2 : 0);
    const enumerable = "enumerable" in descriptor ? (descriptor.enumerable ? 2 : 0) : had ? old & 2 : 0;
    const configurable = "configurable" in descriptor ? (descriptor.configurable ? 4 : 0) : had ? old & 4 : 0;
    return __vela_native("defineAccessor", target, key, descriptor.get, descriptor.set, which, enumerable | configurable);
  }
  // A generic descriptor (no value, writable, get or set) leaves an accessor an accessor:
  // only its enumerable and configurable change (ValidateAndApplyPropertyDescriptor).
  if (had && (old & 8) !== 0 && !exportData && !("value" in descriptor) && !("writable" in descriptor)) {
    const pair = __vela_native("accessorPair", target, key);
    const enumerable = "enumerable" in descriptor ? (descriptor.enumerable ? 2 : 0) : old & 2;
    const configurable = "configurable" in descriptor ? (descriptor.configurable ? 4 : 0) : old & 4;
    return __vela_native("defineAccessor", target, key, pair[0], pair[1], 3, enumerable | configurable);
  }
  const attribute = (name: string, bit: number): number => {
    if (name in descriptor) {
      return (descriptor as Properties)[name] ? bit : 0;
    }
    if (exportData && bit === 1) return 1;
    return had ? old & bit : 0;
  };
  const flags = attribute("writable", 1) | attribute("enumerable", 2) | attribute("configurable", 4);
  // What was an accessor has no value to keep.
  const keeps = had && ((old & 8) === 0 || exportData);
  const value = "value" in descriptor ? descriptor.value : keeps ? (target as Properties)[key] : undefined;
  return __vela_native("defineProperty", target, key, value, flags);
}

function ordinaryDescriptor(target: unknown, key: PropertyKey): PropertyDescriptor | undefined {
  const flags = __vela_native("propertyFlags", target, key);
  if (flags < 0) {
    return undefined;
  }
  // An EXPORT property: JavaScript's data property, read live. Namespace exports are
  // enumerable and not configurable; a lazy global uses the flags it was defined with.
  if ((flags & 16) !== 0) {
    return {
      value: (target as Properties)[key],
      writable: true,
      enumerable: (flags & 2) !== 0,
      configurable: (flags & 4) !== 0,
    };
  }
  if ((flags & 8) !== 0) {
    const pair = __vela_native("accessorPair", target, key);
    return { get: pair[0], set: pair[1], enumerable: (flags & 2) !== 0, configurable: (flags & 4) !== 0 };
  }
  return {
    value: (target as Properties)[key],
    writable: (flags & 1) !== 0,
    enumerable: (flags & 2) !== 0,
    configurable: (flags & 4) !== 0,
  };
}

function objectPrototype(value: unknown): object | null {
  const pair = proxyPair(value, "getPrototypeOf");
  if (pair === undefined) return __vela_native("prototypeOf", value);
  const [target, handler] = pair;
  const trap = handler.getPrototypeOf;
  if (trap === undefined || trap === null) return objectPrototype(target);
  if (typeof trap !== "function") trapRefused(trap, handler, "getPrototypeOf");
  const proto = __vela_call(trap, handler, target);
  if (typeof proto !== "object" && typeof proto !== "function") trapLied("getPrototypeOf", "trap returned neither object nor null");
  if (!extensible(target) && proto !== objectPrototype(target)) trapLied("getPrototypeOf", "proxy target is non-extensible but the trap did not return its actual prototype");
  return proto;
}

// [[Delete]]: whether the property is gone, or with `strict` the error that says why not.
function deleteKey(value: unknown, key: PropertyKey, strict = false): boolean {
  const pair = proxyPair(value, "deleteProperty", key);
  if (pair === undefined) {
    if (__vela_native("deleteProperty", value, key)) return true;
    if (!strict) return false;
    throw new TypeError("Cannot delete property '" + shownText(key) + "' of " + __vela_native("objectText", value));
  }
  const [target, handler] = pair;
  const trap = handler.deleteProperty;
  if (trap === undefined || trap === null) return deleteKey(target, key, strict);
  if (typeof trap !== "function") trapRefused(trap, handler, "deleteProperty");
  if (!__vela_call(trap, handler, target, key)) return strict ? trapFalsish("deleteProperty", key) : false;
  const flags = ownFlags(target, key);
  if (flags >= 0 && !(flags & 4)) {
    trapLied("deleteProperty", "trap returned truish for property '" + shownText(key) + "' which is non-configurable in the proxy target");
  }
  if (flags >= 0 && !extensible(target)) {
    trapLied("deleteProperty", "trap returned truish for property '" + shownText(key) + "' but the proxy target is non-extensible");
  }
  return true;
}

// The key of a `delete`, which only an object's property is worked out for.
const deletedKey = (value: unknown, key: unknown): PropertyKey => {
  if (value === undefined || value === null) throw new TypeError("Cannot convert undefined or null to object");
  return toPropertyKey(key);
};

const deleteStrict = (value: unknown, key: unknown): boolean => {
  if (typeof key === "string" && __vela_native("deletePlain", value, key)) return true;
  return deleteKey(value, deletedKey(value, key), true);
};

/** Sloppy code's `delete`: `false` for what cannot be deleted. */
const deleteSloppy = (value: unknown, key: unknown): boolean => {
  if (typeof key === "string" && __vela_native("deletePlain", value, key)) return true;
  return deleteKey(value, deletedKey(value, key));
};

/** `delete super.x` */
const deleteSuper = (): never => {
  throw new ReferenceError("Unsupported reference to 'super'");
};

function allOwnKeys(value: unknown): (string | symbol)[] {
  const pair = proxyPair(value, "ownKeys", "");
  if (pair === undefined) {
    const out: (string | symbol)[] = __vela_native("ownNames", value);
    for (const key of __vela_native("ownSymbols", value)) out.push(key);
    return out;
  }
  const [target, handler] = pair;
  const trap = handler.ownKeys;
  if (trap === undefined || trap === null) return allOwnKeys(target);
  if (typeof trap !== "function") trapRefused(trap, handler, "ownKeys");
  const list = __vela_call(trap, handler, target) as ArrayLike<unknown>;
  if (list === null || (typeof list !== "object" && typeof list !== "function")) throw new TypeError("CreateListFromArrayLike called on non-object");
  const keys: (string | symbol)[] = [];
  const seen = new Set<string | symbol>();
  let twice = false;
  const length = toLength(list.length);
  for (let i = 0; i < length; i++) {
    const key = list[i];
    if (typeof key !== "string" && typeof key !== "symbol") throw new TypeError(shownReceiver(key) + " is not a valid property name");
    if (__vela_call(setHas, seen, key)) twice = true;
    __vela_call(setAdd, seen, key);
    keys.push(key);
  }
  if (twice) trapLied("ownKeys", "trap returned duplicate entries");
  const open = extensible(target);
  const actual = allOwnKeys(target);
  for (const key of actual) {
    const flags = ownFlags(target, key);
    if (!__vela_call(setHas, seen, key) && (!open || (flags >= 0 && (flags & 4) === 0))) {
      trapLied("ownKeys", "trap result did not include '" + shownText(key) + "'");
    }
  }
  if (!open && keys.length !== actual.length) trapLied("ownKeys", "trap returned extra keys but proxy target is non-extensible");
  return keys;
}

// `NaN` is `NaN`, `0` is not `-0`.
function sameValue(a: unknown, b: unknown): boolean {
  if (a === b) return a !== 0 || 1 / (a as number) === 1 / (b as number);
  return a !== a && b !== b;
}

// ObjectDefineProperties: every own enumerable key of `descriptors`, symbols too, each
// descriptor read and checked (ToPropertyDescriptor) before any is defined.
function defineAll<T extends object>(target: T, descriptors: unknown): T {
  const props = toObject(descriptors) as Properties;
  const keys: PropertyKey[] = allOwnKeys(props);
  const pending: [PropertyKey, PropertyDescriptor][] = [];
  for (const key of keys) {
    const flags = ownFlags(props, key);
    if (flags < 0 || (flags & 2) === 0) {
      continue;
    }
    createDataProperty(pending, pending.length, [key, readDescriptor(props[key])]);
  }
  for (let i = 0; i < pending.length; i++) defineOrThrow(target, pending[i][0], pending[i][1]);
  return target;
}

function enumerableKeys(value: unknown): string[] {
  if (__vela_native("proxyRecord", value) === undefined) return __vela_native("keys", value);
  const keys: string[] = [];
  for (const key of allOwnKeys(value)) {
    if (typeof key !== "string") continue;
    const flags = ownFlags(value, key);
    if (flags >= 0 && (flags & 2) !== 0) keys.push(key);
  }
  return keys;
}

// `Object.entries` (`pairs`) and `Object.values` of what the VM leaves to the library
// (`Heap::object_items`): each property is looked at just before it is read, as a getter or
// a proxy may have changed the next.
function enumerableItems(value: unknown, pairs: boolean): unknown[] {
  const object = toObject(value);
  const out: unknown[] = [];
  for (const key of allOwnKeys(object)) {
    if (typeof key !== "string") continue;
    const flags = ownFlags(object, key);
    if (flags < 0 || (flags & 2) === 0) continue;
    const item = (object as Properties)[key];
    __vela_native("appendElement", out, pairs ? [key, item] : item);
  }
  return out;
}

// Whether `value` is a typed array with elements, which stay writable and configurable.
function hasElementViews(value: unknown): boolean {
  const kind: number = __vela_native("viewKind", value);
  return kind >= 0 && kind !== 255 && __vela_native("viewLength", value) > 0;
}

// `Object.freeze` and `seal` refuse typed arrays with elements.
function refuseElementViews(value: unknown, verb: string): void {
  if (hasElementViews(value)) {
    throw new TypeError("Cannot " + verb + " array buffer views with elements");
  }
}

// A wrapper object's primitive (`new Number(1)`, `Object(1n)`): its [[NumberData]],
// [[StringData]], [[BooleanData]], [[BigIntData]] or [[SymbolData]].
const primitiveSlot: unique symbol = __vela_native("newPrivateSymbol", "PrimitiveValue");

// Whether `value` is an object that itself has private slot `slot`: one it inherits is
// another object's.
function hasSlot(value: unknown, slot: symbol): value is object {
  return value !== null && (typeof value === "object" || typeof value === "function") && __vela_native("privateHas", value, slot);
}

// The primitive a wrapper object holds, else undefined.
function primitiveOf(value: unknown): unknown {
  return hasSlot(value, primitiveSlot) ? (value as Record<PropertyKey, unknown>)[primitiveSlot] : undefined;
}

// ToObject: an object as it is, a primitive in a new wrapper.
function toObject(value: unknown): object {
  if ((typeof value === "object" && value !== null) || typeof value === "function") {
    return value as object;
  }
  if (value === undefined || value === null) {
    throw new TypeError("Cannot convert undefined or null to object");
  }
  if (typeof value === "number") {
    return new Number(value);
  }
  if (typeof value === "string") {
    return new String(value);
  }
  if (typeof value === "boolean") {
    return new Boolean(value);
  }
  const proto = typeof value === "bigint" ? BigInt.prototype : Symbol.prototype;
  const wrapper = __vela_native("createObject", proto) as object;
  hide(wrapper, primitiveSlot, value);
  return wrapper;
}

class Object {
  // `Object(value)` and `new Object(value)`: ToObject, or a new object for nothing.
  constructor(value?: unknown) {
    const target = new.target;
    if (target !== undefined && target !== Object) {
      return;
    }
    if (value !== undefined && value !== null) {
      return toObject(value);
    }
    if (target === undefined) {
      return __vela_native("createObject", Object.prototype) as Object;
    }
  }
  // `Object.prototype.__proto__`: the prototype, read and set through the chain.
  get __proto__(): object | null {
    return objectPrototype(this);
  }
  set __proto__(proto: unknown) {
    if (this === undefined || this === null) {
      throw new TypeError("Object.prototype.__proto__ called on null or undefined");
    }
    if (typeof proto !== "object" && typeof proto !== "function") {
      return;
    }
    if (typeof this !== "object" && typeof this !== "function") {
      return;
    }
    changePrototype(this, proto, "");
  }
  hasOwnProperty(key: PropertyKey): boolean {
    const property = toPropertyKey(key);
    return ownFlags(toObject(this), property) >= 0;
  }
  isPrototypeOf(value: unknown): boolean {
    if ((typeof value !== "object" && typeof value !== "function") || value === null) {
      return false;
    }
    let proto = objectPrototype(value);
    while (proto !== null) {
      if (proto === this) {
        return true;
      }
      proto = objectPrototype(proto);
    }
    return false;
  }
  propertyIsEnumerable(key: PropertyKey): boolean {
    const flags = ownFlags(toObject(this), toPropertyKey(key));
    return flags >= 0 && (flags & 2) !== 0;
  }
  __defineGetter__(key: PropertyKey, getter: unknown): void {
    const object = toObject(this);
    if (typeof getter !== "function") {
      throw new TypeError("Object.prototype.__defineGetter__: Expecting function");
    }
    defineOrThrow(object, toPropertyKey(key), { __proto__: null, get: getter as () => unknown, enumerable: true, configurable: true } as PropertyDescriptor);
  }
  __defineSetter__(key: PropertyKey, setter: unknown): void {
    const object = toObject(this);
    if (typeof setter !== "function") {
      throw new TypeError("Object.prototype.__defineSetter__: Expecting function");
    }
    defineOrThrow(object, toPropertyKey(key), { __proto__: null, set: setter as (value: unknown) => void, enumerable: true, configurable: true } as PropertyDescriptor);
  }
  __lookupGetter__(key: PropertyKey): unknown {
    let object: object | null = toObject(this);
    const property = toPropertyKey(key);
    while (object !== null) {
      const desc = ownDescriptor(object, property);
      if (desc !== undefined) return desc.get;
      object = objectPrototype(object);
    }
    return undefined;
  }
  __lookupSetter__(key: PropertyKey): unknown {
    let object: object | null = toObject(this);
    const property = toPropertyKey(key);
    while (object !== null) {
      const desc = ownDescriptor(object, property);
      if (desc !== undefined) return desc.set;
      object = objectPrototype(object);
    }
    return undefined;
  }
  toString(): string {
    if (this === undefined) {
      return "[object Undefined]";
    }
    if (this === null) {
      return "[object Null]";
    }
    // Each whole text is a constant of the program: only a tag's own is put together.
    let builtin = "[object Object]";
    if (__vela_native("isArray", this)) {
      builtin = "[object Array]";
    } else if (typeof this === "function") {
      builtin = "[object Function]";
    } else if (typeof this === "string") {
      builtin = "[object String]";
    } else if (typeof this === "number") {
      builtin = "[object Number]";
    } else if (typeof this === "boolean") {
      builtin = "[object Boolean]";
    } else if (typeof this === "symbol") {
      builtin = "[object Symbol]";
    } else if (primitiveOf(this) !== undefined) {
      const boxed = typeof primitiveOf(this);
      builtin = boxed === "string" ? "[object String]" : boxed === "number" ? "[object Number]" : boxed === "boolean" ? "[object Boolean]" : boxed === "bigint" ? "[object BigInt]" : "[object Symbol]";
    } else if (hasSlot(this, errorData)) {
      builtin = "[object Error]";
    } else if (isRegExpObject(this)) {
      builtin = "[object RegExp]";
    } else if (isDateObject(this)) {
      builtin = "[object Date]";
    } else if (hasSlot(this, argumentsTag)) {
      builtin = "[object Arguments]";
    }
    // `Symbol.toStringTag` wins (`"[object Map]"`, `"[object GeneratorFunction]"`).
    const tag = (this as Properties)[Symbol.toStringTag];
    return typeof tag === "string" ? "[object " + tag + "]" : builtin;
  }
  toLocaleString(): string {
    return this.toString();
  }
  valueOf(): this {
    return this;
  }
  static is(a: unknown, b: unknown): boolean {
    return sameValue(a, b);
  }
  static assign(value: unknown, ...sources: unknown[]): Properties {
    const target = toObject(value) as Properties;
    for (const source of sources) {
      if (source !== undefined && source !== null) {
        const from = source as Properties;
        for (const key of allOwnKeys(source)) {
          const flags = ownFlags(source, key);
          if (flags >= 0 && (flags & 2) !== 0) target[key] = from[key];
        }
      }
    }
    return target;
  }
  static entries(value: unknown): [string, unknown][] {
    return enumerableItems(value, true) as [string, unknown][];
  }
  static freeze<T>(value: T): T {
    return setIntegrity(value, true);
  }
  static seal<T>(value: T): T {
    return setIntegrity(value, false);
  }
  static preventExtensions<T>(value: T): T {
    if (__vela_native("proxyRecord", value) !== undefined) refuseIntercepted(value, "prevent extensions");
    preventExtensions(value, true);
    return value;
  }
  static isFrozen(value: unknown): boolean {
    return testIntegrity(value, true);
  }
  static isSealed(value: unknown): boolean {
    return testIntegrity(value, false);
  }
  static isExtensible(value: unknown): boolean {
    return extensible(value);
  }
  static defineProperty<T>(target: T, key: PropertyKey, descriptor: PropertyDescriptor): T {
    if ((typeof target !== "object" && typeof target !== "function") || target === null) {
      throw new TypeError("Object.defineProperty called on non-object");
    }
    const name = toPropertyKey(key);
    const desc = readDescriptor(descriptor);
    return defineOrThrow(target, name, desc);
  }
  static defineProperties<T>(target: T, descriptors: Record<PropertyKey, PropertyDescriptor>): T {
    if ((typeof target !== "object" && typeof target !== "function") || target === null) {
      throw new TypeError("Object.defineProperties called on non-object");
    }
    return defineAll(target, descriptors);
  }
  static getOwnPropertyDescriptors(target: unknown): Record<PropertyKey, PropertyDescriptor> {
    const object = toObject(target);
    const out: Record<PropertyKey, PropertyDescriptor> = {};
    const keys: PropertyKey[] = allOwnKeys(object);
    for (const key of keys) {
      const descriptor = ownDescriptor(object, key);
      if (descriptor !== undefined) {
        __vela_native("defineProperty", out, key, descriptor, 7);
      }
    }
    return out;
  }
  static getOwnPropertyDescriptor(target: unknown, key: PropertyKey): PropertyDescriptor | undefined {
    if (target === null || target === undefined) throw new TypeError("Cannot convert undefined or null to object");
    return ownDescriptor(target, toPropertyKey(key));
  }
  static hasOwn(target: unknown, key: PropertyKey): boolean {
    const object = toObject(target);
    return ownFlags(object, toPropertyKey(key)) >= 0;
  }
  static getOwnPropertyNames(target: unknown): string[] {
    if (__vela_native("proxyRecord", target) === undefined) return __vela_native("ownNames", target);
    const keys: string[] = [];
    for (const key of allOwnKeys(target)) if (typeof key === "string") keys.push(key);
    return keys;
  }
  static getOwnPropertySymbols(target: unknown): symbol[] {
    if (__vela_native("proxyRecord", target) === undefined) return __vela_native("ownSymbols", toObject(target));
    const keys: symbol[] = [];
    for (const key of allOwnKeys(target)) if (typeof key === "symbol") keys.push(key);
    return keys;
  }
  static getPrototypeOf(value: unknown): object | null {
    return objectPrototype(value);
  }
  static setPrototypeOf<T>(target: T, proto: object | null): T {
    if (target === undefined || target === null) {
      throw new TypeError("Object.setPrototypeOf called on null or undefined");
    }
    if (proto !== null && !isObject(proto)) throw new TypeError("Object prototype may only be an Object or null: " + shownText(proto));
    if (isObject(target)) changePrototype(target, proto, " for property 'undefined'");
    return target;
  }
  static create(proto: object | null, descriptors?: Record<string, PropertyDescriptor>): object {
    if (proto !== null && !isObject(proto)) throw new TypeError("Object prototype may only be an Object or null: " + shownText(proto));
    const object = __vela_native("createObject", proto);
    if (descriptors !== undefined) {
      defineAll(object, descriptors);
    }
    return object;
  }
  static fromEntries(entries: unknown): Properties {
    const out: Properties = {};
    eachOf(entries, (entry) => {
      if (entry === null || (typeof entry !== "object" && typeof entry !== "function")) {
        throw new TypeError("Iterator value " + shownText(entry) + " is not an entry object");
      }
      const pair = entry as Properties;
      createDataProperty(out, toPropertyKey(pair[0]), pair[1]);
    });
    return out;
  }
  // `Object.groupBy`: groups by the key `keyOf` gives, in a prototype-less object.
  static groupBy(items: unknown, keyOf: unknown): Record<PropertyKey, unknown[]> {
    groupArguments(items, keyOf, "Object");
    const groups = __vela_native("createObject", null) as Record<PropertyKey, unknown[]>;
    eachOf(items, (item, i) => {
      const key = toPropertyKey(keyOf(item, i));
      if (key in groups) {
        groups[key].push(item);
      } else {
        groups[key] = [item];
      }
    });
    return groups;
  }
  static keys(value: unknown): string[] {
    return enumerableKeys(value);
  }
  static values(value: unknown): unknown[] {
    return enumerableItems(value, false);
  }
}
// What `Array.prototype.toString` falls back to, whatever a program puts in its place.
const objectToString = Object.prototype.toString;
__vela_native("setIntrinsic", 10, Object.prototype);
__vela_native("setIntrinsic", 34, Object.prototype.isPrototypeOf);

const enumerateProperties = (value: unknown): string[] => {
  const out: string[] = [];
  const seen = new Set<string>();
  let current: unknown = value;
  while (current !== null) {
    for (const key of allOwnKeys(current)) {
      if (typeof key !== "string" || __vela_call(setHas, seen, key)) continue;
      const flags = ownFlags(current, key);
      if (flags < 0) continue;
      __vela_call(setAdd, seen, key);
      if ((flags & 2) !== 0) out.push(key);
    }
    current = objectPrototype(current);
  }
  return out;
};
__vela_native("setIntrinsic", 35, enumerateProperties);
