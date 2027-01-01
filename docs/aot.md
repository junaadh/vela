# Ahead of time

## Object files

`vela-object` puts compiled functions into an object file, Mach-O or ELF, which the system linker takes.
`vela build` does not use it yet.

### What is in it

| Where | What |
| --- | --- |
| `__TEXT,__text` / `.text` | `vela_stubs`, then each function as `vela_fn_<name>_<hash of its key>`, all at 16-byte multiples |
| `__DATA,__const` / `.data.rel.ro` | `vela_native_table`, the one symbol others see |

- The code is the bytes `Codegen` gives, unchanged. It names no address, so it needs no relocations.
- Two regions with the same key are the same code, so there is one of them.
- The table has a magic, a version, the stamp of the archive, the address of the stubs, and for each function
  its key and the address and size of its code. The layout is in `vela-sys/src/native_table.rs`, which also
  reads it.

### Addresses

The table's addresses are full 64-bit ones, which the linker fills in and the loader moves to where the program
is (address space randomisation). On macOS the linker puts the table in `__DATA_CONST`, which is read-only once
that is done; ELF does the same with `.data.rel.ro`.

Offsets relative to the table would need no work at load. But Mach-O writes them as pairs of relocations,
while a plain address is one relocation of one kind for every target. It costs 8 bytes and one rebase a
function, which is little beside the keys.

### The keys

A key is the region written out, about 2.8 KB a function for 300 small ones, and they are most of the table.
A hash of it would do for finding code, if two regions with one hash were ruled out when the object is made.

### Not there yet

- Functions have no names to give: `Program::regions` does not say which function a region is.
- The runtime does not look in the table. It needs a `Compiler` that does, as the one in
  `vela-object/tests/link.rs`, which runs a program from a linked library.
