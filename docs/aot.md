# Ahead of time

## Object files

`vela-object` puts compiled functions into an object file, Mach-O or ELF, which the system linker takes.
`vela build` uses it when it links the whole program ([below](#a-link-of-the-whole-program)).

### What is in it

| Where | What |
| --- | --- |
| `__TEXT,__text` / `.text` | `vela_stubs`, then each function as `vela_fn_<name>_<hash of its key>`, all at 16-byte multiples |
| `__DATA,__const` / `.data.rel.ro` | `vela_native_table`, the one symbol others see |

- The code is the bytes `Codegen` gives, unchanged. It names no address, so it needs no relocations.
- Two regions with the same key are the same code, so there is one of them.
- The table has a magic, a version, the stamp of the archive, the address of the stubs, and for each function
  the address and size of its code and the 16 bytes it is found by: a hash of its key (`vela_jit::name_of`). The layout is in `vela-sys/src/native_table.rs`, which also
  reads it.

### Addresses

The table's addresses are full 64-bit ones, which the linker fills in and the loader moves to where the program
is (address space randomisation). On macOS the linker puts the table in `__DATA_CONST`, which is read-only once
that is done; ELF does the same with `.data.rel.ro`.

Offsets relative to the table would need no work at load. But Mach-O writes them as pairs of relocations,
while a plain address is one relocation of one kind for every target. It costs 8 bytes and one rebase a
function.

### Running from it

A program looks for `vela_native_table` in its own executable (`dlsym(RTLD_DEFAULT, ...)`; the link exports it).
If the table is for this Vela, processor and system, its functions are used as the archive in the program
would be, and run where the linker put them. Loops and what the functions share are copied as from an
archive.

## A link of the whole program

`optimize: { link: 'whole' }` in a build file, or `--link-whole` for a file, has `cc` link one executable of:

- `libvela_runtime.a`, from beside the running `vela` (`../lib/`, then its folder) or `$VELA_RUNTIME_LIBRARY`;
- the program's machine code as an object, if it has machine code;
- the C objects and link settings of each native module it imports: libraries, frameworks, and on Linux
  the linker script, which then applies to all of the executable.

The program, its files and bytecode are then put into that executable, as into a copy of `vela`. The shared
libraries of the native modules are left out. Each declared C function is asked of the linker by name, so that
it is taken from a static library, and survives the removal of unused code; JavaScript finds it by that name.
A symbol that two native modules define is an error that names both.

`separate`, the default, copies the running `vela`, and keeps machine code and C libraries in the program.

### Measured

macOS on Apple silicon, 2027-01-01, a program of 300 small functions with one C function, on a shared
machine. Times are for a whole `vela build` with the C compiled already, and for 20 starts.

| | `separate` | `whole` |
| --- | --- | --- |
| Executable | 133.0 MB | 135.0 MB |
| After `strip -x` | 122.4 MB | 122.4 MB |
| Build | 0.72 to 0.80 s | 1.04 to 1.23 s, of which `cc` 0.17 to 0.30 s |
| 20 starts | 1.60 to 1.72 s | 0.30 to 0.44 s |

The starts differ because a `separate` program writes its C library to a temporary folder and loads it each
time it starts. Without C the two start alike (a one-line program: 0.27 to 0.44 s and 0.27 to 0.49 s).

## Without the dispatch loop

A program built with `--native=only` is meant to run without the interpreter's dispatch loop: compiled code
calls Rust for what it has no way for, and goes on in compiled code. The loop is still in the executable, and
does what the parts below leave.

### Which programs

- `vela build --native=only` writes this into the application (`Application::only`), beside its options and files.
- At its start `cli.rs` reads that and sets `Jit::Only` with `ahead`. `VELA_JIT` and `--jitless` do not turn it off.
- Workers, and children that `fork` starts, are the same executable, so they run the same way.
- `VELA_JIT=only` runs any program this way with plain `vela`. Functions are then compiled before they first run.

### The driver

`Vm::run_only` in `vela-vm/src/tier/only.rs` enters the code of a function, and looks at why it came back. One
part does what is needed and says where to go on:

| Code came back | Part |
| --- | --- |
| The function has no code yet | `code_here`: `first_run` asks the compiler for it |
| No steps left | `refuel_here`: takes more, and does what the host was asked for |
| A collection is due | `collect_here` |
| A call has no room | `goes_deeper`: makes the room |
| An instruction it has no way for | `one_instruction`: does that one alone |
| An error | `fails_here`: goes on at the `catch`, or ends the run |
| The last frame returned | Nothing: the run is over. The queue of jobs is a function of the library |

A part answers with a `Did`: where the run goes on, an error, the end of the run, or `Not`. For `Not` it has
changed nothing, and the dispatch loop goes on from there, until it comes to a function's code again.

### Where the code is from

- `vela_jit::Ahead` looks in the archive, and copies code to where it can run or uses it where the linker put it.
  It makes nothing. An executable of `--native=only` has this one.
- `vela_jit::Jit` looks there first, and compiles the rest with Cranelift.

A function that is not in the archive is the dispatch loop's in such an executable.

### Seeing what is left

- `VELA_JIT_COUNT=1` prints at the end how often the loop was needed, by reason and instruction, and which
  instructions were done by themselves because no machine code goes on at them.
- `VELA_JIT=only-strict` ends the process with code 70 the first time, and names the instruction and its place.

### What is missing

- Each part that still answers `Not` for something leaves that to the loop; the two settings above name it.
- WebAssembly: the modules among the program's files are compiled when it is built. One made from other bytes is
  compiled while the program runs, and in an executable without a compiler it is a `CompileError`.

### Without a compiler

An executable of `--native=only --link-whole` can be without Cranelift.

- `compile` is a feature of `vela-jit`, `vela` and `vela-runtime`, on by default. Without it there is what finds and
  runs code made ahead of time. It turns on `wasm-compile` of `vela-node`, which is wasmtime's `cranelift`.
- The calls of the C functions of native modules are made when the program is built, and are in its object.
- Make the second runtime library, and put it beside `libvela_runtime.a` as `libvela_runtime_only.a`:
  `cargo build --release -p vela-runtime --no-default-features --target-dir target/only`.
  `--native=only --link-whole` takes it when it is there, and the full one otherwise.

## Not there yet

- Functions have no names to give: `Program::regions` does not say which function a region is.
- Linking the whole program has run on macOS only. The Linux line is written and not tried.
- A native module's `strip` does not apply to a whole link.
