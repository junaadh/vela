ENTRY(_start)
SECTIONS {
  . = 0x100000;
  .note : { KEEP(*(.note.boot)) }
  .text : { KEEP(*(.text.boot)) *(.text*) }
  .rodata : { *(.rodata*) }
  .data : { *(.data*) }
  . = ALIGN(4096);
  bss_start = .;
  .bss : { *(.bss*) *(COMMON) }
  . = ALIGN(16);
  bss_end = .;
}
