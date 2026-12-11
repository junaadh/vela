# Language support

What the front end accepts today, and what it doesn't. Update this file with every
change to the supported language: one row per feature, the date it was added, and
any deviation from JavaScript. Anything not listed here is unsupported and fails to compile
with an error at its source location; nothing is silently accepted with different
semantics.

Status: **yes** (full JavaScript semantics for the values Vela has), **partial** (see
notes), **no**.

Tests: `crates/vela/tests/language.rs` and `crates/vela/tests/objects.rs` check each case
against values from Node, with and without type evidence, with and without a garbage
collection at every safe point, on both interpreters (`cargo test` and
`cargo test --no-default-features`).

## Values

| Feature | Status | Notes |
|---|---|---|
| `number`, `string`, `boolean`, `null`, `undefined` | yes | Strings are UTF-16. |
| Functions and closures as values | partial | Scoped to one execution. A function with no captures is the same value each time it is evaluated, so two evaluations of one closure-free arrow are `===`. |
| Objects | partial | Plain objects only: literals and property get/set/add, all own data properties in insertion order. No prototypes, so no inherited methods (`o.toString`, `o.hasOwnProperty`) and no `Object.*`. Integer-like keys are ordinary names, kept in insertion order rather than numeric order. Objects convert to `"[object Object]"` (no `valueOf`/`toString` lookup). `typeof` is `"object"`. Added 2026-12-12. |
| Arrays | no | Planned next. |
| Strings' properties | partial | `.length` only. Other properties of strings, numbers and booleans read as `undefined`; setting one is an error. Added 2026-12-12. |
| `Symbol`, `BigInt` | no | |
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
| Unary `+`, `!`, `typeof`, `void`, `~` | yes | `typeof` of an undeclared name is a compile error, not `"undefined"`. Added 2026-12-12. |
| `~`, `&`, `\|`, `^`, `<<`, `>>`, `>>>` | yes | ToInt32/ToUint32, shift counts mod 32. Added 2026-12-12. |
| `in` | yes | Own properties (there are no prototypes). A non-object on the right is a runtime error. Added 2026-12-12. |
| `delete`, `instanceof` | no | |
| `<` | yes | |
| `>`, `<=`, `>=` | yes | `<=` is false on NaN, not `!(b < a)`. Added 2026-12-12. |
| `==`, `!=`, `===`, `!==` | yes | Added 2026-12-12. |
| `&&`, `\|\|`, `??` | yes | Short-circuit; the result is an operand. Added 2026-12-12. |
| `?:` | yes | Added 2026-12-12. |
| Comma `a, b` | yes | Added 2026-12-12. |
| `=` on a local | yes | |
| Property access `o.x`, `o["x"]`, `o[k]` | yes | Computed keys go through ToPropertyKey (numbers print as JavaScript does). Reading from `undefined` or `null` is a runtime error that `catch` cannot catch yet (no `TypeError` objects). Added 2026-12-12. |
| `=`, compound and logical assignment, `++`/`--` on properties | yes | The object and key are evaluated before the right-hand side. Assigning a property of a primitive is an error, as in strict mode. Added 2026-12-12. |
| `+=` `-=` `*=` `/=` `%=` | yes | Added 2026-12-12. |
| `**=`, `&=` `\|=` `^=` `<<=` `>>=` `>>>=` | yes | Added 2026-12-12. |
| `&&=` `\|\|=` `??=` | yes | Assign only when the right side is evaluated. Assigning to a `const` is rejected at compile time even when it would not happen. Added 2026-12-12. |
| `++`, `--` (prefix, postfix) on a local | yes | Postfix returns the old value converted to a number. Added 2026-12-12. |
| Object literals | partial | `{a: 1}`, `{"a b": 1}`, `{1: x}`, `{[k]: v}`, shorthand `{a}`. No methods, getters, setters or spread. `__proto__: x` is an ordinary property. Added 2026-12-12. |
| Optional chaining `?.`, spread `...` | no | |

## Statements

| Feature | Status | Notes |
|---|---|---|
| Expression statements, blocks, empty statement | yes | |
| `let`, `const` | yes | With TDZ checks. |
| `var` | partial | Hoisted to the function, or to the module (as a global), and `undefined` until assigned. No TDZ, redeclarable, the same binding as a parameter of the same name, one binding for a whole `for` loop. Never typed: `var` locals always take the generic path. Destructuring is unsupported, and a `var` may not reuse the name of a captured outer binding (the no-shadowing rule). Added 2026-12-12. |
| Shadowing an outer binding | no | Rejected: `shadowing and duplicate bindings are outside the prototype`. Sibling scopes may reuse a name. |
| Destructuring | no | |
| `if` / `else` | yes | |
| `while` | yes | |
| `do...while` | yes | Added 2026-12-12. |
| `for (init; test; update)` | yes | A `let` in the head is a new binding per iteration, as closures observe. Added 2026-12-12. |
| `for...of`, `for...in` | no | |
| `break`, `continue` | yes | Added 2026-12-12. |
| Labels | yes | On loops, `switch` and blocks; several labels on one statement. Added 2026-12-12. |
| `switch` | yes | `===` matching, lazy in-order case tests, `default` anywhere, fallthrough, one scope for all cases. Bindings declared in a `switch` are never typed (TDZ). Added 2026-12-12. |
| `return` | yes | |
| `throw` | yes | Any value. Unwinds through calls. Uncaught, the call fails with `RunError::Uncaught` holding the value. Added 2026-12-12. |
| `try`/`catch`/`finally` | partial | `catch` with or without a parameter; `finally` runs on every way out and can override with its own `return` or `throw`. Only `throw`n values are catchable: errors the VM raises itself (TDZ, function coercion, limits) end the call. A function containing `try` has no typed copy. No `Error` objects (no objects yet). Added 2026-12-12. |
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
| Default parameters | partial | Used for missing and `undefined` arguments. All parameters are bound before any default runs, so a default that reads a *later* parameter sees its argument instead of throwing. A defaulted parameter's annotation is not checked at entry. Added 2026-12-12. |
| Rest parameters, `arguments` | no | Need arrays. |
| Destructuring parameters | no | |
| `this`, methods, `new`, classes | no | A function stored in a property can be called (`o.f(x)`), but without `this`. |
| Generators, `async`/`await` | no | |

## Modules

| Feature | Status | Notes |
|---|---|---|
| `export function` | yes | Only function exports. |
| Named imports of relative modules | yes | Their exported functions. |
| Named imports of host modules | yes | Host functions registered with `Rt::module`. |
| Default, namespace imports; re-exports; exported values | no | |
| Cyclic imports | no | |
| Top-level statements | yes | Run by the module's `@init`; the CLI prints the last expression statement. |
| Objects at the host boundary | partial | A returned object becomes `Value::Object`, a recursive copy of its own properties; deeper than 64 levels (or cyclic) is an error. Host functions see object arguments as `ValueRef::Object`, without access to their properties yet. Added 2026-12-12. |
| Module-level `let`/`const` used by functions | yes | Readable from every function and closure in the module, and assignable when `let`. They start uninitialized at each top-level call (`Vm::call`), so calling an exported function directly sees them in the TDZ. Not importable across modules. Functions read them as untyped values, so arithmetic on them takes the generic path. Added 2026-12-12. |

## TypeScript

| Feature | Status | Notes |
|---|---|---|
| `number`, `string`, `boolean` annotations | yes | Used as guarded evidence for typed code, never trusted. |
| Other annotations, interfaces, type aliases, `import type` | yes | Ignored. |
| `as`, non-null `!` | yes | Ignored. |
| `enum`, `namespace`, decorators, parameter properties | no | |
