# Language support

What the front end accepts today, and what it doesn't. Update this file with every
change to the supported language: one row per feature, the date it was added, and
any deviation from JavaScript. Anything not listed here is unsupported and fails to compile
with an error at its source location; nothing is silently accepted with different
semantics.

Status: **yes** (full JavaScript semantics for the values Vela has), **partial** (see
notes), **no**.

Tests: `crates/vela/tests/language.rs` checks each case against values from Node, with
and without type evidence, on both interpreters (`cargo test` and
`cargo test --no-default-features`).

## Values

| Feature | Status | Notes |
|---|---|---|
| `number`, `string`, `boolean`, `null`, `undefined` | yes | Strings are UTF-16. |
| Functions and closures as values | partial | Scoped to one execution. A function with no captures is the same value each time it is evaluated, so two evaluations of one closure-free arrow are `===`. |
| Objects, arrays | no | Need a memory model first: per-execution arenas today, a tracing collector planned (ledger §9). |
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
| `delete`, `in`, `instanceof` | no | Need objects. |
| `<` | yes | |
| `>`, `<=`, `>=` | yes | `<=` is false on NaN, not `!(b < a)`. Added 2026-12-12. |
| `==`, `!=`, `===`, `!==` | yes | Added 2026-12-12. |
| `&&`, `\|\|`, `??` | yes | Short-circuit; the result is an operand. Added 2026-12-12. |
| `?:` | yes | Added 2026-12-12. |
| Comma `a, b` | yes | Added 2026-12-12. |
| `=` on a local | yes | |
| `+=` `-=` `*=` `/=` `%=` | yes | Added 2026-12-12. |
| `**=`, `&=` `\|=` `^=` `<<=` `>>=` `>>>=` | yes | Added 2026-12-12. |
| `&&=` `\|\|=` `??=` | yes | Assign only when the right side is evaluated. Assigning to a `const` is rejected at compile time even when it would not happen. Added 2026-12-12. |
| `++`, `--` (prefix, postfix) on a local | yes | Postfix returns the old value converted to a number. Added 2026-12-12. |
| Assignment to anything but a local | no | No properties without objects. |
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
| `for...of`, `for...in` | no | Need iterables and objects. |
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
| `this`, methods, `new`, classes | no | Need objects. |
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
| Module-level `let`/`const` used by functions | yes | Readable from every function and closure in the module, and assignable when `let`. They start uninitialized at each top-level call (`Vm::call`), so calling an exported function directly sees them in the TDZ. Not importable across modules. Functions read them as untyped values, so arithmetic on them takes the generic path. Added 2026-12-12. |

## TypeScript

| Feature | Status | Notes |
|---|---|---|
| `number`, `string`, `boolean` annotations | yes | Used as guarded evidence for typed code, never trusted. |
| Other annotations, interfaces, type aliases, `import type` | yes | Ignored. |
| `as`, non-null `!` | yes | Ignored. |
| `enum`, `namespace`, decorators, parameter properties | no | |
