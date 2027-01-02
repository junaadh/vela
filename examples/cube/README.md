# A cube in the terminal, in TypeScript and nothing else

A cube that turns, with a light on it: triangles with a pattern, drawn dot by dot, and what is nearer hides what is
behind. It is one small program of machine code, with no runtime in it: see [docs/bare.md](../../docs/bare.md).

```sh
vela build         # dist/cube
vela build run     # builds it and starts it
```

It needs a C compiler, and a terminal of 80 by 25 with 24-bit color.

| | |
|---|---|
| `src/screen.ts` | the picture, and how a triangle is drawn on it |
| `src/cube.ts` | the cube: its corners and faces, turning them, and the light |
| `src/main.ts` | `main`, and the picture as text for the terminal, by the system's `write` |

There is no file of C: `main` is where the program starts, and `declare function write` is all it takes to call what the
system has.
