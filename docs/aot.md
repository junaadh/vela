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

## A plain run

`vela file.ts` has all three since 2027-01-02. A function is interpreted first, compiled once it is hot, and the code is kept
for the next run of the same program, which then has it at the first call. So a program is fast from the start on its
second run, and nothing is built for that.

- The file is beside the program's bytecode, in Vela's cache folder, and ends in `.machine` (`vela-jit/src/again.rs`).
- Code is found by what it was made of (`Region::key`), as in an executable. Of a program that changed, the functions
  that did not change still have theirs, and nothing has to be thrown away.
- It is for one build of Vela and one kind of processor, as it uses all that this one can do. Its content is hashed. It is
  read only from a folder that nobody else can write to, as it is run as it is.
- What the second compiler makes is not kept: it takes for granted what was seen in one run.
- The thread that compiles also writes the file: at the end of a run, where a program waits for that 50 ms at most, and
  every 10 s or more in one that goes on. A program of which little is new writes nothing.
- `VELA_JIT` set to anything, `--jitless`, `--permission`, `NODE_COMPILE_CACHE` and `VELA_CODE_CACHE=0` do without.

Measured on Apple silicon on 2027-01-02, the same work again and again in one process; ms for the first round and
the last:

| | First run | Second run | Without the JIT | Node |
| --- | --- | --- | --- | --- |
| parse 400 KB with TypeScript | 108, 51 | 75, 58 | 119, 98 | 44, 14 |
| parse 240 KB with acorn | 64, 33 | 49, 36 | 67, 56 | 19, 6 |

It is 1.3 MB for the first, where all functions of TypeScript are 69 MB and take 15 s. Code that is hot is as fast as
before, which is still far from Node.

What makes the three work together in a first run, where most of what code calls has none yet:

- **Entries rest** (`Functions::rest`). The way into code and back costs as much as tens of instructions, and code leaves
  at each call of a function that has none: parsing with TypeScript went in 660,000 times in the first round, for three
  steps each. An entry that took fewer than 8 steps each of 8 times is the interpreter's for 2^18 steps, and twice as
  long each time after up to 2^22, and what it left for is compiled. Calls from code to code are as before. It goes in 13,000 to
  60,000 times now.
- **Up to three threads compile**, where the machine has six processors or more: another one starts when four functions
  wait for each there is, and a function goes to the one with the fewest steps to compile, as some take 40 ms. It is no
  more processor time than with one. The first round took 185 ms before these two, and the second 63 and now 55.
- The first round of Prettier takes 266 ms with the JIT and 257 without (median of 13 on a quiet machine, the second
  169 and 231), but 348 and 280 while other programs were busy: the threads that compile take the four fast processors from
  the one that runs the program.

## Not there yet

- Functions have no names to give: `Program::regions` does not say which function a region is.
- Linking the whole program has run on macOS only. The Linux line is written and not tried.
- A native module's `strip` does not apply to a whole link.
