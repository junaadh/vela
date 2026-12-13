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

// The primitive a wrapper object holds, else undefined.
function primitiveOf(value: unknown): unknown {
  if ((typeof value !== "object" && typeof value !== "function") || value === null) {
    return undefined;
  }
  return (value as Record<PropertyKey, unknown>)[primitiveSlot];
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
    if (value !== undefined && value !== null) {
      return toObject(value);
    }
    if (this === undefined) {
      return __vela_native("createObject", Object.prototype) as Object;
    }
  }
  // `Object.prototype.__proto__`: the prototype, read and set through the chain.
  get __proto__(): object | null {
    return __vela_native("prototypeOf", this);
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
    __vela_native("setPrototype", this, proto);
  }
  hasOwnProperty(key: PropertyKey): boolean {
    const property = toPropertyKey(key);
    return __vela_native("propertyFlags", toObject(this), property) >= 0;
  }
  isPrototypeOf(value: unknown): boolean {
    if ((typeof value !== "object" && typeof value !== "function") || value === null) {
      return false;
    }
    let proto = __vela_native("prototypeOf", value);
    while (proto !== null) {
      if (proto === this) {
        return true;
      }
      proto = __vela_native("prototypeOf", proto);
    }
    return false;
  }
  propertyIsEnumerable(key: PropertyKey): boolean {
    const flags = __vela_native("propertyFlags", this, key);
    return flags >= 0 && (flags & 2) !== 0;
  }
  toString(): string {
    if (this === undefined) {
      return "[object Undefined]";
    }
    if (this === null) {
      return "[object Null]";
    }
    let builtin = "Object";
    if (__vela_native("isArray", this)) {
      builtin = "Array";
    } else if (typeof this === "function") {
      builtin = "Function";
    } else if (typeof this === "string") {
      builtin = "String";
    } else if (typeof this === "number") {
      builtin = "Number";
    } else if (typeof this === "boolean") {
      builtin = "Boolean";
    } else if (typeof this === "symbol") {
      builtin = "Symbol";
    } else if (primitiveOf(this) !== undefined) {
      const boxed = typeof primitiveOf(this);
      builtin = boxed === "string" ? "String" : boxed === "number" ? "Number" : boxed === "boolean" ? "Boolean" : boxed === "bigint" ? "BigInt" : "Symbol";
    } else if (this instanceof Error) {
      builtin = "Error";
    } else if (isRegExpObject(this)) {
      builtin = "RegExp";
    } else if (isDateObject(this)) {
      builtin = "Date";
    }
    // `Symbol.toStringTag` wins (`"[object Map]"`, `"[object GeneratorFunction]"`).
    const tag = (this as Properties)[Symbol.toStringTag];
    return "[object " + (typeof tag === "string" ? tag : builtin) + "]";
  }
  toLocaleString(): string {
    return this.toString();
  }
  valueOf(): this {
    return this;
  }
  // SameValue: `NaN` is `NaN`, `0` is not `-0`.
  static is(a: unknown, b: unknown): boolean {
    if (a === b) {
      return a !== 0 || 1 / (a as number) === 1 / (b as number);
    }
    return a !== a && b !== b;
  }
  static assign(target: Properties, ...sources: unknown[]): Properties {
    for (const source of sources) {
      if (source !== undefined && source !== null) {
        const from = source as Properties;
        for (const key of __vela_native("keys", source) as string[]) {
          target[key] = from[key];
        }
        for (const key of __vela_native("ownSymbols", source) as symbol[]) {
          if ((__vela_native("propertyFlags", source, key) & 2) !== 0) {
            target[key] = from[key];
          }
        }
      }
    }
    return target;
  }
  static entries(value: unknown): [string, unknown][] {
    const out: [string, unknown][] = [];
    for (const key of __vela_native("keys", value) as string[]) {
      out.push([key, (value as Properties)[key]]);
    }
    return out;
  }
  static freeze<T>(value: T): T {
    refuseElementViews(value, "freeze");
    return __vela_native("restrict", value, 3);
  }
  static seal<T>(value: T): T {
    refuseElementViews(value, "seal");
    return __vela_native("restrict", value, 2);
  }
  static preventExtensions<T>(value: T): T {
    return __vela_native("restrict", value, 1);
  }
  static isFrozen(value: unknown): boolean {
    // A typed array's elements stay writable.
    if (hasElementViews(value)) {
      return false;
    }
    return __vela_native("restricted", value, 3);
  }
  static isSealed(value: unknown): boolean {
    return __vela_native("restricted", value, 2);
  }
  static isExtensible(value: unknown): boolean {
    return !__vela_native("restricted", value, 1);
  }
  static defineProperty<T>(target: T, key: PropertyKey, descriptor: PropertyDescriptor): T {
    if ((typeof target !== "object" && typeof target !== "function") || target === null) {
      throw new TypeError("Object.defineProperty called on a non-object");
    }
    if (typeof descriptor !== "object" || descriptor === null) {
      throw new TypeError("a property descriptor must be an object");
    }
    const old = __vela_native("propertyFlags", target, key);
    const had = old >= 0;
    if ("get" in descriptor || "set" in descriptor) {
      if ("value" in descriptor || "writable" in descriptor) {
        throw new TypeError("a property descriptor cannot have both an accessor and a value");
      }
      for (const name of ["get", "set"]) {
        const accessor = (descriptor as Properties)[name];
        if (name in descriptor && accessor !== undefined && typeof accessor !== "function") {
          throw new TypeError("a getter or setter must be a function");
        }
      }
      const which = ("get" in descriptor ? 1 : 0) | ("set" in descriptor ? 2 : 0);
      const enumerable = "enumerable" in descriptor ? (descriptor.enumerable ? 2 : 0) : had ? old & 2 : 0;
      const configurable = "configurable" in descriptor ? (descriptor.configurable ? 4 : 0) : had ? old & 4 : 0;
      return __vela_native("defineAccessor", target, key, descriptor.get, descriptor.set, which, enumerable | configurable);
    }
    // A generic descriptor (no value, writable, get or set) leaves an accessor an accessor:
    // only its enumerable and configurable change (ValidateAndApplyPropertyDescriptor).
    if (had && (old & 8) !== 0 && !("value" in descriptor) && !("writable" in descriptor)) {
      const pair = __vela_native("accessorPair", target, key);
      const enumerable = "enumerable" in descriptor ? (descriptor.enumerable ? 2 : 0) : old & 2;
      const configurable = "configurable" in descriptor ? (descriptor.configurable ? 4 : 0) : old & 4;
      return __vela_native("defineAccessor", target, key, pair[0], pair[1], 3, enumerable | configurable);
    }
    const attribute = (name: string, bit: number): number => {
      if (name in descriptor) {
        return (descriptor as Properties)[name] ? bit : 0;
      }
      return had ? old & bit : 0;
    };
    const flags = attribute("writable", 1) | attribute("enumerable", 2) | attribute("configurable", 4);
    const value = "value" in descriptor ? descriptor.value : had ? (target as Properties)[key] : undefined;
    return __vela_native("defineProperty", target, key, value, flags);
  }
  // ObjectDefineProperties: every own enumerable key of `descriptors`, symbols too, each
  // descriptor read and checked (ToPropertyDescriptor) before any is defined.
  static defineProperties<T>(target: T, descriptors: Record<PropertyKey, PropertyDescriptor>): T {
    if ((typeof target !== "object" && typeof target !== "function") || target === null) {
      throw new TypeError("Object.defineProperties called on non-object");
    }
    const props = toObject(descriptors) as Properties;
    const keys: PropertyKey[] = [...__vela_native("ownNames", props), ...__vela_native("ownSymbols", props)];
    const pending: [PropertyKey, PropertyDescriptor][] = [];
    for (const key of keys) {
      const flags = __vela_native("propertyFlags", props, key);
      if (flags < 0 || (flags & 2) === 0) {
        continue;
      }
      const descriptor = props[key];
      if (typeof descriptor !== "object" || descriptor === null) {
        throw new TypeError("Property description must be an object: " + stringOf(descriptor));
      }
      const fields = descriptor as Properties;
      if (("get" in fields || "set" in fields) && ("value" in fields || "writable" in fields)) {
        throw new TypeError("Invalid property descriptor. Cannot both specify accessors and a value or writable attribute");
      }
      for (const name of ["get", "set"]) {
        if (name in fields && fields[name] !== undefined && typeof fields[name] !== "function") {
          throw new TypeError(name === "get" ? "Getter must be a function" : "Setter must be a function");
        }
      }
      pending.push([key, descriptor as PropertyDescriptor]);
    }
    for (const [key, descriptor] of pending) {
      Object.defineProperty(target, key, descriptor);
    }
    return target;
  }
  static getOwnPropertyDescriptors(target: unknown): Record<PropertyKey, PropertyDescriptor> {
    const object = toObject(target);
    const out: Record<PropertyKey, PropertyDescriptor> = {};
    const keys: PropertyKey[] = [...__vela_native("ownNames", object), ...__vela_native("ownSymbols", object)];
    for (const key of keys) {
      const descriptor = Object.getOwnPropertyDescriptor(object, key);
      if (descriptor !== undefined) {
        __vela_native("defineProperty", out, key, descriptor, 7);
      }
    }
    return out;
  }
  static getOwnPropertyDescriptor(target: unknown, key: PropertyKey): PropertyDescriptor | undefined {
    const flags = __vela_native("propertyFlags", target, key);
    if (flags < 0) {
      return undefined;
    }
    // A module namespace object's export: JavaScript's data property, read live.
    if ((flags & 16) !== 0) {
      return { value: (target as Properties)[key], writable: true, enumerable: true, configurable: false };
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
  static hasOwn(target: unknown, key: PropertyKey): boolean {
    const object = toObject(target);
    return __vela_native("propertyFlags", object, toPropertyKey(key)) >= 0;
  }
  static getOwnPropertyNames(target: unknown): string[] {
    return __vela_native("ownNames", target);
  }
  static getOwnPropertySymbols(target: unknown): symbol[] {
    return __vela_native("ownSymbols", target);
  }
  static getPrototypeOf(value: unknown): object | null {
    return __vela_native("prototypeOf", value);
  }
  static setPrototypeOf<T>(target: T, proto: object | null): T {
    if (target === undefined || target === null) {
      throw new TypeError("Object.setPrototypeOf called on null or undefined");
    }
    if (typeof target !== "object" && typeof target !== "function") {
      return target;
    }
    return __vela_native("setPrototype", target, proto);
  }
  static create(proto: object | null, descriptors?: Record<string, PropertyDescriptor>): object {
    const object = __vela_native("createObject", proto);
    if (descriptors !== undefined) {
      Object.defineProperties(object, descriptors);
    }
    return object;
  }
  static fromEntries(entries: unknown): Properties {
    const out: Properties = {};
    const list = __vela_native("isArray", entries) ? (entries as unknown[]) : iterableOf(entries);
    for (const entry of list) {
      if (entry === null || (typeof entry !== "object" && typeof entry !== "function")) {
        throw new TypeError("Iterator value " + stringOf(entry) + " is not an entry object");
      }
      const pair = entry as Properties;
      out[toPropertyKey(pair[0])] = pair[1];
    }
    return out;
  }
  // `Object.groupBy`: groups by the key `keyOf` gives, in a prototype-less object.
  static groupBy(items: unknown, keyOf: unknown): Record<PropertyKey, unknown[]> {
    callback(keyOf);
    const groups = __vela_native("createObject", null) as Record<PropertyKey, unknown[]>;
    const list = __vela_native("isArray", items) ? (items as unknown[]) : iterableOf(items);
    for (let i = 0; i < list.length; i++) {
      const key = toPropertyKey(keyOf(list[i], i));
      if (key in groups) {
        groups[key].push(list[i]);
      } else {
        groups[key] = [list[i]];
      }
    }
    return groups;
  }
  static keys(value: unknown): string[] {
    return __vela_native("keys", value);
  }
  static values(value: unknown): unknown[] {
    const out: unknown[] = [];
    for (const key of __vela_native("keys", value) as string[]) {
      out.push((value as Properties)[key]);
    }
    return out;
  }
}
__vela_native("setIntrinsic", 10, Object.prototype);
