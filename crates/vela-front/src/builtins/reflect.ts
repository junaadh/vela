// `Reflect`: the object operations as functions.
// Part of the prelude: see `builtins` in vela-front/src/lib.rs for the order.

function reflectTarget(target: unknown, method: string): object {
  if ((typeof target !== "object" && typeof target !== "function") || target === null) {
    throw new TypeError("Reflect." + method + " called on non-object");
  }
  return target as object;
}

// A `get` trap gave `result` for a property that can only be `value`, or without a getter `undefined`.
function proxyGetRefused(result: unknown, key: PropertyKey, value: unknown, data: boolean): never {
  throw new TypeError(
    "'get' on proxy: property '" + shownText(key) + (data
      ? "' is a read-only and non-configurable data property on the proxy target but the proxy did not return its actual value (expected '" +
        shownReceiver(value) + "' but got '" + shownReceiver(result) + "')"
      : "' is a non-configurable accessor property on the proxy target and does not have a getter function, but the trap did not return 'undefined' (got '" +
        shownReceiver(result) + "')"),
  );
}
__vela_native("setIntrinsic", 120, proxyGetRefused);

// OrdinaryGet with a receiver: the getter found up the chain runs on `receiver`.
function reflectGet(target: object, key: PropertyKey, receiver: unknown): unknown {
  let at: object | null = target;
  while (at !== null) {
    const pair = proxyPair(at, "get");
    if (pair !== undefined) {
      const [inner, handler] = pair;
      const trap = handler.get;
      if (trap === undefined || trap === null) {
        at = inner;
        continue;
      }
      if (typeof trap !== "function") trapRefused(trap, handler, "get");
      const result = __vela_call(trap, handler, inner, key, receiver);
      const fixed = ownDescriptor(inner, key);
      if (fixed && !fixed.configurable) {
        if ("value" in fixed ? !fixed.writable && !Object.is(result, fixed.value)
            : fixed.get === undefined && result !== undefined) {
          proxyGetRefused(result, key, fixed.value, "value" in fixed);
        }
      }
      return result;
    }
    const descriptor = ownDescriptor(at, key);
    if (descriptor !== undefined) {
      if ("value" in descriptor || !("get" in descriptor || "set" in descriptor)) {
        return descriptor.value;
      }
      return descriptor.get === undefined ? undefined : __vela_call(descriptor.get, receiver);
    }
    at = objectPrototype(at);
  }
  return undefined;
}

// Whether writing `key` of `object` runs a setter, whose errors are the program's own.
function hasSetter(object: object, key: PropertyKey): boolean {
  let at: object | null = object;
  while (at !== null && proxyPair(at, "set") === undefined) {
    const found: PropertyDescriptor | undefined = ownDescriptor(at, key);
    if (found !== undefined) {
      return found.set !== undefined;
    }
    at = objectPrototype(at);
  }
  return false;
}

// OrdinarySet with a receiver: a setter up the chain runs on `receiver`; a data property
// is written on `receiver` (made there when it has none).
function reflectSet(target: object, key: PropertyKey, value: unknown, receiver: unknown): boolean {
  let at: object | null = target;
  let found: PropertyDescriptor | undefined;
  while (at !== null) {
    const pair = proxyPair(at, "set");
    if (pair !== undefined) {
      const [inner, handler] = pair;
      const trap = handler.set;
      if (trap === undefined || trap === null) {
        at = inner;
        continue;
      }
      if (typeof trap !== "function") trapRefused(trap, handler, "set");
      if (!__vela_call(trap, handler, inner, key, value, receiver)) return false;
      const fixed = ownDescriptor(inner, key);
      if (fixed && !fixed.configurable) {
        if ("value" in fixed ? !fixed.writable && !Object.is(value, fixed.value) : fixed.set === undefined) {
          throw new TypeError("Invalid proxy write to a fixed property");
        }
      }
      return true;
    }
    found = ownDescriptor(at, key);
    if (found !== undefined) {
      break;
    }
    at = objectPrototype(at);
  }
  if (found !== undefined && !("value" in found) && ("get" in found || "set" in found)) {
    if (found.set === undefined) {
      return false;
    }
    __vela_call(found.set, receiver, value);
    return true;
  }
  if (found !== undefined && found.writable === false) {
    return false;
  }
  if ((typeof receiver !== "object" && typeof receiver !== "function") || receiver === null) {
    return false;
  }
  const own = ownDescriptor(receiver, key);
  if (own !== undefined) {
    if (!("value" in own) && ("get" in own || "set" in own)) {
      return false;
    }
    if (own.writable === false) {
      return false;
    }
    return defineOwn(receiver, key, { value });
  }
  return defineOwn(receiver, key, { value, writable: true, enumerable: true, configurable: true });
}

