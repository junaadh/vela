// `Function.prototype`: `call`, `apply` and `bind`.
// Part of the prelude: see `builtins` in vela-front/src/lib.rs for the order.

// What every function inherits: `call`, `apply` and `bind`.
class Function {
  call(thisArg?: unknown, ...args: unknown[]): unknown {
    return __vela_call(this, thisArg, ...args);
  }
  apply(thisArg?: unknown, args?: ArrayLike<unknown> | null): unknown {
    if (args === undefined || args === null) {
      return __vela_call(this, thisArg);
    }
    return __vela_call(this, thisArg, ...Array.from(args));
  }
  bind(thisArg?: unknown, ...bound: unknown[]): (...args: unknown[]) => unknown {
    const target = this;
    const bound_ = (...args: unknown[]): unknown => __vela_call(target, thisArg, ...bound, ...args);
    __vela_native("defineProperty", bound_, "name", "bound " + target.name, 4);
    const length = target.length - bound.length;
    __vela_native("defineProperty", bound_, "length", length > 0 ? length : 0, 4);
    return bound_;
  }
  // The function's source text, as written; a built-in or bound function shows as V8
  // shows one.
  toString(): string {
    const source: string | null | undefined = __vela_native("functionSource", this);
    if (source === undefined) {
      throw new TypeError("Function.prototype.toString requires that 'this' be a Function");
    }
    if (source !== null) {
      return source;
    }
    const name: unknown = (this as { name?: unknown }).name;
    const shown = typeof name === "string" && !name.startsWith("bound ") ? name : "";
    return "function " + shown + "() { [native code] }";
  }
}
__vela_native("setIntrinsic", 9, Function.prototype);

// A function put under a computed key takes the key as its `name` (SetFunctionName): a
// symbol gives "[description]", or "" with none; accessors add "get " or "set ". Returns
// the key converted once, for the definition to use.
function nameByKey(f: unknown, key: unknown, prefix: string): string | symbol {
  const property = toPropertyKey(key);
  let name: string;
  if (typeof property === "symbol") {
    const description: string | undefined = __vela_native("symbolDescription", property);
    name = description === undefined ? "" : "[" + description + "]";
  } else {
    name = property;
  }
  __vela_native("defineProperty", f, "name", prefix === "" ? name : prefix + " " + name, 4);
  return property;
}
// What modules call it by (`%name_by_key`): a prelude global, which a function is not.
const nameByKeyGlobal = nameByKey;
// Made before `Function.prototype` was there.
__vela_native("classParent", Object, undefined);
__vela_native("classParent", Function, undefined);
