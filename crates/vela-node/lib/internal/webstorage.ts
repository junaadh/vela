// Web Storage as Node 26 has it: `Storage` and `sessionStorage`. Node keeps a store
// in SQLite; this one is in memory, with that store's order and quota.

import { QuotaExceededError } from 'node:internal/per_context/domexception';
import { exoticProxies } from 'node:internal/util';

const {
  ArrayPrototypeSlice,
  ArrayPrototypeSplice,
  Error,
  ObjectCreate,
  ObjectDefineProperty,
  ReflectDefineProperty,
  ReflectDeleteProperty,
  ReflectGet,
  ReflectGetOwnPropertyDescriptor,
  ReflectHas,
  ReflectSet,
  SafeMap,
  SafeWeakMap,
  StringPrototypeCharCodeAt,
  TypeError,
} = primordials;
// Not among Vela's primordials: kept as it was when the library loaded.
const Proxy = globalThis.Proxy;

/** The most a store holds: bytes of its keys and values as UTF-16. */
const kQuota = 10 * 1024 * 1024;

/** The order of SQLite's index on the keys: that of their UTF-16LE bytes. */
function byteOrder(a: string, b: string): number {
  const length = a.length < b.length ? a.length : b.length;
  for (let i = 0; i < length; i++) {
    const x = StringPrototypeCharCodeAt(a, i);
    const y = StringPrototypeCharCodeAt(b, i);
    if (x !== y) return ((x & 0xff) - (y & 0xff)) || x - y;
  }
  return a.length - b.length;
}

class Items {
  #values = new SafeMap<string, string>();
  #keys: string[] = [];
  #size = 0;

  get length(): number {
    return this.#keys.length;
  }

  get(key: string): string | undefined {
    return this.#values.get(key);
  }

  keyAt(index: number): string | undefined {
    return index < this.#keys.length ? this.#keys[index] : undefined;
  }

