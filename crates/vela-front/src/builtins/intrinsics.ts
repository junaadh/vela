// Last: the calls without `new` and the classes the VM itself needs (`__vela_intrinsics`).
// Part of the prelude: see `builtins` in vela-front/src/lib.rs for the order.

// `Object(x)`, `String(x)`, `Number(x)`, `Boolean(x)` and `Array(n)` run their constructors.
for (const Callable of [Object, Boolean, Number, String, Array]) {
  __vela_native("classCall", Callable, 1);
}

__vela_intrinsics(
  Error,
  TypeError,
  RangeError,
  ReferenceError,
  Array.prototype,
  String.prototype,
  Number.prototype,
  objectOperator,
  construct,
  Function.prototype,
);
__vela_native("setIntrinsic", 33, SyntaxError);
