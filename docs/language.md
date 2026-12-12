# Language support

What the front end accepts today, and what it doesn't. Update this file with every
change to the supported language: one row per feature, the date it was added, and
any deviation from JavaScript. Anything not listed here is unsupported and fails to compile
with an error at its source location; nothing is silently accepted with different
semantics.

Problems the compiler can see before the code runs (an undeclared name, assigning a
`const`, TypeScript's `noImplicitAny`, ...) are lints, not errors: see [lints.md](lints.md).

Status: **yes** (full JavaScript semantics for the values Vela has), **partial** (see
notes), **no**.

Tests: `crates/vela/tests/language.rs`, `objects.rs` and `arrays.rs` check each case
against values from Node, with and without type evidence, with and without a garbage
collection at every safe point, on both interpreters (`cargo test` and
`cargo test --no-default-features`).

## Values

| Feature | Status | Notes |
|---|---|---|
| `number`, `string`, `boolean`, `null`, `undefined` | yes | Strings are UTF-16. |
| Functions and closures as values | partial | Functions are objects with own `length` and `name` properties; ordinary functions also have a `prototype` and can be called with `new`. Each evaluation of a function expression or arrow makes a fresh value, even without captures. Function declarations keep one value per execution. `Function.prototype.call`, `apply` and `bind` work; bound functions are not constructors (unlike JavaScript when their target is constructible). Functions and their prototypes are scoped to one execution. Added 2026-12-12. |
| Objects | partial | Plain objects and class instances: literals and property get/set/add, own data properties in insertion order. Reads and `in` follow the prototype chain, including prototypes made with `Object.create` or changed with `Object.setPrototypeOf`; writes call an inherited setter when present, otherwise set an own property. Objects inherit from `Object.prototype` (`hasOwnProperty`, `isPrototypeOf`, `propertyIsEnumerable`, `toString` with its `[object Array]`-style tags, `toLocaleString`, `valueOf`); so do class prototypes, functions (through `Function.prototype`) and the built-in prototypes, so `x instanceof Object` holds for every object. `Object.create(null)` makes one without. `Object.keys`, `values`, `entries`, `assign` and `fromEntries` come from the prelude, with `Object.freeze`, `seal`, `preventExtensions`, `isFrozen`, `isSealed`, `isExtensible`, `defineProperty`, `defineProperties`, `getOwnPropertyDescriptor`, `getOwnPropertyNames`, `getPrototypeOf`, `setPrototypeOf` and `create`. Properties have JavaScript's attributes (writable, enumerable, configurable) and objects can be made non-extensible: writing a read-only property, adding to a non-extensible object or deleting a non-configurable property is a `TypeError`, as in strict mode. Class methods, `constructor` and errors' `message` and `stack` are not enumerable, and `C.prototype` is fixed. Subclasses inherit static members through their class prototype. `Object.keys`, `for...in` and spread list enumerable own properties. Arrays can be frozen, sealed or made non-extensible; their elements cannot get other attributes. Accessor properties (getters and setters, from classes, literals or `defineProperty`) run on reads, writes and method calls, through the prototype chain, with the right `this`. Object spread and rest call an own enumerable getter, in key order, as JavaScript does (through the prelude's `copyDataProperties`; plain data is copied by the VM). Keys are listed as JavaScript lists them: integer-like keys (array indices) first in ascending order, then the others in insertion order. Every operator (`+`, `-`, `*`, `/`, `%`, `**`, unary `-`, `+` and `~`, the bitwise and shift operators, `<`, `<=`, `>`, `>=`, `==`), template literals, `String(x)`, `Number(x)` and `join` convert an object through its `valueOf` and `toString` methods as in JavaScript (`"" + error` is `"Error: message"`), or to `"[object Object]"` when it has neither. `==` converts only an object compared with a primitive. Known gap: `a > b` and `a >= b` convert `b` before `a` (JavaScript converts `a` first), which shows only when both have `valueOf`/`toString` with side effects. `typeof` is `"object"`, or `"function"` for a class. Exports to the host carry own properties only. Added 2026-12-12; prototypes 2026-12-12; `Object.*` 2026-12-12. |
| Arrays | partial | Literals, indexing, `length` (readable and assignable). `push`, `pop`, `join`, `indexOf`, `includes` and `slice` are built into the VM; the prelude's `Array.prototype` adds `at`, `concat`, `copyWithin`, `entries`, `every`, `fill`, `filter`, `find`, `findIndex`, `findLast`, `findLastIndex`, `flat`, `flatMap`, `forEach`, `keys`, `lastIndexOf`, `map`, `reduce`, `reduceRight`, `reverse`, `shift`, `some`, `sort` (stable), `splice`, `toReversed`, `toSorted`, `toSpliced`, `toString`, `unshift`, `values` and `with`, and methods added to `Array.prototype` work on every array. `keys`, `values` and `entries` return iterators, and `Array.prototype[Symbol.iterator]` is `values`. Callbacks get `(value, index, array)` and the optional `thisArg` as `this`; a callback that is not a function is a `TypeError` before anything runs. `Array.isArray`, `Array.of`, `Array.from` (iterables, including strings by code point, and array-likes) and `Array(n)`. Holes as in JavaScript: `[1, , 3]`, `new Array(n)`, `delete a[i]`, a longer `length` and writing past the end leave elements that are not there: `i in a` is false, reads give `undefined` (or what `Array.prototype` has under that index), `Object.keys`, `for...in` and object spread skip them, and the library treats them as the specification does (`forEach`, `map`, `filter`, `reduce`, `some`, `every`, `indexOf`, `lastIndexOf`, `flat` skip them; `map`, `slice`, `concat`, `reverse`, `splice`, `shift`, `unshift` keep them; `sort` moves them last; `join`, `includes`, `find`, iteration, spread and the `to*` methods read them as `undefined`). Filling a hole in a non-extensible array is a `TypeError`. At most 2^26 elements. Named properties other than `length` cannot be set. Arrays convert to their elements joined with commas, in `+`, `==`, `<` and unary `+`, as in JavaScript. `typeof` is `"object"`. Added 2026-12-12; library 2026-12-12. |
| Strings' properties and methods | partial | `.length`, indexing (`s[i]` is a one-unit string, `undefined` past the end). `indexOf`, `includes` and `slice` are built into the VM; the prelude's `String.prototype` adds `at`, `charAt`, `charCodeAt`, `codePointAt`, `concat`, `endsWith`, `lastIndexOf`, `localeCompare` (code-unit order), `padEnd`, `padStart`, `repeat`, `replace` and `replaceAll` (string patterns; a function replacement gets `(match, offset, string)`), `split` (string separators), `startsWith`, `substring`, `substr`, `toLowerCase`, `toUpperCase`, `toString`, `trim`, `trimEnd`, `trimStart` and `valueOf`. No regular expressions. `String.fromCharCode`. Numbers have `toFixed` (exact, halves away from zero) and `toString(radix)`. Booleans have no methods. Setting a property on a primitive is an error. Added 2026-12-12; library 2026-12-12. |
| Standard library | partial | A prelude written in TypeScript, one file per area in `crates/vela-front/src/builtins/` (as JavaScriptCore's `builtins/` and SpiderMonkey's self-hosted `builtin/` are), compiled into programs that mention one of its names: `Error` and its subclasses; `Math` (every function and constant; `Math.random` is seeded unpredictably for each run); `Number` (`isNaN`, `isFinite`, `isInteger`, `isSafeInteger`, `parseInt`, `parseFloat`, the constants), `String`, `Boolean`, `Array`, `Object` (with `Object.is`) and `Function` (`call`, `apply`, `bind`); `Map`, `Set`, `WeakMap` and `WeakSet` (below); the globals `parseInt`, `parseFloat`, `isNaN`, `isFinite`, `NaN` and `Infinity`. What has to be Rust (`Math` functions, parsing, case mapping, trimming, `split`, `Object.keys`) is native. `Symbol` (see below). `Object.prototype.toString` reads `Symbol.toStringTag` (`"[object Map]"`). No `JSON`, `Date`, `RegExp`, `Promise`. Local bindings may reuse their names (`const String = ...`). Added 2026-12-12. |
| `Symbol` | partial | `Symbol()` and `Symbol(description)` make unique symbols (`new Symbol` is a `TypeError`); `Symbol.for` and `Symbol.keyFor` share a registry; `description`, `toString`, and the well-known `Symbol.iterator`. `typeof` is `"symbol"`. Symbols are property keys (`o[s]`, `{[s]: v}`, `s in o`, `delete o[s]`) that `Object.keys`, `getOwnPropertyNames`, `for...in` and `Object.entries` skip; `Object.getOwnPropertySymbols` lists them, and object spread and `Object.assign` copy enumerable ones. `String(s)` gives `"Symbol(desc)"`; converting one implicitly (`s + ""`, `` `${s}` ``, `s * 2`) is a `TypeError`, as in JavaScript. Other well-known symbols (`Symbol.toPrimitive`, `Symbol.hasInstance`, `Symbol.asyncIterator`, ...) are not there yet. Added 2026-12-12. |
| `BigInt` | no | |
| `Map`, `Set`, `WeakMap`, `WeakSet` | yes | Insertion-ordered, with SameValueZero keys (`NaN` finds `NaN`, `-0` is `0`): `get`, `set`, `has`, `delete`, `clear`, `size`, `forEach`, `keys`, `values`, `entries`, iteration and spread, `Map.groupBy`, and the `Set` methods `union`, `intersection`, `difference`, `symmetricDifference`, `isSubsetOf`, `isSupersetOf` and `isDisjointFrom` (on any set-like argument). Iterators see entries added while they run and skip deleted ones. Constructors take any iterable; subclasses work. The entries live in a store indexed in Rust (`vela-vm/src/heap/collections.rs`), hashed by content for strings and by identity otherwise. `WeakMap` and `WeakSet` accept only objects and unregistered symbols and have no size or iteration; Vela holds their entries strongly, which a program cannot observe without `WeakRef`. An iterator abandoned before its end keeps its collection from compacting deleted entries (the memory, not the behavior). Added 2026-12-12. |
| Template literals | yes | Untagged. Values convert as with `+` on a string. Added 2026-12-12. |
| Tagged templates, `String.raw` | no | |
| Regular expressions | no | |
| Function → primitive conversion | no | A runtime error (`function coercion is outside the prototype`), e.g. `f + 1`, `f == 1`. |

## Operators

| Feature | Status | Notes |
|---|---|---|
| `+` `-` `*` `/` | yes | |
| `%` | yes | Sign of the dividend, as `fmod`. Added 2026-12-12. |
| `**` | yes | `1 ** NaN` and `(-1) ** Infinity` are NaN, as in JavaScript (not `powf`). Added 2026-12-12. |
| Unary `-` | yes | |
| Unary `+`, `!`, `typeof`, `void`, `~` | yes | `typeof` of an undeclared name is `"undefined"`. Added 2026-12-12. |
| `~`, `&`, `\|`, `^`, `<<`, `>>`, `>>>` | yes | ToInt32/ToUint32, shift counts mod 32. Added 2026-12-12. |
| `in` | yes | Own and inherited properties; on arrays, indices below the length and `length`. A non-object on the right is a runtime error. Added 2026-12-12. |
| `instanceof` | yes | Against classes and constructor functions: whether the right side's `prototype` is on the left side's prototype chain. A non-callable right side raises `TypeError`. Arrays are instances of `Array`; functions are instances of `Function`. Added 2026-12-12. |
| `delete` | yes | `delete o.x`, `delete o[k]`: removes an own property (`true`, also when there was none). On an array, an element becomes a hole; `length` and a string's characters cannot be deleted (`TypeError`, as in strict mode). `delete x` on a variable is a compile error, as in strict mode. Added 2026-12-12. |
| `<` | yes | |
| `>`, `<=`, `>=` | yes | `<=` is false on NaN, not `!(b < a)`. Added 2026-12-12. |
| `==`, `!=`, `===`, `!==` | yes | Added 2026-12-12. |
| `&&`, `\|\|`, `??` | yes | Short-circuit; the result is an operand. Added 2026-12-12. |
| `?:` | yes | Added 2026-12-12. |
| Comma `a, b` | yes | Added 2026-12-12. |
| `=` on a local | yes | |
| Property access `o.x`, `o["x"]`, `o[k]` | yes | Computed keys go through ToPropertyKey (numbers print as JavaScript does). Reading from `undefined` or `null` is a `TypeError`. Added 2026-12-12. |
| `=`, compound and logical assignment, `++`/`--` on properties | yes | The object and key are evaluated before the right-hand side. Assigning a property of a primitive is an error, as in strict mode. Added 2026-12-12. |
| `+=` `-=` `*=` `/=` `%=` | yes | Added 2026-12-12. |
| `**=`, `&=` `\|=` `^=` `<<=` `>>=` `>>>=` | yes | Added 2026-12-12. |
| `&&=` `\|\|=` `??=` | yes | Assign only when the right side is evaluated. Added 2026-12-12. |
| `++`, `--` (prefix, postfix) on a local | yes | Postfix returns the old value converted to a number. Added 2026-12-12. |
| Object literals | partial | `{a: 1}`, `{"a b": 1}`, `{1: x}`, `{[k]: v}`, shorthand `{a}`, methods `{m() {}}`, spread `{...o}` (own properties in order; arrays and strings give their indices, other primitives nothing). Getters and setters. `__proto__: x` is an ordinary property. Added 2026-12-12; spread 2026-12-12. |
| Array literals | yes | `[a, b, c]`, holes (`[1, , 3]`), spread `[...xs]` over any iterable (strings by code point). Added 2026-12-12; spread 2026-12-12; holes 2026-12-12. |
| Method calls `o.f(x)`, `o["f"](x)` | yes | Built-in methods on arrays and strings (see Values); otherwise the property is read (own or inherited) and called with `this` = `o`. Added 2026-12-12. |
| Spread arguments `f(...xs)` | yes | In calls, method calls (built-in methods too: `a.push(...xs)`), `new`, `super(...)`. Over any iterable; not to host functions. Added 2026-12-12. |
| Optional chaining `?.` | yes | `a?.b`, `a?.[k]`, `f?.(x)`, `o.m?.(x)` (called with `this` = `o`); a `null` or `undefined` before `?.` makes the rest of the chain `undefined` without evaluating it; parentheses end a chain. Not as an assignment target. Added 2026-12-12. |

## Statements

| Feature | Status | Notes |
|---|---|---|
| Expression statements, blocks, empty statement | yes | |
| `let`, `const` | yes | With TDZ checks. Assigning to a `const` is a `TypeError` when the assignment runs (after its right side is evaluated). |
| Undeclared names | yes | Reading or assigning a name nothing declares is a `ReferenceError` (`x is not defined`) when that code runs, not a compile error, as in strict-mode JavaScript. Added 2026-12-12. |
| `var` | partial | Hoisted to the function, or to the module (as a global), and `undefined` until assigned. No TDZ, redeclarable, the same binding as a parameter of the same name, one binding for a whole `for` loop. Never typed: `var` locals always take the generic path. A `var` in a closure may reuse the name of a captured outer binding, shadowing it. Added 2026-12-12. |
| Shadowing | yes | An inner block, function, parameter, `catch` or loop binding may reuse an outer name, including a module function's or a library global's; closures see the innermost. Declaring a name twice in one scope is an error (`` `x` is already declared in this scope ``), as is a `let` or `const` repeating a parameter. Module-level duplicates are rejected the same way. Added 2026-12-12. |
| Destructuring | yes | Object and array patterns, nested, with defaults, holes, array rest and object rest, in declarations, parameters, assignments (members as targets: `[o.a, o.b] = ...`), `for...of` heads and `catch`. Rewritten into plain bindings after parsing. Array patterns read an array by index and anything else through the iterator protocol (a string by code point); a value that is not iterable is a `TypeError`. The iterator is run to its end first, not step by step, and is not closed early. Object rest after a computed key is unsupported. A function with pattern parameters (or one that reads `arguments`) takes a single rest parameter and binds its parameters from it in order, so it has no typed copy for them. Added 2026-12-12. |
| `if` / `else` | yes | |
| `while` | yes | |
| `do...while` | yes | Added 2026-12-12. |
| `for (init; test; update)` | yes | A `let` in the head is a new binding per iteration, as closures observe. Added 2026-12-12. |
| `for...of` | partial | Over any iterable: an array by index (its length is read on every iteration, so elements pushed during the loop are visited; a replaced `Array.prototype[Symbol.iterator]` is not consulted), anything else through `[Symbol.iterator]()` and `next()`, one step per iteration (strings by code point). A value that is not iterable is a `TypeError`. `break`, `return` and `throw` do not call the iterator's `return()` yet. `let`/`const` are a fresh binding per iteration; `var` and an existing variable work too. Destructuring heads work. No `for await`, no generators, no `Map`/`Set`. Iterator protocol 2026-12-12. Added 2026-12-12. |
| `for...in` | yes | Own enumerable keys, then each prototype's, in JavaScript's key order (integer-like keys first), each name once: an object's own property, enumerable or not, hides the same name further up the chain. Arrays and strings give their indices (as strings); nothing for `null`, `undefined` and other primitives. Rewritten into `for...of` over the key list, taken once at the start. Added 2026-12-12. |
| `break`, `continue` | yes | Added 2026-12-12. |
| Labels | yes | On loops, `switch` and blocks; several labels on one statement. Added 2026-12-12. |
| `switch` | yes | `===` matching, lazy in-order case tests, `default` anywhere, fallthrough, one scope for all cases. Bindings declared in a `switch` are never typed (TDZ). Added 2026-12-12. |
| `return` | yes | |
| `throw` | yes | Any value. Unwinds through calls. Uncaught, the call fails with `RunError::Uncaught` holding the value. Added 2026-12-12. |
| `try`/`catch`/`finally` | partial | `catch` with or without a parameter (a pattern too); `finally` runs on every way out and can override with its own `return` or `throw`. Thrown values are caught, and so are the VM's own errors, as `TypeError` (not a function, not iterable, reading properties of `undefined`, ...), `RangeError` (invalid array length, too long) or `ReferenceError` (use before initialization); a failing host function is an `Error`. Resource limits (steps, call depth, heap) and internal errors cannot be caught. A caught VM error has a `stack` too. A function containing `try` has no typed copy. Added 2026-12-12; VM errors caught 2026-12-12. |
| `Error`, `TypeError`, `RangeError`, `ReferenceError`, `SyntaxError` | partial | Classes from a small prelude compiled into programs whose source mentions `Error` or `try`: `new Error(message)`, `message`, `name` (on the prototype), `toString()`, subclassing with `extends`, `instanceof`. `stack` (`"Name: message"` then a line `    at name (file:line:column)` per frame, captured by the constructor; an own, non-enumerable property, made before `message` as V8 does), no `cause`. `Error(message)` without `new` constructs too. A program may declare its own class with one of these names; caught VM errors still use the built-in ones. `"" + error` gives `"Name: message"` through `toString`. Added 2026-12-12. |
| `with`, `debugger` | no | |

## Functions

| Feature | Status | Notes |
|---|---|---|
| Function declarations, hoisted | yes | |
| Function expressions (anonymous), arrow functions | yes | |
| Named function expressions | yes | The name is visible inside the body only, and may reuse an outer name. Added 2026-12-12. |
| Closures over enclosing locals | yes | Captured locals live in cells. |
| Calls with missing or extra arguments | yes | Missing are `undefined`, extra are dropped. |
| Recursion | yes | Depth limited by `Limits::call_depth`. |
| Default parameters | partial | Used for missing and `undefined` arguments. Parameters are bound left to right: a default sees the parameters before it, and reading a later one is a `ReferenceError` (its TDZ), as in JavaScript. A defaulted parameter's annotation is not checked at entry. Added 2026-12-12. |
| Rest parameters `...xs` | yes | The last parameter, a plain name; an array of the remaining arguments (empty when there are none), also for calls from the host. A function with one is entered through the slower call path. Added 2026-12-12. |
| `arguments` | yes | In functions and methods (not constructors), and in arrows through the enclosing function. A real array of every argument, not linked to the parameters (as in strict mode). A function that reads it takes `(...arguments)` and binds its parameters from it, so it has no typed copy for its parameters and is entered through the rest-parameter call path. Added 2026-12-12. |
| Destructuring parameters | yes | See Destructuring. Added 2026-12-12. |
| `this` | yes | A function's own `this`: the object of a method call, the new object in a constructor, `undefined` in a plain call (strict mode). Arrows see the enclosing function's. `undefined` at the top level. Added 2026-12-12. |
| `new` | partial | Classes and ordinary functions are constructors; arrows and bound functions are not. A constructor that returns an object gives that object. No `new.target`. Calling a class without `new` is a `TypeError`, except for the built-in classes that allow it: `String(x)`, `Number(x)`, `Boolean(x)` and `Array(n)` convert or build, and `Error(message)` (and its subclasses) constructs. Added 2026-12-12. |
| Classes | partial | Declarations (hoisted like `const`) and expressions; constructors; methods; instance fields (initialized before the constructor body, or right after `super()` in a derived class); static methods and fields; `extends` with `super(...)` and `super.m(...)` in constructors and instance methods. A derived class without a constructor passes all its arguments to its parent's. Getters and setters (instance and static, reached through `super` too). Classes have own `name` and `length` properties; derived classes inherit static members. Unsupported: private `#names`, static blocks, computed field names, `super` in static methods, decorators, extending anything but a class. `declare` and `abstract` members are skipped. Added 2026-12-12. |
| Generators, `async`/`await` | no | |

## Modules

| Feature | Status | Notes |
|---|---|---|
| Exports | yes | `export` on `function`, `class`, `const`, `let` and `var` (patterns too), `export default` (a function, a class or any expression; anonymous ones are named `default`), `export { a, b as c }`, `export { x } from`, `export * from` and `export * as ns from`. Normalized after parsing into declarations and export lists. Added 2026-12-12; all forms 2026-12-12. |
| Imports | yes | Named, default and namespace imports (`import * as ns`), side-effect imports (`import "./x"`). Imported bindings are live (a module that changes an exported `let` is seen by its importers) and read-only (assigning one is a `TypeError`). A namespace object has no prototype, lists the exports sorted, reads them live and is not extensible; its exports are described as writable, enumerable, non-configurable data properties (assigning one is a `TypeError`), and its `Symbol.toStringTag` is `"Module"`. Exact namespace objects 2026-12-12. A missing export is a compile error, as JavaScript's link error is. Host modules (registered with `Rt::module`) give named function imports. Added 2026-12-12. |
| Cyclic imports | yes | Modules initialize dependencies first, in import order, each once, as JavaScript evaluates them; in a cycle the module reached first runs last, and a binding read before its module ran is in the TDZ (`ReferenceError`). Functions are hoisted across the cycle. Added 2026-12-12. |
| Resolution | yes | Relative specifiers as TypeScript's `bundler` resolution: the file itself, `./a.js` meaning `a.ts` (`.mjs` for `.mts`, `.cjs` for `.cts`), an extensionless `./a` as `a.ts`, `a.tsx`, `a.mts`, `a.js`, `a.mjs`, `a.cjs`, then `a/index.ts` or `a/index.js`. A specifier that finds only `a.d.ts` is types-only: importing a value from it is an error. Sources may be `.js`, `.mjs`, `.cjs`, `.ts`, `.mts` or `.cts`; all are ES modules. Imports TypeScript only uses as types are removed (as `tsc` removes them). Added 2026-12-12. |
| JavaScript with declaration files | yes | A `.d.ts` beside a `.js` (`a.d.ts` for `a.js`, `a.d.mts` for `a.mjs`) gives its functions, classes (constructor and methods) and function-valued `const`s the parameter types it declares, as type evidence: such code gets the same typed, guarded copies as TypeScript, and calls with other types still take the generic path. Overloaded declarations and optional parameters give none. Added 2026-12-12. |
| CommonJS (`require`, `module.exports`, `export =`) | no | An error that says so for `export =` and `import x = require()`. |
| Top-level statements | yes | Run by the module's `@init`; the CLI prints the last expression statement. |
| Objects and arrays at the host boundary | partial | A returned object becomes `Value::Object`, a recursive copy of its own properties, and an array `Value::Array`; deeper than 64 levels (or cyclic) is an error. Both can be passed in as arguments. Host functions see them as `ValueRef::Object` and `ValueRef::Array`, without access to their contents yet. Added 2026-12-12. |
| Module-level `let`/`const` used by functions | yes | Readable from every function and closure in the module, and assignable when `let`. They start uninitialized at each top-level call (`Vm::call`), so calling an exported function directly sees them in the TDZ. Not importable across modules. Functions read them as untyped values, so arithmetic on them takes the generic path. Added 2026-12-12. |

## TypeScript

| Feature | Status | Notes |
|---|---|---|
| `number`, `string`, `boolean` annotations | yes | Used as guarded evidence for typed code, never trusted. |
| Other annotations, interfaces, type aliases, `import type` | yes | Removed by swc's TypeScript transform before compiling; the `number`, `string` and `boolean` annotations on bindings are kept as evidence for typed code. |
| `as`, non-null `!` | yes | Ignored. |
| `enum` | yes | Compiled by swc's TypeScript transform, as Node's type stripping does: numeric (auto-incremented), string and computed members, `const enum`, exported enums, declaration merging, the reverse mapping for numeric members (`E[0] === "A"`). Added 2026-12-12; through swc 2026-12-12. |
| Parameter properties | yes | `constructor(public x: number, private y = 2)`, by swc's TypeScript transform with define semantics (as Node): `this.x = x` runs after the instance fields are initialized. `readonly` is not enforced (it is a type). Added 2026-12-12; through swc 2026-12-12. |
| `namespace` | yes | By swc's TypeScript transform: nested and merged namespaces, exported members as properties. Added 2026-12-12. |
| Decorators | no | |