  keys(): string[] {
    return ArrayPrototypeSlice(this.#keys) as string[];
  }

  #position(key: string): number {
    let low = 0;
    let high = this.#keys.length;
    while (low < high) {
      const middle = (low + high) >>> 1;
      if (byteOrder(this.#keys[middle], key) < 0) low = middle + 1;
      else high = middle;
    }
    return low;
  }

  set(key: string, value: string): void {
    const old = this.#values.get(key);
    const added = old === undefined ? (key.length + value.length) * 2 : (value.length - old.length) * 2;
    if (this.#size + added > kQuota) throw new QuotaExceededError('Setting the value exceeded the quota');
    if (old === undefined) ArrayPrototypeSplice(this.#keys, this.#position(key), 0, key);
    this.#values.set(key, value);
    this.#size += added;
  }

  delete(key: string): void {
    const old = this.#values.get(key);
    if (old === undefined) return;
    ArrayPrototypeSplice(this.#keys, this.#position(key), 1);
    this.#values.delete(key);
    this.#size -= (key.length + old.length) * 2;
  }

  clear(): void {
    this.#values.clear();
    this.#keys = [];
    this.#size = 0;
  }
}

const stores = new SafeWeakMap<object, Items>();

function itemsOf(storage: object): Items {
  const items = stores.get(storage);
  if (items === undefined) throw new TypeError('Illegal invocation');
  return items;
}

function required(method: string, count: number, given: number): void {
  if (given >= count) return;
  const error = new TypeError(
    `Failed to execute '${method}' on 'Storage': ${count} argument${count === 1 ? '' : 's'} required`,
  ) as TypeError & { code: string };
  error.code = 'ERR_MISSING_ARGS';
  throw error;
}

function Storage(): never {
  const error = new Error('Illegal constructor') as Error & { code: string };
  error.code = 'ERR_ILLEGAL_CONSTRUCTOR';
  throw error;
}

// The methods read `arguments`: each has length 0, as Node's native ones do.
const methods = {
  clear(this: object): void {
    itemsOf(this).clear();
  },
  getItem(this: object): string | null {
    const items = itemsOf(this);
    required('getItem', 1, arguments.length);
    return items.get(`${arguments[0]}`) ?? null;
  },
  key(this: object): string | null {
    const items = itemsOf(this);
    required('key', 1, arguments.length);
    return items.keyAt((arguments[0] as number) >>> 0) ?? null;
  },
  removeItem(this: object): void {
    const items = itemsOf(this);
    required('removeItem', 1, arguments.length);
    items.delete(`${arguments[0]}`);
  },
  setItem(this: object): void {
    const items = itemsOf(this);
    required('setItem', 2, arguments.length);
    items.set(`${arguments[0]}`, `${arguments[1]}`);
  },
};

const prototype: object = {};
const length = {
  get(this: object): number {
    return itemsOf(this).length;
  },
}.get;
ObjectDefineProperty(length, 'name', { __proto__: null, value: '' });
ObjectDefineProperty(prototype, 'length', { __proto__: null, get: length, enumerable: true, configurable: false });
const names = ['clear', 'getItem', 'key', 'removeItem', 'setItem'] as const;
for (let i = 0; i < names.length; i++) {
  ObjectDefineProperty(prototype, names[i], {
    __proto__: null, value: methods[names[i]], writable: true, enumerable: true, configurable: true,
  });
}
ObjectDefineProperty(prototype, 'constructor', {
  __proto__: null, value: Storage, writable: true, enumerable: false, configurable: true,
});
ObjectDefineProperty(Storage, 'prototype', { __proto__: null, value: prototype });

/**
 * A `Storage`: its items read, written and listed as properties, those a name on the
 * prototype chain does not hide (Web IDL's named properties).
 */
function createStorage(): object {
  const items = new Items();
  const target = ObjectCreate(prototype) as object;
  const named = (key: string | symbol): string | undefined =>
    typeof key === 'string' && !ReflectHas(target, key) ? items.get(key) : undefined;
  const storage: object = new Proxy(target, {
    get(_target: object, key: string | symbol, receiver: unknown): unknown {
      return named(key) ?? ReflectGet(target, key, receiver);
    },
    set(_target: object, key: string | symbol, value: unknown, receiver: unknown): boolean {
      if (typeof key !== 'string' || receiver !== storage) return ReflectSet(target, key, value, receiver);
      items.set(key, `${value}`);
      return true;
    },
    has(_target: object, key: string | symbol): boolean {
      return ReflectHas(target, key) || named(key) !== undefined;
    },
    getOwnPropertyDescriptor(_target: object, key: string | symbol): PropertyDescriptor | undefined {
      const value = named(key);
      if (value !== undefined) return { value, writable: true, enumerable: true, configurable: true };
      return ReflectGetOwnPropertyDescriptor(target, key);
    },
    defineProperty(_target: object, key: string | symbol, descriptor: PropertyDescriptor): boolean {
      if (typeof key !== 'string') return ReflectDefineProperty(target, key, descriptor);
      // An accessor is dropped without a word, as Node drops it.
      if (!('get' in descriptor) && !('set' in descriptor)) items.set(key, `${descriptor.value}`);
      return true;
    },
    deleteProperty(_target: object, key: string | symbol): boolean {
      if (typeof key !== 'string') return ReflectDeleteProperty(target, key);
      // An item a property of the prototype hides is deleted all the same, as in Node.
      items.delete(key);
      return true;
    },
    ownKeys(): string[] {
      const keys = items.keys();
      const shown: string[] = [];
      for (let i = 0; i < keys.length; i++) {
        if (!ReflectHas(target, keys[i])) shown[shown.length] = keys[i];
      }
      return shown;
    },
    preventExtensions(): boolean {
      return false;
    },
  });
  stores.set(storage, items);
  exoticProxies.add(storage);
  internalBinding('util').markIntercepted(storage);
  return storage;
}

let session: object | undefined;

/** The process's `sessionStorage`. */
function sessionStorage(): object {
  session ??= createStorage();
  return session;
}

export { Storage, sessionStorage };
