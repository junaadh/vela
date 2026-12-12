// `Object` and `Object.prototype`, which every other prototype inherits from.
// Part of the prelude: see `builtins` in vela-front/src/lib.rs for the order.

// `Object.prototype` and `Function.prototype` come first: every prototype made after
// them inherits from them (the VM's intrinsics 10 and 9).
class Object {
  hasOwnProperty(key) {
    return __vela_native("propertyFlags", this, key) >= 0;
  }
  isPrototypeOf(value) {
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
  propertyIsEnumerable(key) {
    const flags = __vela_native("propertyFlags", this, key);
    return flags >= 0 && (flags & 2) !== 0;
  }
  toString() {
    if (this === undefined) {
      return "[object Undefined]";
    }
    if (this === null) {
      return "[object Null]";
    }
    if (__vela_native("isArray", this)) {
      return "[object Array]";
    }
    switch (typeof this) {
      case "function":
        return "[object Function]";
      case "string":
        return "[object String]";
      case "number":
        return "[object Number]";
      case "boolean":
        return "[object Boolean]";
      case "symbol":
        return "[object Symbol]";
    }
    // `Symbol.toStringTag` names the rest (`"[object Map]"`), once `Symbol` exists.
    const tag = this[Symbol.toStringTag];
    if (typeof tag === "string") {
      return "[object " + tag + "]";
    }
    if (this instanceof Error) {
      return "[object Error]";
    }
    return "[object Object]";
  }
  toLocaleString() {
    return this.toString();
  }
  valueOf() {
    return this;
  }
  // SameValue: `NaN` is `NaN`, `0` is not `-0`.
  static is(a, b) {
    if (a === b) {
      return a !== 0 || 1 / a === 1 / b;
    }
    return a !== a && b !== b;
  }
  static assign(target, ...sources) {
    for (const source of sources) {
      if (source !== undefined && source !== null) {
        for (const key of __vela_native("keys", source)) {
          target[key] = source[key];
        }
        for (const key of __vela_native("ownSymbols", source)) {
          if ((__vela_native("propertyFlags", source, key) & 2) !== 0) {
            target[key] = source[key];
          }
        }
      }
    }
    return target;
  }
  static entries(value) {
    const out = [];
    for (const key of __vela_native("keys", value)) {
      out.push([key, value[key]]);
    }
    return out;
  }
  static freeze(value) {
    return __vela_native("restrict", value, 3);
  }
  static seal(value) {
    return __vela_native("restrict", value, 2);
  }
  static preventExtensions(value) {
    return __vela_native("restrict", value, 1);
  }
  static isFrozen(value) {
    return __vela_native("restricted", value, 3);
  }
  static isSealed(value) {
    return __vela_native("restricted", value, 2);
  }
  static isExtensible(value) {
    return !__vela_native("restricted", value, 1);
  }
  static defineProperty(target, key, descriptor) {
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
        if (name in descriptor && descriptor[name] !== undefined && typeof descriptor[name] !== "function") {
          throw new TypeError("a getter or setter must be a function");
        }
      }
      const which = ("get" in descriptor ? 1 : 0) | ("set" in descriptor ? 2 : 0);
      const enumerable = "enumerable" in descriptor ? (descriptor.enumerable ? 2 : 0) : had ? old & 2 : 0;
      const configurable = "configurable" in descriptor ? (descriptor.configurable ? 4 : 0) : had ? old & 4 : 0;
      return __vela_native("defineAccessor", target, key, descriptor.get, descriptor.set, which, enumerable | configurable);
    }
    const attribute = (name, bit) => {
      if (name in descriptor) {
        return descriptor[name] ? bit : 0;
      }
      return had ? old & bit : 0;
    };
    const flags = attribute("writable", 1) | attribute("enumerable", 2) | attribute("configurable", 4);
    const value = "value" in descriptor ? descriptor.value : had ? target[key] : undefined;
    return __vela_native("defineProperty", target, key, value, flags);
  }
  static defineProperties(target, descriptors) {
    for (const key of __vela_native("keys", descriptors)) {
      Object.defineProperty(target, key, descriptors[key]);
    }
    return target;
  }
  static getOwnPropertyDescriptor(target, key) {
    const flags = __vela_native("propertyFlags", target, key);
    if (flags < 0) {
      return undefined;
    }
    if ((flags & 8) !== 0) {
      const pair = __vela_native("accessorPair", target, key);
      return { get: pair[0], set: pair[1], enumerable: (flags & 2) !== 0, configurable: (flags & 4) !== 0 };
    }
    return {
      value: target[key],
      writable: (flags & 1) !== 0,
      enumerable: (flags & 2) !== 0,
      configurable: (flags & 4) !== 0,
    };
  }
  static getOwnPropertyNames(target) {
    return __vela_native("ownNames", target);
  }
  static getOwnPropertySymbols(target) {
    return __vela_native("ownSymbols", target);
  }
  static getPrototypeOf(value) {
    return __vela_native("prototypeOf", value);
  }
  static setPrototypeOf(target, proto) {
    if (target === undefined || target === null) {
      throw new TypeError("Object.setPrototypeOf called on null or undefined");
    }
    if (typeof target !== "object" && typeof target !== "function") {
      return target;
    }
    return __vela_native("setPrototype", target, proto);
  }
  static create(proto, descriptors) {
    const object = __vela_native("createObject", proto);
    if (descriptors !== undefined) {
      Object.defineProperties(object, descriptors);
    }
    return object;
  }
  static fromEntries(entries) {
    const out = {};
    for (const entry of entries) {
      out[entry[0]] = entry[1];
    }
    return out;
  }
  static keys(value) {
    return __vela_native("keys", value);
  }
  static values(value) {
    const out = [];
    for (const key of __vela_native("keys", value)) {
      out.push(value[key]);
    }
    return out;
  }
}
__vela_native("setIntrinsic", 10, Object.prototype);
