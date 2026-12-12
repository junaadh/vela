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
}
__vela_native("setIntrinsic", 9, Function.prototype);
// Made before `Function.prototype` was there.
__vela_native("classParent", Object, undefined);
__vela_native("classParent", Function, undefined);
