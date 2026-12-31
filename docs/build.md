# Build files

What a package builds, in TypeScript. Added 2027-01-01. The file is named in `package.json`; Vela does not
guess, as many packages have a `build.ts` of another kind.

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
```

`velac` is short for `vela build`. `vela build app.ts` makes an executable of a file and reads no build file
([sea.md](sea.md)); a `build` script of `package.json` runs with `vela run build`.

## The file

Parts that depend on nothing can be beside `options`; `build` gives those that depend on the options, on
`mode` (`dev`, or `release` with `--release`) or on `target` (`os` and `arch`, as `process` has them).

| Field | |
|---|---|
| `options` | each by its default: a boolean, a number, a text, or a list of the texts it can be, the default first |
| `executables` | by name: `main`, `output` (`dist/` and the name), `include`, `conditions`, `nodeOptions`, as the options of `vela build` for a file |
| `optimize.native` | machine code when it is built, as `--native`; in release unless said otherwise |

Paths are from the package's folder. The program has the options' values from `#options`, a module that is
written to `.vela/gen/options.ts`; `package.json` maps the name to it. `.vela` ignores itself in git.

The build file runs at each build, in a process of its own. All that is wrong with what it says is told
before anything is built.

## Not there yet

Steps, generated modules, C libraries and frameworks, and workspaces. A field for one of these is refused.

## Vela as a static library

`cargo build --release -p vela-runtime` makes `libvela_runtime.a`: all of Vela, with a C `main`. A system linker
makes a `vela` of it, with other objects and libraries beside it:

```sh
cc -o my-vela my.o libvela_runtime.a -liconv -Wl,-export_dynamic -Wl,-dead_strip   # macOS
vela build app.ts -o app --runtime ./my-vela
```

This is what linking whole programs will use. It has been run on macOS on Apple silicon, not on Linux. The
library is 211 MB and the executable 131 MB, 118 MB after `strip -x` (2027-01-01).
