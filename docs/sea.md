# Single executable applications

One file that is a program and the `vela` that runs it. Added 2026-12-26.

```sh
vela build app.ts -o app      # the program with every file it loads
./app one two
```

## `vela build`

It was `vela compile` until 2027-01-01, which still works.

It follows the program from its main file and takes every file that is loaded, with what says how:
`package.json`, `tsconfig.json`, declaration files and links. It finds

- `import`, `export … from`, `import()` and `require` of a literal, and `import.meta.resolve`;
- `import(\`./lang/${name}.ts\`)` and `require(\`./commands/${name}.js\`)`: every file that matches;
- `new URL('./x', import.meta.url)`, so workers too;
- `path.join(__dirname, 'x')`, `__dirname + '/x'` and the same with `import.meta.dirname`. A folder is
  taken with all in it.

| Option | |
|---|---|
| `-o`, `--output FILE` | the executable; the main file's name without its extension |
| `--include PATH` | a file or folder that is found by a computed name |
| `--node-options OPTIONS` | options it always runs with. It does not read `NODE_OPTIONS` |
| `-C`, `--conditions CONDITION` | conditions for packages' `exports` |
| `--native` | make the machine code of its functions, and of its loops over numbers, arrays and objects, now and not when they are hot. The rest runs as it does without this |
| `--native=only` | as `--native`, and refuse to build a program that is not all machine code, with a list of what has none (`vela dump native` prints the same). No program passes yet: Vela's own library does not. The interpreter is still in the executable: machine code goes back to it when a collection is due, when something throws, in very deep calls, and for operands it has no way for. An executable built this way runs with `--disallow-code-generation-from-strings`: `eval` and `new Function` throw an `EvalError`, but for a function of texts that are known, which is compiled with the program ([build.md](build.md#functions-made-from-written-text)) |
| `--runtime VELA` | the `vela` that runs the program, for another system. It has no bytecode then |

An import of what is not there is told of, and fails when the program gets to it, as it does without
`build`.

The files are under `/dev/null/vfs/0`, a path no file of the system can have. The loader, `node:fs` and
workers read them there, where the system mapped the executable. They are read-only, and modules are
not looked for outside. `process.argv[1]` is the main file there.

All code is compiled when the executable is made, so a start compiles nothing. TypeScript's own
compiler (6.2 MB of JavaScript) says its version in 40 ms; without the compiled code in 220 ms; in Node
26.12.1, not as an executable, in 105 ms (Apple silicon, 2026-12-26, median of 9).

`child_process.fork` and `cluster` run a file of the program, or any other: they start the executable
with `VELA_BE_VELA=1`, which makes it `vela` for that process. A `spawn` of `process.execPath` runs the
program again.

Native addons (`.node`) are written to a folder of their own while they are loaded, and removed. A library
an addon loads from beside it is not found.

## `vela:sea`

`node:sea`'s functions, and `root`: the folder of the program's files, or `undefined`. For a compiled
program `getAsset(key)` gives any of its files by its path from there.

## `node:sea` and `--build-sea`

`vela --build-sea sea-config.json` takes Node 26's configuration and makes what Node would, with Node's
messages: `main`, `mainFormat`, `output`, `executable`, `assets`, `execArgv`, `execArgvExtension`,
`disableExperimentalSEAWarning`, `useVfs` and `vfsArchive` (unpacked when it is built, not at each start).
`useCodeCache` checks that the script parses. `useSnapshot` is refused: Vela starts from no snapshot of
a heap. `--experimental-sea-config`, whose blob another tool puts into the executable, is not there.

## How it is kept

On macOS the application is in a segment of its own, `__VELA`, before `__LINKEDIT`, and the executable is
signed again, ad hoc: `codesign --sign` can replace that. Elsewhere it is at the end of the file.
`vela-sys/src/embedded` has the format, the tree of files and the containers;
`vela-front/src/graph.rs` follows a program; `vela/src/cli/sea.rs` and `sea/program.rs` make the executables.