// How a strict write names its receiver: `object '#<B>'`, as the VM does.
function superReceiver(value: unknown): string {
  if (typeof value !== "object") {
    return typeof value + " '" + shownText(value) + "'";
  }
  return "object '" + describeReceiver(value) + "'";
}

// Why OrdinarySet on `home` with `receiver` failed, after `reflectSet` returned false.
// The Set itself is not repeated.
function superSetFailed(home: object, name: PropertyKey, receiver: unknown): never {
  const shown = shownText(name);
  let at: object | null = home;
  while (at !== null) {
    const pair = proxyPair(at, "set");
    if (pair !== undefined) {
      const [inner, handler] = pair;
      const trap = handler.set;
      if (trap === undefined || trap === null) {
        at = inner;
        continue;
      }
      throw new TypeError("'set' on proxy: trap returned falsish for property '" + shown + "'");
    }
    const found = ownDescriptor(at, name);
    if (found !== undefined) {
      if (!("value" in found) && ("get" in found || "set" in found)) {
        throw new TypeError("Cannot set property " + shown + " of " + (typeof at === "function" ? shownText(at) : describeReceiver(at)) + " which has only a getter");
      }
      if (found.writable === false) {
        throw new TypeError("Cannot assign to read only property '" + shown + "' of " + superReceiver(receiver));
      }
      break;
    }
    at = objectPrototype(at);
  }
  if ((typeof receiver !== "object" && typeof receiver !== "function") || receiver === null) {
    throw new TypeError("Cannot assign to read only property '" + shown + "' of " + superReceiver(receiver));
  }
  const own = ownDescriptor(receiver, name);
  if (own !== undefined) {
    if (!("value" in own) && ("get" in own || "set" in own)) {
      throw new TypeError("Cannot redefine property: " + shown);
    }
    throw new TypeError("Cannot assign to read only property '" + shown + "' of " + superReceiver(receiver));
  }
  if (!extensible(receiver)) {
    throw new TypeError("Cannot add property " + shown + ", object is not extensible");
  }
  throw new TypeError("Cannot assign to read only property '" + shown + "' of " + superReceiver(receiver));
}

// `super[key] = value`: read `[[GetPrototypeOf]]` of the home object, convert `key`, then
// Set on that prototype with `receiver` as `this`. A null prototype throws after the
// conversion. A failed Set throws in strict code and is silent in a sloppy method.
function superSet(homeObject: unknown, key: unknown, value: unknown, receiver: unknown, strict: boolean): unknown {
  const home = __vela_native("prototypeOf", homeObject);
  const name = toPropertyKey(key);
  if (home === null) {
    throw new TypeError("Cannot set properties of null (setting '" + shownText(name) + "')");
  }
  if (!reflectSet(home as object, name, value, receiver)) {
    if (strict) {
      superSetFailed(home as object, name, receiver);
    }
  }
  return value;
}
// What modules call it by (`%super_set`): a prelude global, which a function is not.
const superSetGlobal = superSet;

// Strict assignment turns a rejected write into an exception. Reflect.set
// returns the boolean directly and propagates exceptions from the handler.
// `receiver`: the object written to, when the proxy is on its prototype chain.
function proxySet(this: object, key: PropertyKey, value: unknown, receiver: unknown = this): void {
  if (!reflectSet(this, key, value, receiver)) throw new TypeError("Proxy rejected assignment");
}
__vela_native("setIntrinsic", 37, proxySet);

