// The first instructions: a stack, memory that is 0, and then TypeScript.
.section .text.boot
.global _start
_start:
  adrp x0, stack_top
  add  x0, x0, :lo12:stack_top
  mov  sp, x0

  adrp x0, bss_start
  add  x0, x0, :lo12:bss_start
  adrp x1, bss_end
  add  x1, x1, :lo12:bss_end
1:
  cmp  x0, x1
  b.hs 2f
  str  xzr, [x0], #8
  b    1b
2:
  adrp x0, pages           // pages: Uint32Array, and its length
  add  x0, x0, :lo12:pages
  mov  x1, #256
  bl   kmain

  ldr  w0, =0x84000008     // PSCI: the machine is switched off
  hvc  #0
3:
  wfe
  b    3b

.section .bss
.balign 16
pages:
  .skip 1024
  .skip 16384
stack_top:
