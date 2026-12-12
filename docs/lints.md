# Lints

Vela runs JavaScript and TypeScript exactly as Node does. Problems the compiler can see
before the code runs are reported as **lints**, the way rustc and clippy do it: they never
change what the program does, and each can be allowed, warned about or denied.

```
warning[undeclared-name]: `totl` is not declared: a ReferenceError when this runs
 --> app.ts:2:6
  |
2 | "" + totl;
  |      ^^^^
  |
  = note: `undeclared-name` is on by default
  = help: a similar name is in scope: `total`
```

## Levels

- `allow`: not reported.
- `warn`: reported; the program still compiles and runs.
- `deny`: reported as an error; the compile fails (`could not compile ...: 1 denied lint`).

## Groups

- `pedantic`: stricter style checks, off by default.
- `unused`: `unused-variable` and `unused-parameter`.
- `strict`: TypeScript's `strict` checks Vela implements (`implicit-any`, `implicit-this`).
- `all`: every lint.
- `warnings`: every lint that would warn, so `deny(warnings)` turns warnings into errors.

## Setting levels

Later sources override earlier ones; within one source, groups apply before single lints.

1. **Defaults**, in the table below.
2. **`tsconfig.json`**, the nearest one above the file (with comments and trailing commas,
   following a relative or `node_modules` `extends`). `strict: true` warns on the `strict`
   group; each flag in the table warns on its lint when `true` and allows it when `false`.
   TypeScript reports these as errors; Vela warns, since the program runs either way. Use
   `package.json` to deny them.
3. **`package.json`**, the nearest one above the file:
   ```json
   { "vela": { "lints": { "pedantic": "warn", "loose-equality": "deny", "unused-variable": "allow" } } }
   ```
4. **The command line** (`vela run -W pedantic -D warnings -A unused-variable app.ts`, later
   flags overriding earlier ones), or `Rt::set_lints` with a `LintConfig` when embedding.
   `vela lints` lists every lint and group; `vela completions <shell>` prints a completion
   script that completes them.
5. **A file comment**, anywhere in the file: `//! vela: warn(pedantic) allow(shadowing)`.
6. **A line comment**: `// vela: allow(undeclared-name)` on its own line covers the statement on
   the next line (a whole function, if that is what starts there); at the end of a line of
   code, it covers that line.

An unknown lint or group in any of these is itself reported (`unknown-lint`).

## Lints

Each lint is a variant of `vela::lint::Lint` and each group of `Group`, declared once in
`crates/vela-front/src/lint.rs` with its name, default level, groups and `tsconfig.json` flag.

| Lint | Default | Groups | `tsconfig.json` flag | Reports |
| --- | --- | --- | --- | --- |
| `undeclared-name` | warn |  |  | a name nothing declares: a `ReferenceError` when the code runs |
| `const-assign` | warn |  |  | assigning a `const`, an import or an enum: a `TypeError` when it runs |
| `use-before-declaration` | warn |  |  | a `let`, `const`, class or parameter used before its declaration ran, in the same function |
| `class-call-without-new` | warn |  |  | calling a class declared in the file without `new` |
| `unreachable-code` | warn |  | `allowUnreachableCode` (inverted) | statements after `return`, `throw`, `break` or `continue` |
| `duplicate-key` | warn |  |  | an object literal key given twice |
| `unused-variable` | warn | unused | `noUnusedLocals` | a local, function, class, enum or import never read |
| `unused-parameter` | allow | pedantic, unused | `noUnusedParameters` | a parameter never read |
| `loose-equality` | allow | pedantic |  | `==` and `!=`, except against `null` |
| `var-declaration` | allow | pedantic |  | `var` |
| `shadowing` | allow | pedantic |  | a binding hiding one of the same name in an outer scope |
| `switch-fallthrough` | allow | pedantic | `noFallthroughCasesInSwitch` | a non-empty `case` that runs on into the next |
| `implicit-return` | allow | pedantic | `noImplicitReturns` | a function returning a value on some paths and falling off the end on others |
| `implicit-any` | allow | strict | `noImplicitAny` | (`.ts`) a parameter of a function declaration, method or unannotated function variable with no type annotation and no default |
| `implicit-this` | allow | strict | `noImplicitThis` | (`.ts`) `this` in a plain function without a `this:` parameter |
| `unknown-lint` | warn |  |  | a lint setting naming no lint or group, or a malformed `vela:` comment |

Names starting with `_` are exempt from `unused-*` and `shadowing`. Exported bindings are used.

## Not yet

TypeScript's type checking (`strictNullChecks`, assignability, wrong argument types, missing
properties) is planned as further lints, grown from the types Vela already infers.
