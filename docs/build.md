# Building packages

Most of it is in `package.json` already. `vela build` makes an executable of each program in `bin` that is
TypeScript, in `dist/`, and `exports` says what other packages can import, as plain TypeScript too:

```json
{
  "name": "@acme/server",
  "type": "module",
  "bin": { "acme": "./src/main.ts" },
  "dependencies": { "@acme/math": "workspace:*" }
}
```

A `bin` that is one path has the package's name without its scope. One that names JavaScript is left alone: it is
made by another tool, or for npm. In a package `vela build` builds that package, and at the root of a workspace
all that have something to build. Nothing has to be built to run a program from its source
(`vela src/main.ts`), and `import.meta.main` is true in the file that was started, as in Node.

# Build files

What `package.json` cannot say is in a build file, in TypeScript: options, steps, C libraries, and more of an
executable than its main file. Added 2027-01-01. The file is named in `package.json`; Vela does not
guess, as many packages have a `build.ts` of another kind. The programs of `bin` are built with what it names,
but for those it has in `executables` by the same name or main file.

```json
{
  "name": "app",
  "type": "module",
  "imports": { "#options": "./.vela/gen/options.ts" },
  "vela": { "build": "./build.ts" }
}
```

```ts
import { defineBuild } from 'vela:build';

export default defineBuild({
  options: { channel: ['stable', 'beta'], trace: false },
  build: ({ channel, mode }) => ({
    executables: {
      server: { main: 'src/main.ts', output: `dist/${channel}/server`, include: ['public'] },
    },
    optimize: { native: mode === 'release' },
  }),
});
```

```sh
vela build                                # all executables of the package around this folder
vela build server --release               # one of them
vela build --set channel=beta --set trace # with options
vela build css                            # a step and what it needs
vela build --prepare                      # options, generated modules and steps, no executable
vela build -p @acme/server                # a package of the workspace, from anywhere in it
```

`velac` is short for `vela build`. `vela build app.ts` makes an executable of a file and reads no build file
([sea.md](sea.md)); a `build` script of `package.json` runs with `vela run build`.

## The file

Parts that depend on nothing can be beside `options`; `build` gives those that depend on the options, on
`mode` (`dev`, or `release` with `--release`) or on `target` (`os` and `arch`, as `process` has them).

| Field | |
|---|---|
| `options` | each by its default: a boolean, a number, a text, or a list of the texts it can be, the default first |
| `steps` | by name: `run`, `inputs`, `outputs`, `env`, `needs` (below) |
| `generate` | by module name, a function (below) |
| `native` | C libraries, by the name the program imports: sources, header, libraries and frameworks ([ffi.md](ffi.md)) |
| `executables` | by name: `main`, `output` (`dist/` and the name), `include`, `conditions`, `nodeOptions`, as the options of `vela build` for a file, and `needs` |
| `library` | with `optimize.runtime` of `none`: `main`, and `output` for C ([bare.md](bare.md)) |
| `optimize.runtime` | `none`: the package's library, and executables with `sources`, `entry`, `target`, `flags` or `link`, have no runtime in them ([bare.md](bare.md)) |
| `optimize.native` | machine code when it is built, as `--native`; in release unless said otherwise. With `'only'`, a program that is not all machine code is not built, and what has none is listed. No program passes yet, as Vela's own library does not. The interpreter is still in the executable: machine code goes back to it when a collection is due, when something throws, in very deep calls, and for operands it has no way for. With `'only'` the executable also runs with `--disallow-code-generation-from-strings`: `eval` and `new Function` throw an `EvalError`, but for [texts that are known](#functions-made-from-written-text) |
| `optimize.level`, `lto`, `strip` | for C: `none`, `speed` or `size` (`speed` in release and `none` otherwise), and two that are on or off |
| `optimize.link` | `separate` (the default), or `whole`: one link of the runtime, the machine code and the C ([aot.md](aot.md)) |

Paths are from the package's folder. The program has the options' values from `#options`, a module that is
written to `.vela/gen/options.ts`; `package.json` maps the name to it. `.vela` ignores itself in git.

The build file runs at each build, in a process of its own. All that is wrong with what it says is told
before anything is built.

## Options are constants in a release

In an executable that `vela build --release` makes, code that an option makes unreachable is not compiled:
the branches of `if`, `?:`, `&&`, `||` and `??` whose test is decided by names imported from `#options`
(under whatever name `package.json` gives the module), written values, `!`, `===` and `!==`. A file or package
that only such a branch loads with `import()` or `require` is not in the executable, and is not warned of if
it is missing. A dependency's options are constants in its own files.

