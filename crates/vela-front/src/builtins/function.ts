// `Function.prototype`: `call`, `apply` and `bind`.
// Part of the prelude: see `builtins` in vela-front/src/lib.rs for the order.

// The private name a bound function keeps `[target, thisArg, ...bound]` under, for the VM,
// which makes its calls and its `instanceof`.
const boundTarget = __vela_native("newPrivateSymbol", "bound target");
__vela_native("setIntrinsic", 27, boundTarget);

// CreateListFromArrayLike: the arguments `apply` and `Reflect` are given. By `length` and
// index: an iterator of its own is not asked.
function argumentList(list: unknown): unknown[] {
  if ((typeof list !== "object" && typeof list !== "function") || list === null) {
    throw new TypeError("CreateListFromArrayLike called on non-object");
  }
  const source = list as ArrayLike<unknown>;
  const length = toLength(source.length);
  const out: unknown[] = [];
  for (let i = 0; i < length; i++) {
    out.push(source[i]);
  }
  return out;
}

// True when `body` closes the Function constructor's wrapper before the body ends.
// Strings, comments, and template literals are skipped so a `}` inside them is not a close.
function functionBodyEscapes(body: string): boolean {
  let depth = 1;
  let i = 0;
  while (i < body.length) {
    const ch = body[i];
    const next = i + 1 < body.length ? body[i + 1] : "";
    if (ch === "/" && next === "/") {
      const end = body.indexOf("\n", i);
      i = end < 0 ? body.length : end;
      continue;
    }
    if (ch === "/" && next === "*") {
      const end = body.indexOf("*/", i + 2);
      i = end < 0 ? body.length : end + 2;
      continue;
    }
    if (ch === "'" || ch === '"' || ch === "`") {
      i += 1;
      while (i < body.length) {
        if (body[i] === "\\") {
          i += 2;
          continue;
        }
        if (body[i] === ch) {
          i += 1;
          break;
        }
        i += 1;
      }
      continue;
    }
    if (ch === "{") depth += 1;
    if (ch === "}") {
      depth -= 1;
      if (depth === 0) {
        let j = i + 1;
        while (j < body.length && (body[j] === " " || body[j] === "\n" || body[j] === "\t" || body[j] === "\r")) j += 1;
        return j < body.length;
      }
    }
    i += 1;
  }
  return false;
}

// `Function.prototype` is itself a built-in function: it takes any arguments and returns
// `undefined`, `new` refuses it, and `typeof` calls it "function". Registered first, so
// every function made after it inherits from it.
// Made in a literal, so that it has no name of its own.
const functionPrototype = { "": (): undefined => undefined }[""];
__vela_native("setIntrinsic", 9, functionPrototype);
__vela_native("setPrototype", functionPrototype, Object.prototype);
__vela_native("defineProperty", functionPrototype, "name", "", 4);

// `Function(...args)`, with or without `new`: a function made from source text.
function Function(...args: unknown[]): Function {
  const check = globalObject.__velaCheckStringsCodeGen;
  if (typeof check === "function") (check as () => void)();
  // A classic script, so the function is sloppy unless its body says "use strict".
  const evalFn = globalObject.__velaEvalFunction as ((code: string, known: boolean) => unknown) | undefined;
  if (evalFn === undefined) {
    throw new EvalError("Function constructor is not available");
  }
  const body = args.length > 0 ? stringOf(args[args.length - 1]) : "";
  const params: string[] = [];
  for (let i = 0; i < args.length - 1; i++) {
    params.push(stringOf(args[i]));
  }
  const code = "(function anonymous(" + params.join(",") + "\n) {\n" + body + "\n})";
  const made = evalFn(code, true);
  if (made !== undefined) return made as Function;
  // The wrapper is evaluated as a script. A body that closes the function early
  // would run the rest as top-level code, so reject that the way Node does.
  if (functionBodyEscapes(body)) {
    throw new SyntaxError("Unexpected token '}'");
  }
  return evalFn(code, false) as Function;
}
// `Function.prototype` for the checker; the line below sets it.
declare namespace Function {
  const prototype: Function;
}
__vela_native("defineProperty", Function, "prototype", functionPrototype, 0);

// Factories for bound functions over `parts = [target, thisArg, ...bound]`,
// shared with the VM's `Direct::Bind` via template closures.
function boundConstructor(parts: unknown[]): (...args: unknown[]) => unknown {
  // A constructor's bound function is one too: `new` constructs the target, whose
  // `new.target` is the target itself when `new` named the bound function.
  const made = function (...args: unknown[]): unknown {
    const target = parts[0] as Function;
    if (new.target !== undefined) {
      const list = parts.length === 2 ? args : [...copyRange(parts, 2, parts.length), ...args];
      return Reflect.construct(target, list, new.target === made ? target : new.target);
    }
    return __vela_call(target, parts[1], ...copyRange(parts, 2, parts.length), ...args);
  };
  __vela_native("noPrototype", made);
  return made;
}

