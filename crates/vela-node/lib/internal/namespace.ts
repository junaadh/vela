// Object-literal methods are enumerable; a built-in namespace's are not. The prelude has
// its own `hideOwnFunctions` (builtins/object.ts), which these modules cannot reach.
const { ObjectDefineProperty, ObjectKeys, ReflectGet } = primordials;

export function hideOwnFunctions(owner: object, keepEnumerable?: (name: string) => boolean): void {
  const keys = ObjectKeys(owner);
  for (let i = 0; i < keys.length; i++) {
    const key = keys[i];
    const value: unknown = ReflectGet(owner, key);
    if (typeof value !== 'function' || (keepEnumerable !== undefined && keepEnumerable(key))) continue;
    ObjectDefineProperty(owner, key, { __proto__: null, value, writable: true, enumerable: false, configurable: true });
  }
}