The program behaves as in dev, and errors are at the same lines and columns: the files are in the executable
as they are written, and `toString` of a function shows all of it. Static `import`s stay, also those that only
left out code used, as a module can do things when it is loaded; `sideEffects` of `package.json` is not read.

A name is taken for a variable, and its tests are not decided, in a module that declares the same name again
anywhere or assigns to it, and this can be so when a direct `eval` is given text that names it. So are tests
of `import * as` members, `==`, `switch` and loops, and CommonJS modules are left as they are.

## Functions made from written text

In an executable built with machine code or by `vela build --release`, a function that `new Function`,
`Function` or `globalThis.Function` makes of texts that are known is compiled with the program, in ES
modules and CommonJS files alike:

```ts
const body = 'return a + b';
const add = new Function('a', 'b', body);
```

A text is known when it is written out, or is a `const` that the file declares once, in scope of the call,
or a sum or template of such. It is the function it would be when made while the program runs. A replaced
or shadowed `Function` is called as written. A wrong text throws its `SyntaxError` when the call runs.

It also works in an executable that refuses code made from text because of `native: 'only'`. A program
that is itself given `--disallow-code-generation-from-strings`, as by `nodeOptions`, has nothing compiled
ahead, and throws as it does in Node.

Left to the run: other texts, a text with a backtick, `import()`, a `sourceURL` comment or a `Function`
call of its own, a CommonJS file with `import()`, and a `Function` that is reached another way
(`Function.call`, `Reflect.construct`). A function compiled ahead sees no `let` or `const` of a `vm` script.

## Steps

```ts
steps: {
  css: { run: ['tailwindcss', '-i', 'src/app.css', '-o', 'dist/app.css'], inputs: ['src/**/*.css'], outputs: ['dist/app.css'] },
  sign: { needs: ['server'], run: ['codesign', '-f', '-s', '-', 'dist/server'], outputs: ['dist/server'] },
  start: { needs: ['server'], run: ['dist/server'] },
  data: { outputs: ['data/all.json'], env: ['API_URL'], run: async ({ glob, read, mode, target, options }) => { /* ... */ } },
},
```

`run` is a command as a list, run without a shell, or a function. A command runs in the package's folder
with the `node_modules/.bin` folders from the package upwards first in `PATH`. A step sees `PATH`, `HOME`,
`TMPDIR` and the variables its `env` names, and no others.

**Order.** A step waits for one whose `outputs` match its `inputs`, and an executable for steps whose
`outputs` match its `main` or `include`. `needs` names steps and executables for what files do not show, such
as signing, or a source that a step writes and `main` imports. TypeScript checks the names. Unknown names,
two steps with one output and circles are told before anything runs. Steps run one at a time. The first that
fails stops the build, and one that did not write its `outputs` has failed. A step that waits for another by
its files does so only if the pattern of one matches the other, or names a folder that holds it.

**What runs.** `vela build` builds all executables and runs the steps that have `outputs`, which are parts of
what is built. A step without them is a command, such as `start` above: it runs when it is named, `vela build start`,
or when something that is built has it in its `needs`. Naming steps and executables, which share their names, does
those and what they need. `--prepare` leaves out the executables and the steps that need one.

**Skipping.** A step is skipped, and says so, when its key is the same and its outputs are as it left them.
The key is the content of its `inputs`, its command, the values of its `env`, the keys of the steps it needs
and Vela's version. A function's key also has the build file and the files it imports, the options, `mode` and
`target`; what it read with `read` and `glob` has to be the same too (`node:fs` is not seen). A step
without `outputs` is never skipped. What is kept is in `.vela/cache`.