function proxyGet(this: object, key: PropertyKey, receiver: unknown): unknown {
  return reflectGet(this, key, receiver);
}
__vela_native("setIntrinsic", 38, proxyGet);

function proxyHas(this: object, key: PropertyKey): boolean {
  const pair = proxyPair(this, "has");
  if (pair === undefined) throw new TypeError("Invalid proxy");
  const [target, handler] = pair;
  const trap = handler.has;
  if (trap === undefined || trap === null) return key in target;
  if (typeof trap !== "function") trapRefused(trap, handler, "has");
  if (__vela_call(trap, handler, target, key)) return true;
  const old = ownDescriptor(target, key);
  if (old && (!old.configurable || !extensible(target))) throw new TypeError("Missing required proxy property");
  return false;
}
__vela_native("setIntrinsic", 39, proxyHas);

const Reflect = {
  apply(target: unknown, thisArgument: unknown, args: ArrayLike<unknown>): unknown {
    if (typeof target !== "function") {
      throw new TypeError("Function.prototype.apply was called on " + shownReceiver(target) + ", which is " + (typeof target === "object" ? "an " : "a ") + typeof target + " and not a function");
    }
    if ((typeof args !== "object" && typeof args !== "function") || args === null) {
      throw new TypeError("CreateListFromArrayLike called on non-object");
    }
    return __vela_call(target, thisArgument, ...argumentList(args));
  },
  // `new target(...args)`, the object made from `newTarget.prototype`, which is also
  // the constructor's `new.target`.
  construct(target: unknown, args: ArrayLike<unknown>, newTarget?: unknown): object {
    // Called with the target alone, V8 has no `newTarget` either.
    const made = arguments.length === 2 ? target : newTarget;
    if (!__vela_native("isConstructor", target)) {
      throw new TypeError(shownReceiver(target) + " is not a constructor");
    }
    if (!__vela_native("isConstructor", made)) {
      throw new TypeError(shownReceiver(made) + " is not a constructor");
    }
    if ((typeof args !== "object" && typeof args !== "function") || args === null) {
      throw new TypeError("CreateListFromArrayLike called on non-object");
    }
    const list = argumentList(args);
    if (__vela_native("proxyRecord", target) !== undefined) {
      return invokeProxy(target as object, undefined, list, made as object) as object;
    }
    if (made === target) {
      return new (target as new (...args: unknown[]) => object)(...list);
    }
    let proto: unknown = (made as { prototype?: unknown }).prototype;
    if ((typeof proto !== "object" && typeof proto !== "function") || proto === null) {
      // The prototype a built-in constructor's own objects have, a program's class's being
      // that of the built-in it extends.
      let base: unknown = target;
      for (let up = objectPrototype(base); typeof up === "function" && up !== Function.prototype; up = objectPrototype(up)) {
        base = up;
      }
      proto = __vela_native("functionSource", base) === null ? (base as { prototype?: unknown }).prototype : Object.prototype;
      if (!isObject(proto)) proto = Object.prototype;
    }
    const object: object = Object.create(proto as object);
    __vela_native("noteConstructor", object, made);
    __vela_native("armNewTarget", object, made);
    const result = __vela_call(target, object, ...list);
    return (typeof result === "object" && result !== null) || typeof result === "function" ? (result as object) : object;
  },
  defineProperty(target: unknown, key: PropertyKey, attributes: PropertyDescriptor): boolean {
    return defineOwn(reflectTarget(target, "defineProperty"), toPropertyKey(key), readDescriptor(attributes));
  },
  deleteProperty(target: unknown, key: PropertyKey): boolean {
    return deleteKey(reflectTarget(target, "deleteProperty"), toPropertyKey(key));
  },
  get(target: unknown, key: PropertyKey, receiver?: unknown): unknown {
    const object = reflectTarget(target, "get");
    if (arguments.length < 3 || receiver === target) {
      return (object as Record<PropertyKey, unknown>)[key];
    }
    return reflectGet(object, toPropertyKey(key), receiver);
  },
  getOwnPropertyDescriptor(target: unknown, key: PropertyKey): PropertyDescriptor | undefined {
    return Object.getOwnPropertyDescriptor(reflectTarget(target, "getOwnPropertyDescriptor"), key);
  },
  getPrototypeOf(target: unknown): object | null {
    return Object.getPrototypeOf(reflectTarget(target, "getPrototypeOf"));
  },
  has(target: unknown, key: PropertyKey): boolean {
    return key in reflectTarget(target, "has");
  },
  isExtensible(target: unknown): boolean {
    return Object.isExtensible(reflectTarget(target, "isExtensible"));
  },
  ownKeys(target: unknown): (string | symbol)[] {
    return allOwnKeys(reflectTarget(target, "ownKeys"));
  },
  preventExtensions(target: unknown): boolean {
    return preventExtensions(reflectTarget(target, "preventExtensions"));
  },
  set(target: unknown, key: PropertyKey, value: unknown, receiver?: unknown): boolean {
    const object = reflectTarget(target, "set");
    if (__vela_native("proxyRecord", object) !== undefined) {
      return reflectSet(object, toPropertyKey(key), value, arguments.length < 4 ? object : receiver);
    }
    if (arguments.length < 4 || receiver === target) {
      const name = typeof key === "object" || typeof key === "function" ? toPropertyKey(key) : key;
      try {
        (object as Record<PropertyKey, unknown>)[name] = value;
        return true;
      } catch (error) {
        if (error instanceof TypeError && !hasSetter(object, name)) {
          return false;
        }
        throw error;
      }
    }
    return reflectSet(object, toPropertyKey(key), value, receiver);
  },
  setPrototypeOf(target: unknown, proto: object | null): boolean {
    return changePrototype(reflectTarget(target, "setPrototypeOf"), proto);
  },
};
hideOwnFunctions(Reflect);
__vela_native("defineProperty", Reflect, Symbol.toStringTag, "Reflect", 4);

