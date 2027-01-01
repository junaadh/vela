# A kernel in TypeScript

Assembly sets up a stack and jumps into TypeScript, which writes to the serial port, hands out pages of memory, sleeps
until the clock wakes it, and is done. There is no
runtime in it: see [docs/bare.md](../../docs/bare.md).

```sh
vela build                # dist/kernel.elf, for 64-bit ARM
vela build --step run     # and starts it in QEMU
```

It needs a C compiler that can make code for other machines (clang), LLVM's linker (`ld.lld`, or the one that Rust
brings along), and QEMU to run it.

| | |
|---|---|
| `boot/boot.S` | the first instructions, up to `bl kmain`; interrupts; and what only assembly can say |
| `boot/kernel.ld` | where in memory it is |
| `src/uart.ts` | the serial port: hardware registers by their addresses |
| `src/clock.ts` | the clock and its interrupt |
| `src/pages.ts` | which page of memory is whose: a table of objects, which are structures of C |
| `src/kernel.ts` | `kmain` |
