ENTRY(_start)
SECTIONS {
  . = 0x40080000;
  .text : { KEEP(*(.text.boot)) *(.text*) }
  .rodata : { *(.rodata*) }
  .data : { *(.data*) }
  . = ALIGN(16);
  bss_start = .;
  .bss : { *(.bss*) *(COMMON) }
  . = ALIGN(16);
  bss_end = .;
}
