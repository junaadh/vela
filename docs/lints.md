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
`crates/vela-front/src/lint.rs` with its name, default level, groups, `tsconfig.json` flag and,
when swc implements it, the `swc_ecma_lints` rule that does the checking. Names resolve through
swc's resolver: a name it resolves is never reported as undeclared. This table is `vela lints`.

| Lint | Default | Groups | `tsconfig.json` flag | Checked by | Reports |
| --- | --- | --- | --- | --- | --- |
| `undeclared-name` | warn |  |  | Vela | A name nothing declares: a ReferenceError when the code runs |
| `const-assign` | warn |  |  | Vela | Assigning a const, an import or an enum: a TypeError when the code runs |
| `use-before-declaration` | warn |  |  | Vela | A let, const, class or parameter used before its declaration ran, in the same function |
| `class-call-without-new` | warn |  |  | Vela | Calling a class declared in the file without new: a TypeError when it runs |
| `unreachable-code` | warn |  | `allowUnreachableCode` | Vela | Code after a return, throw, break or continue |
| `duplicate-key` | warn |  |  | Vela | An object literal key given twice: the later one wins |
| `unused-variable` | warn | unused | `noUnusedLocals` | Vela | A local, function, class, enum or import that is never read |
| `unused-parameter` | allow | pedantic, unused | `noUnusedParameters` | Vela | A parameter that is never read (prefix it with _ to keep it) |
| `loose-equality` | allow | pedantic |  | Vela | == or != (other than against null), which convert their operands |
| `var-declaration` | allow | pedantic |  | swc | var, which is function-scoped and has no dead zone |
| `shadowing` | allow | pedantic |  | Vela | A binding that hides one of the same name in an outer scope |
| `switch-fallthrough` | allow | pedantic | `noFallthroughCasesInSwitch` | Vela | A non-empty switch case that runs on into the next one |
| `implicit-return` | allow | pedantic | `noImplicitReturns` | Vela | A function that returns a value on some paths and falls off the end on others |
| `implicit-any` | allow | strict | `noImplicitAny` | Vela | A parameter with no type annotation and nothing to infer one from (`.ts` only) |
| `implicit-this` | allow | strict | `noImplicitThis` | Vela | this in a plain function, where its type is unknown (`.ts` only) |
| `mismatched-types` | warn |  |  | Vela | A value that is certainly not of the type written for it; the program still runs (`.ts` only) |
| `use-isnan` | warn |  |  | Vela | A comparison with NaN, which is never equal to anything: use Number.isNaN |
| `valid-typeof` | warn |  |  | swc | typeof compared with a string no type has |
| `compare-neg-zero` | warn |  |  | swc | A comparison with -0, which equals 0: use Object.is |
| `constructor-super` | warn |  |  | swc | A derived constructor without super(), or super() with no parent: an error when it runs |
| `obj-call` | warn |  |  | swc | Calling Math, JSON, Reflect or Atomics as a function: a TypeError |
| `new-symbol` | warn |  |  | swc | new Symbol(): a TypeError |
| `sparse-array` | warn |  |  | swc | An array literal with holes, such as [1, , 2] |
| `cond-assign` | allow | pedantic |  | swc | An assignment where a condition is expected |
| `prefer-const` | allow | pedantic |  | swc | A let that is never reassigned: it could be a const |
| `empty-pattern` | allow | pedantic |  | swc | A destructuring pattern that binds nothing, such as {} |
| `throw-literal` | allow | pedantic |  | swc | Throwing a value that is not an Error, so it has no stack |
| `radix` | allow | pedantic |  | swc | parseInt without a radix |
| `default-param-last` | allow | pedantic |  | swc | A parameter with a default before one without |
| `unknown-lint` | warn |  |  | Vela | A lint setting that names no lint or group, or a malformed vela: comment |

Names starting with `_` are exempt from `unused-*` and `shadowing`. Exported bindings are used.

## Not yet

The rest of TypeScript's type checking. `mismatched-types` compares written primitive, array and
function types with values whose kind is plain from the code, in one file; named types, generics,
`null` and `undefined`, missing properties and the types of imports are left to `tsc`.

An import that the other module does not export is no lint: the program cannot link, and it is an
error as in Node.
