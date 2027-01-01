# A kernel in TypeScript, on two machines

Assembly sets up a stack and jumps into TypeScript, which writes to the serial port, hands out pages of memory, sleeps
until the clock wakes it, and is done. There is no runtime in it: see [docs/bare.md](../../docs/bare.md).

```sh
vela build arm x86            # dist/arm.elf for 64-bit ARM, dist/x86.elf for a 64-bit PC
vela build --step run-arm     # and starts it in QEMU
vela build --step run-x86
```

It needs a C compiler that can make code for other machines (clang), LLVM's linker (`ld.lld`, or the one that Rust
brings along), and QEMU to run it.

What differs between the two is in one file of TypeScript and one of assembly for each. The rest imports `#machine`,
and `imports` in `package.json` says which file that is: `src/x86.ts` with the condition `x86`, which `build.ts` gives
that executable, and `src/arm.ts` otherwise.

| | |
|---|---|
| `boot/arm.S`, `boot/x86.S` | the first instructions, up to the call of `kmain`; interrupts; and what only assembly can say |
| `boot/arm.ld`, `boot/x86.ld` | where in memory it is |
| `src/arm.ts`, `src/x86.ts` | the serial port, the clock and its interrupt: registers at addresses, or a PC's ports |
| `src/clock.ts` | time, and sleeping |
| `src/print.ts` | text and numbers |
| `src/pages.ts` | which page of memory is whose: a table of objects, which are structures of C |
| `src/kernel.ts` | `kmain` |

It has run in QEMU, and not on real hardware.
