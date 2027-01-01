# A program with C in it

Readings of temperature, summed up by a small C library, in one executable.

```sh
vela build                          # makes dist/report
./dist/report
vela build --set unit=fahrenheit    # the same, in Fahrenheit
```

To run the program without making an executable, and for your editor to know its imports:

```sh
vela build --prepare
vela src/main.ts
```

A C compiler is needed (`cc`, or `$CC`).

| File | |
|---|---|
| `build.ts` | what is built: the option, the generated module, the C library, the executable |
| `package.json` | the names the program imports: `#options`, `#readings`, `#weather` |
| `native/weather.h`, `.c` | the C |
| `native/weather.d.ts` | its functions in TypeScript ([C functions](../../docs/ffi.md)) |
| `data/readings.json` | what `#readings` is made of |

More on build files in [docs/build.md](../../docs/build.md).