// A callable proxy has the target's constructibility. The closure holds only
// the proxy, so revocation releases both the target and handler.
function invokeProxy(proxy: object, receiver: unknown, args: unknown[], ctor?: object): unknown {
  const pair = proxyPair(proxy, ctor === undefined ? "apply" : "construct");
  if (pair === undefined) throw new TypeError("Invalid proxy");
  const [target, handler] = pair;
  if (ctor === undefined) {
    const trap = handler.apply;
    if (trap === undefined || trap === null) return __vela_call(target, receiver, ...args);
    if (typeof trap !== "function") trapRefused(trap, handler, "apply");
    return __vela_call(trap, handler, target, receiver, args);
  }
  const trap = handler.construct;
  if (trap === undefined || trap === null) return Reflect.construct(target, args, ctor);
  if (typeof trap !== "function") trapRefused(trap, handler, "construct");
  const result = __vela_call(trap, handler, target, args, ctor);
  if (!isObject(result)) throw new TypeError("Proxy construct trap must return an object");
  return result;
}

function makeProxy(target: object, handler: object): object {
  if (typeof target !== "function") return __vela_native("makeProxy", target, handler);
  let proxy: object;
  const callable = __vela_native("isConstructor", target)
    ? function (this: unknown, ...args: unknown[]): unknown {
        return invokeProxy(proxy, this, args, new.target);
      }
    : { invoke(this: unknown, ...args: unknown[]): unknown {
        return invokeProxy(proxy, this, args);
      } }.invoke;
  proxy = __vela_native("makeProxy", target, handler, callable);
  return proxy;
}

class Proxy {
  constructor(target: object, handler: object) {
    return makeProxy(target, handler);
  }
  static revocable(target: object, handler: object): { proxy: object; revoke: () => void } {
    const proxy = makeProxy(target, handler);
    return {
      proxy,
      revoke(): void {
        __vela_native("revokeProxy", proxy);
      },
    };
  }
}