function boundArrow(parts: unknown[]): (...args: unknown[]) => unknown {
  return (...args: unknown[]): unknown =>
    __vela_call(parts[0] as Function, parts[1], ...copyRange(parts, 2, parts.length), ...args);
}

// What every function inherits: `call`, `apply`, `bind` and `toString`.
const functionMethods = {
  call(this: Function, thisArg?: unknown, ...args: unknown[]): unknown {
    return __vela_call(this, thisArg, ...args);
  },
  apply(this: Function, thisArg?: unknown, args?: ArrayLike<unknown> | null): unknown {
    if (args === undefined || args === null) {
      return __vela_call(this, thisArg);
    }
    return __vela_call(this, thisArg, ...argumentList(args));
  },
  bind(this: unknown, thisArg?: unknown, ...bound: unknown[]): (...args: unknown[]) => unknown {
    const target = this;
    if (typeof target !== "function") {
      throw new TypeError("Bind must be called on a function");
    }
    const proto = objectPrototype(target);
    const parts = [target, thisArg, ...bound];
    const bound_ = __vela_native("isConstructor", target) ? boundConstructor(parts) : boundArrow(parts);
    __vela_native("privateAdd", bound_, boundTarget, parts);
    if (proto !== functionPrototype) __vela_native("setPrototype", bound_, proto);
    // ToIntegerOrInfinity of a number; anything else counts as 0.
    const own: unknown = ownFlags(target, "length") >= 0 ? target.length : 0;
    const length = typeof own === "number" ? toInteger(own) - bound.length : 0;
    __vela_native("defineProperty", bound_, "length", length > 0 ? length : 0, 4);
    const name: unknown = target.name;
    __vela_native("defineProperty", bound_, "name", "bound " + (typeof name === "string" ? name : ""), 4);
    return bound_;
  },
  // The function's source text, as written; a built-in or bound function shows as V8
  // shows one.
  toString(this: Function): string {
    if (__vela_native("proxyRecord", this) !== undefined) return "function () { [native code] }";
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
};
__vela_native("defineProperty", Function, "length", 1, 4);
__vela_native("defineProperty", functionPrototype, "constructor", Function, 5);

// `caller` and `arguments` (AddRestrictedFunctionProperties): V8 gives `null` for an
// ordinary sloppy function and ignores a write to it, and throws for any other value:
// strict functions, arrows, methods, built-ins and `Function.prototype` itself. Vela runs
// CommonJS files strict, so it gives `null` for every function but `Function.prototype`,
// where V8 gives it for the sloppy ones that code would have.
const restrictedMessage = "'caller', 'callee', and 'arguments' properties may not be accessed on strict mode functions or the arguments objects for calls to them";
function restrictedReceiver(receiver: unknown): void {
  if (typeof receiver !== "function" || receiver === functionPrototype) {
    throw new TypeError(restrictedMessage);
  }
}
const restricted = {
  get caller(): null {
    restrictedReceiver(this);
    return null;
  },
  set caller(_value: unknown) {
    restrictedReceiver(this);
  },
  get arguments(): null {
    restrictedReceiver(this);
    return null;
  },
  set arguments(_value: unknown) {
    restrictedReceiver(this);
  },
};
// %ThrowTypeError%: the getter and setter of `callee` on an `arguments` object that
// maps nothing (strict code, or parameters that are not plain names).
const throwTypeError = function (): never {
  throw new TypeError(restrictedMessage);
};
__vela_native("defineProperty", throwTypeError, "name", "", 0);
__vela_native("defineProperty", throwTypeError, "length", 0, 0);
__vela_native("restrict", throwTypeError, 1);
for (const key of ["arguments", "caller"] as const) {
  const [get, set] = __vela_native("accessorPair", restricted, key);
  __vela_native("defineAccessor", functionPrototype, key, get, set, 3, 4);
}
for (const key of ["call", "apply", "bind", "toString"] as const) {
  __vela_native("defineProperty", functionPrototype, key, functionMethods[key], 5);
}
// What `f.apply` mostly is: then `f.apply(t, arguments)` needs no `arguments` object (see
// `ArgumentsUse` in desugar.rs).
const functionApply = functionMethods.apply;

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
__vela_native("setPrototype", Function, functionPrototype);
