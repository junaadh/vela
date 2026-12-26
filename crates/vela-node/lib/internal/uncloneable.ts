// The objects `structuredClone` refuses because they were marked. A module of its own, as
// classes that mark themselves load before `internal/structured_clone`.

const { ObjectGetPrototypeOf, SafeWeakSet } = primordials;

// The prototypes of the classes that are C++'s in Node: `v8.Serializer` asks its host how to
// write their instances. For the VM to ask about one at all, it has a private field or a
// `Symbol.toStringTag`.
const hostPrototypes: object[] = [];

export function addHostClass(cls: { prototype: object }): void {
  hostPrototypes[hostPrototypes.length] = cls.prototype;
}

export function isHostInstance(value: object): boolean {
  let proto = ObjectGetPrototypeOf(value);
  while (proto !== null) {
    for (let i = 0; i < hostPrototypes.length; i++) if (hostPrototypes[i] === proto) return true;
    proto = ObjectGetPrototypeOf(proto);
  }
  return false;
}

// What `markAsUncloneable` (worker_threads', and undici's) was called on. A mark
// only stops an object V8 asks its delegate about: a plain object, an instance,
// an error or a host object, not an array, a Map or any other built-in.
const uncloneableObjects = new SafeWeakSet<object>();
let marked = false;

/** The copy of one of WebAssembly's objects, `null` for one that has none, else `undefined`. */
type WasmClone = (value: object) => object | null | undefined;
// Set as WebAssembly loads: before that there is no such object.
let wasmClone: WasmClone | undefined;

export function setWasmClone(clone: WasmClone): void {
  wasmClone = clone;
}

export function cloneWasm(value: object): object | null | undefined {
  return wasmClone?.(value);
}

type HostClone = (value: object) => object | undefined;
// The same of the classes of Node's own that have copies, or none, each set as its module loads:
// `structuredClone` loads none of them.
const hostClones: HostClone[] = [];
const refusedClasses: Array<(value: object) => boolean> = [];
let untagged: object | undefined;

/** `clone` gives the copy of an instance of a class, and `undefined` for anything else. */
export function addHostClone(clone: HostClone): void {
  hostClones[hostClones.length] = clone;
}

export function cloneHost(value: object): object | undefined {
  for (let i = 0; i < hostClones.length; i++) {
    const made = hostClones[i](value);
    if (made !== undefined) return made;
  }
}

/** `test` says whether a value is an instance of a class without copies. */
export function refuseClones(test: (value: object) => boolean): void {
  refusedClasses[refusedClasses.length] = test;
}

export function isRefused(value: object): boolean {
  for (let i = 0; i < refusedClasses.length; i++) if (refusedClasses[i](value)) return true;
  return false;
}

/** The prototype of the one class with copies whose instances have no `Symbol.toStringTag`, by
 * which the VM's own walk tells the others. */
export function setUntagged(prototype: object): void {
  untagged = prototype;
}

export function untaggedPrototype(): object | undefined {
  return untagged;
}

/** A program can hold a marked object now: see `programMarked`. */
export function noteMark(): void {
  marked = true;
}

export function markAsUncloneable(value: unknown): void {
  marked = true;
  addUncloneable(value);
}

// The mark of a class of Node's own with a `Symbol.toStringTag` (WebSocket, URLPattern),
// which the VM's own walk leaves alone without looking for marks.
export function addUncloneable(value: unknown): void {
  if ((typeof value === 'object' && value !== null) || typeof value === 'function') {
    uncloneableObjects.add(value as object);
  }
}

export function isMarkedUncloneable(value: object): boolean {
  return uncloneableObjects.has(value);
}

/** Whether a program marked something: the VM's own walk does not look for marks. */
export function programMarked(): boolean {
  return marked;
}
