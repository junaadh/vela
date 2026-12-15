// `Reflect`: the object operations as functions.
// Part of the prelude: see `builtins` in vela-front/src/lib.rs for the order.

function reflectTarget(target: unknown, method: string): object {
  if ((typeof target !== "object" && typeof target !== "function") || target === null) {
    throw new TypeError("Reflect." + method + " called on non-object");
  }
  return target as object;
}

// OrdinaryGet with a receiver: the getter found up the chain runs on `receiver`.
function reflectGet(target: object, key: PropertyKey, receiver: unknown): unknown {
  let at: object | null = target;
  while (at !== null) {
    const descriptor = Object.getOwnPropertyDescriptor(at, key);
    if (descriptor !== undefined) {
      if ("value" in descriptor || !("get" in descriptor || "set" in descriptor)) {
        return descriptor.value;
      }
      return descriptor.get === undefined ? undefined : __vela_call(descriptor.get, receiver);
    }
    at = Object.getPrototypeOf(at);
  }
  return undefined;
}

// OrdinarySet with a receiver: a setter up the chain runs on `receiver`; a data property
// is written on `receiver` (made there when it has none).
function reflectSet(target: object, key: PropertyKey, value: unknown, receiver: unknown): boolean {
  let at: object | null = target;
  let found: PropertyDescriptor | undefined;
  while (at !== null) {
    found = Object.getOwnPropertyDescriptor(at, key);
    if (found !== undefined) {
      break;
    }
    at = Object.getPrototypeOf(at);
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
  const own = Object.getOwnPropertyDescriptor(receiver, key);
  if (own !== undefined) {
    if (!("value" in own) && ("get" in own || "set" in own)) {
      return false;
    }
    if (own.writable === false) {
      return false;
    }
    return Reflect.defineProperty(receiver, key, { value });
  }
  return Reflect.defineProperty(receiver, key, { value, writable: true, enumerable: true, configurable: true });
}

const Reflect = {
  apply(target: unknown, thisArgument: unknown, args: ArrayLike<unknown>): unknown {
    if (typeof target !== "function") {
      throw new TypeError("Function.prototype.apply was called on " + shownValue(target) + ", which is " + typeof target + " and not a function");
    }
    if ((typeof args !== "object" && typeof args !== "function") || args === null) {
      throw new TypeError("CreateListFromArrayLike called on non-object");
    }
    return __vela_call(target, thisArgument, ...Array.from(args));
  },
  // `new target(...args)`, the object made from `newTarget.prototype`, which is also
  // the constructor's `new.target`.
  construct(target: unknown, args: ArrayLike<unknown>, newTarget?: unknown): object {
    const made = newTarget === undefined ? target : newTarget;
    if (!__vela_native("isConstructor", target)) {
      throw new TypeError(shownValue(target) + " is not a constructor");
    }
    if (!__vela_native("isConstructor", made)) {
      throw new TypeError(shownValue(made) + " is not a constructor");
    }
    if ((typeof args !== "object" && typeof args !== "function") || args === null) {
      throw new TypeError("CreateListFromArrayLike called on non-object");
    }
    let proto: unknown = (made as { prototype?: unknown }).prototype;
    if ((typeof proto !== "object" && typeof proto !== "function") || proto === null) {
      proto = Object.prototype;
    }
    const object: object = Object.create(proto as object);
    __vela_native("noteConstructor", object, made);
    __vela_native("armNewTarget", object, made);
    const result = __vela_call(target, object, ...Array.from(args));
    return (typeof result === "object" && result !== null) || typeof result === "function" ? (result as object) : object;
  },
  defineProperty(target: unknown, key: PropertyKey, attributes: PropertyDescriptor): boolean {
    const object = reflectTarget(target, "defineProperty");
    try {
      Object.defineProperty(object, key, attributes);
      return true;
    } catch (error) {
      if (error instanceof TypeError && (typeof attributes === "object" && attributes !== null)) {
        return false;
      }
      throw error;
    }
  },
  deleteProperty(target: unknown, key: PropertyKey): boolean {
    const object = reflectTarget(target, "deleteProperty") as Record<PropertyKey, unknown>;
    try {
      return delete object[key];
    } catch (error) {
      if (error instanceof TypeError) {
        return false;
      }
      throw error;
    }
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
    const object = reflectTarget(target, "ownKeys");
    const keys: (string | symbol)[] = Object.getOwnPropertyNames(object);
    for (const symbol of Object.getOwnPropertySymbols(object)) {
      keys.push(symbol);
    }
    return keys;
  },
  preventExtensions(target: unknown): boolean {
    Object.preventExtensions(reflectTarget(target, "preventExtensions"));
    return true;
  },
  set(target: unknown, key: PropertyKey, value: unknown, receiver?: unknown): boolean {
    const object = reflectTarget(target, "set");
    if (arguments.length < 4 || receiver === target) {
      try {
        (object as Record<PropertyKey, unknown>)[key] = value;
        return true;
      } catch (error) {
        if (error instanceof TypeError) {
          return false;
        }
        throw error;
      }
    }
    return reflectSet(object, toPropertyKey(key), value, receiver);
  },
  setPrototypeOf(target: unknown, proto: object | null): boolean {
    const object = reflectTarget(target, "setPrototypeOf");
    if ((typeof proto !== "object" && typeof proto !== "function") || (proto as unknown) === undefined) {
      throw new TypeError("Object prototype may only be an Object or null: " + shownValue(proto));
    }
    if (Object.getPrototypeOf(object) === proto) {
      return true;
    }
    try {
      Object.setPrototypeOf(object, proto);
      return true;
    } catch (error) {
      if (error instanceof TypeError) {
        return false;
      }
      throw error;
    }
  },
};
__vela_native("defineProperty", Reflect, Symbol.toStringTag, "Reflect", 4);

class Proxy {
  constructor(target: object, handler: object) {
    return __vela_native("makeProxy", target, handler);
  }
  static revocable(target: object, handler: object): { proxy: object; revoke: () => void } {
    const proxy = __vela_native("makeProxy", target, handler);
    return {
      proxy,
      revoke(): void {
        __vela_native("revokeProxy", proxy);
      },
    };
  }
}
