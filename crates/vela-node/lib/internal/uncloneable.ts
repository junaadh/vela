// The objects `structuredClone` refuses because they were marked. A module of its own, as
// classes that mark themselves load before `internal/structured_clone`.

const { SafeWeakSet } = primordials;

// What `markAsUncloneable` (worker_threads', and undici's) was called on. A mark
// only stops an object V8 asks its delegate about: a plain object, an instance,
// an error or a host object, not an array, a Map or any other built-in.
const uncloneableObjects = new SafeWeakSet<object>();
let marked = false;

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
