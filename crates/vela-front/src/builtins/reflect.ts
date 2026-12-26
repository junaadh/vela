// `Reflect`: the object operations as functions.
// Part of the prelude: see `builtins` in vela-front/src/lib.rs for the order.

function reflectTarget(target: unknown, method: string): object {
  if ((typeof target !== "object" && typeof target !== "function") || target === null) {
    throw new TypeError("Reflect." + method + " called on non-object");
  }
  return target as object;
}

// A `set` trap for `target` said no.
function setRefused(target: object, key: PropertyKey): never {
  if (__vela_call(weakMapHas, deferredNamespaces, target)) {
    throw new TypeError("Cannot assign to property '" + shownText(key) + "' of " + __vela_native("objectText", target));
  }
  trapFalsish("set", key);
}

// Throws because a trap may not say what it did of `key` in the proxy's `target`: `get` (`op`
// 0) gave `value`, `set` (1) of `value` or `has` (2) gave `answer`.
function trapAnswerRefused(op: number, target: object, key: PropertyKey, value: unknown, answer: boolean): never {
  if (op === 1 && !answer) setRefused(target, key);
  const fixed = ownDescriptor(target, key);
  const name = "'" + shownText(key) + "'";
  if (op === 2) {
    throw new TypeError(
      "'has' on proxy: trap returned falsish for property " + name + (fixed !== undefined && !fixed.configurable
        ? " which exists in the proxy target as non-configurable"
        : " but the proxy target is not extensible"),
    );
  }
  const data = fixed !== undefined && "value" in fixed;
  if (op === 1) {
    throw new TypeError(
      "'set' on proxy: trap returned truish for property " + name + " which exists in the proxy target as a non-configurable and non-writable " +
        (data ? "data property with a different value" : "accessor property without a setter"),
    );
  }
  throw new TypeError(
    "'get' on proxy: property " + name + (data
      ? " is a read-only and non-configurable data property on the proxy target but the proxy did not return its actual value (expected '" +
        shownReceiver(fixed.value) + "' but got '" + shownReceiver(value) + "')"
      : " is a non-configurable accessor property on the proxy target and does not have a getter function, but the trap did not return 'undefined' (got '" +
        shownReceiver(value) + "')"),
  );
}
__vela_native("setIntrinsic", 120, trapAnswerRefused);