**Code made from text.** An executable built with `optimize.native: 'only'` refuses `eval` and `new Function`, but
for [texts that are known](#functions-made-from-written-text), and the build names the places it finds. A step can write that code to a module instead, which the program imports and
which is compiled as the rest:

```ts
steps: {
  check: {
    inputs: ['schema.json'],
    outputs: ['src/check.ts'],
    run: async ({ read }) => {
      const tests = JSON.parse(await read('schema.json')).fields.map((name: string) => `typeof value.${name} === 'string'`);
      writeFileSync('src/check.ts', `export const check = (value: any): boolean => ${tests.join(' && ')};\n`);
    },
  },
},
executables: { app: { main: 'src/main.ts', needs: ['check'] } },
```

A package that makes code for speed often has a way to write it out, as ajv's standalone validators.

## Generated modules

```ts
generate: { '#routes': async ({ glob }) => ({ routes: await glob('src/routes/*.ts') }) },
```

The object a function returns is written to `.vela/gen/routes.ts`, one export for each field, the values as
JSON; a value that is not JSON is an error. `package.json` maps the name: `"#routes": "./.vela/gen/routes.ts"`.
A module that is as it was is not written again. The functions run at every build. What one reads cannot be
known before, so they run after all those steps that need no executable, and before the first executable; a step
whose `inputs` match a generated module has them run before it. A build of one executable runs only the steps
it needs: one whose output only `generate` reads is named in the executable's `needs`.

## In an editor

`vela build` and `vela build --prepare` write the declarations of `vela:build`, `vela:ffi` and `vela:sea` to
`.vela/types/vela.d.ts`, cut from Vela's own sources, before the first step runs. A `tsconfig.json` needs the folder among what it has:

```json
{ "include": [".vela/types", "build.ts", "src"] }
```

(or `"files": [".vela/types/vela.d.ts"]`). In a new clone the file is not there yet: run
`vela build --prepare` once. Nothing is written while `vela build` finds the build file wrong; it says what is
wrong itself.

## A build file over several files

`extends: ['./native/build.ts', './web/build.ts']` makes those files parts of this one; each is a
`defineBuild` and can extend others. Paths in a file, and those its functions give `glob` and `read`, are from
its own folder. Commands run in the package's folder, and what a command's words name is from there, as
are the `flags` of `native`. On the same name (an option, a step, a field of `optimize`, ...) the extending
file wins, and the same name in two extended files is an error.

## Dependencies and workspaces

A build does the builds of the packages in `dependencies` first, each once, in the order they depend on one
another; `devDependencies` are not built. A dependency that is a package of the workspace has to be
installed. Of a dependency only what others can use is made: its options,
generated modules and C libraries, and the steps these need. A dependency that generates a module has all
its steps with `outputs` run that need no executable, as what a module reads cannot be known. A circle is an error.

A dependency from outside the workspace, with a build file, runs only if the root's `package.json` allows
it by name: `"vela": { "trustedDependencies": ["some-gpu"] }`. What is trusted is the folder that Node finds for that
name from the workspace's root or one of its packages, not what a package calls itself, nor a copy that only
another dependency finds.

`needs: ['@acme/gpu#shaders']` waits for a step of a direct dependency, which runs then. The steps of other
packages cannot be named.

The root of a workspace is the nearest folder, this one or above, whose `package.json` has `workspaces` or
is beside a `pnpm-workspace.yaml`. `vela build` there builds all its packages that have a build file, and
the root's if that is a `defineBuild`. `-p name` (`--package`, repeatable) picks packages from anywhere in
it. With several, a name or `--set` need only be of one of them. When more than one package is
built, dependencies included, all their build files are first evaluated in one process and planned, and what
is wrong in any is told before anything runs; each is evaluated again when it is built. `--set` is for the packages that
are asked for, and not for their dependencies.

The root's build file can say options and `optimize` for all packages:

```ts
export default defineWorkspace({ options: { channel: 'beta' }, defaults: { level: 'size' } });
// or, when the root is a package too:
export const workspace = defineWorkspace({ /* ... */ });
```

An option of the workspace wins over a package's own default and must be of its type; `--set` wins over
both. A package's `optimize` is over `defaults`, field by field.

A package inside a package builds by itself: the outer one's `**` patterns, and folders in `inputs`, stop
at a folder whose `package.json` has a `name` or a build file. A step that runs `vela build` on a package that
is being built is an error.

One `vela build` at a time works in a workspace, or in a package that is in none: another one waits, and says
so.

## Vela as a static library

`cargo build --release -p vela-runtime` makes `libvela_runtime.a`: all of Vela, with a C `main`. A system linker
makes a `vela` of it, with other objects and libraries beside it:

```sh
cc -o my-vela my.o libvela_runtime.a -liconv -Wl,-export_dynamic -Wl,-dead_strip   # macOS
vela build app.ts -o app --runtime ./my-vela
```

`optimize.link: 'whole'` and `vela build --link-whole` make this link ([aot.md](aot.md)). The line has been run on
macOS on Apple silicon, not on Linux. The
library is 211 MB and the executable 131 MB, 118 MB after `strip -x` (2027-01-01).