// The descriptor of `key` in a proxy's `target` when it is not configurable: only such a
// property binds what a trap may say. Few are, so mostly no descriptor is made.
function fixedDescriptor(target: object, key: PropertyKey): PropertyDescriptor | undefined {
  if (__vela_native("proxyRecord", target) === undefined) {
    const flags = __vela_native("propertyFlags", target, key);
    if (flags < 0 || (flags & 4) !== 0) return undefined;
  }
  const own = ownDescriptor(target, key);
  return own !== undefined && !own.configurable ? own : undefined;
}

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
      const fixed = fixedDescriptor(inner, key);
      if (fixed !== undefined) {
        if ("value" in fixed ? !fixed.writable && !sameValue(result, fixed.value)
            : fixed.get === undefined && result !== undefined) {
          trapAnswerRefused(0, inner, key, result, true);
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

// A strict write to `receiver` refused by a property that is not writable.
function readOnly(key: PropertyKey, receiver: unknown): never {
  throw new TypeError("Cannot assign to read only property '" + shownText(key) + "' of " + typeof receiver + " '" + describeReceiver(receiver) + "'");
}

// OrdinarySet with a receiver: a setter up the chain runs on `receiver`; a data property
// is written on `receiver` (made there when it has none). `strict`: a refused write throws
// what says why, instead of giving `false`.
function reflectSet(target: object, key: PropertyKey, value: unknown, receiver: unknown, strict = false): boolean {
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
      if (!__vela_call(trap, handler, inner, key, value, receiver)) return strict ? setRefused(inner, key) : false;
      const fixed = fixedDescriptor(inner, key);
      if (fixed !== undefined) {
        if ("value" in fixed ? !fixed.writable && !sameValue(value, fixed.value) : fixed.set === undefined) {
          trapAnswerRefused(1, inner, key, value, true);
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
      if (strict) throw new TypeError("Cannot set property " + shownText(key) + " of " + describeReceiver(at) + " which has only a getter");
      return false;
    }
    __vela_call(found.set, receiver, value);
    return true;
  }
  if (found !== undefined && found.writable === false) {
    return strict ? readOnly(key, receiver) : false;
  }
  if ((typeof receiver !== "object" && typeof receiver !== "function") || receiver === null) {
    return strict ? readOnly(key, receiver) : false;
  }
  const own = ownDescriptor(receiver, key);
  if (own !== undefined) {
    if (!("value" in own) && ("get" in own || "set" in own)) {
      if (strict) throw new TypeError("Cannot redefine property: " + shownText(key));
      return false;
    }
    if (own.writable === false) {
      return strict ? readOnly(key, receiver) : false;
    }
    return defineOwn(receiver, key, { value }, strict);
  }
  // V8 words this one its own way, unless a proxy is what is written to.
  if (strict && __vela_native("proxyRecord", receiver) === undefined && !extensible(receiver)) {
    throw new TypeError("Cannot add property " + shownText(key) + ", object is not extensible");
  }
  return defineOwn(receiver, key, { value, writable: true, enumerable: true, configurable: true }, strict);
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
  reflectSet(home as object, name, value, receiver, strict);
  return value;
}
// What modules call it by (`%super_set`): a prelude global, which a function is not.
const superSetGlobal = superSet;

// Assignment through a proxy: a refused write throws, unless the VM says that sloppy code
// makes it. `receiver`: the object written to, when the proxy is on its prototype chain.
function proxySet(this: object, key: PropertyKey, value: unknown, receiver: unknown = this, strict = true): void {
  reflectSet(this, key, value, receiver, strict);
}
__vela_native("setIntrinsic", 37, proxySet);

// A class field defined on a proxy, which the constructor of the parent class returned, or as
// an element of a typed array.
function proxyDefine(this: object, key: PropertyKey, value: unknown): void {
  defineOwn(this, key, { value, writable: true, enumerable: true, configurable: true }, true);
}
__vela_native("setIntrinsic", 147, proxyDefine);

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
  const flags = ownFlags(target, key);
  if (flags >= 0 && ((flags & 4) === 0 || !extensible(target))) trapAnswerRefused(2, target, key, undefined, false);
  return false;
}
__vela_native("setIntrinsic", 39, proxyHas);

const Reflect = {
  apply(target: unknown, thisArgument: unknown, args: ArrayLike<unknown>): unknown {
    if (typeof target !== "function") throw calledOnNoFunction("apply", target);
    if ((typeof args !== "object" && typeof args !== "function") || args === null) {
      throw new TypeError("CreateListFromArrayLike called on non-object");
    }
    return __vela_call(target, thisArgument, ...argumentList(args));
  },
  // `new target(...args)`, the object made from `newTarget.prototype`, which is also
  // the constructor's `new.target`.
  construct(target: unknown, args: ArrayLike<unknown>, newTarget: unknown = undefined): object {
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
      for (let up = objectPrototype(base); __vela_native("functionSource", base) !== null && typeof up === "function" && up !== Function.prototype; up = objectPrototype(up)) {
        base = up;
      }
      proto = __vela_native("functionSource", base) === null ? (base as { prototype?: unknown }).prototype : Object.prototype;
      if (!isObject(proto)) proto = Object.prototype;
    }
    const object: object = __vela_native("createObject", proto as object);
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
  get(target: unknown, key: PropertyKey, receiver: unknown = undefined): unknown {
    const object = reflectTarget(target, "get");
    if (arguments.length < 3 || receiver === target) {
      return (object as Record<PropertyKey, unknown>)[key];
    }
    return reflectGet(object, toPropertyKey(key), receiver);
  },
  getOwnPropertyDescriptor(target: unknown, key: PropertyKey): PropertyDescriptor | undefined {
    return getOwnPropertyDescriptor(reflectTarget(target, "getOwnPropertyDescriptor"), key);
  },
  getPrototypeOf(target: unknown): object | null {
    return objectPrototype(reflectTarget(target, "getPrototypeOf"));
  },
  has(target: unknown, key: PropertyKey): boolean {
    return key in reflectTarget(target, "has");
  },
  isExtensible(target: unknown): boolean {
    return extensible(reflectTarget(target, "isExtensible"));
  },
  ownKeys(target: unknown): (string | symbol)[] {
    return allOwnKeys(reflectTarget(target, "ownKeys"));
  },
  preventExtensions(target: unknown): boolean {
    return preventExtensions(reflectTarget(target, "preventExtensions"));
  },
  set(target: unknown, key: PropertyKey, value: unknown, receiver: unknown = undefined): boolean {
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
// For the prelude, whatever a program puts in their place.
const { construct: constructAs, get: reflectRead, set: reflectWrite } = Reflect;
hideOwnFunctions(Reflect);
__vela_native("defineProperty", Reflect, Symbol.toStringTag, "Reflect", 4);

// A callable proxy has the target's constructibility.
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
  if (trap === undefined || trap === null) return constructAs(target, args, ctor);
  if (typeof trap !== "function") trapRefused(trap, handler, "construct");
  const result = __vela_call(trap, handler, target, args, ctor);
  if (!isObject(result)) throw new TypeError("'construct' on proxy: trap returned non-object ('" + shownReceiver(result) + "')");
  return result;
}

// What callable proxies run where the VM does not call their target or trap itself. Each is a
// closure of its own over one of these (`Heap::new_proxy`), which tells it apart by its callee.
function proxyConstructor(this: unknown, ...args: unknown[]): unknown {
  return invokeProxy(__vela_native("callee"), this, args, new.target);
}
const { proxyMethod } = {
  proxyMethod(this: unknown, ...args: unknown[]): unknown {
    return invokeProxy(__vela_native("callee"), this, args);
  },
};
__vela_native("setIntrinsic", 144, proxyConstructor);
__vela_native("setIntrinsic", 145, proxyMethod);

// Returned as it is made, so that it has no name.
function revokerOf(proxy: object): () => void {
  return () => __vela_native("revokeProxy", proxy);
}

class Proxy {
  constructor(target: object, handler: object) {
    return __vela_native("makeProxy", target, handler);
  }
  static revocable(target: object, handler: object): { proxy: object; revoke: () => void } {
    const proxy = __vela_native("makeProxy", target, handler);
    return { proxy, revoke: revokerOf(proxy) };
  }
}
// What it makes inherits as the target does.
__vela_native("withoutPrototype", Proxy);
