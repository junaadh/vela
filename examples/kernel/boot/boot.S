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
  bl   kmain

  ldr  w0, =0x84000008     // PSCI: the machine is switched off
  hvc  #0
3:
  wfe
  b    3b

// What TypeScript asks of the processor: `declare function` there, and these here.
.section .text
.global listen              // listen(): interrupts come from now on
listen:
  adrp x0, vectors
  add  x0, x0, :lo12:vectors
  msr  vbar_el1, x0
  isb
  msr  daifclr, #2
  ret

.global wait                // wait(): sleeps until there is an interrupt
wait:
  wfi
  ret

.global frequency           // frequency(): how often the clock ticks in a second
frequency:
  mrs  x0, cntfrq_el0
  ret

.global alarm               // alarm(ticks): an interrupt after so many ticks of the clock
alarm:
  mov  w0, w0
  msr  cntp_tval_el0, x0
  mov  x0, #1
  msr  cntp_ctl_el0, x0
  isb
  ret

// An interrupt: all that TypeScript may use is kept, and it goes on as if nothing was.
handle:
  sub  sp, sp, #176
  stp  x0, x1, [sp, #0]
  stp  x2, x3, [sp, #16]
  stp  x4, x5, [sp, #32]
  stp  x6, x7, [sp, #48]
  stp  x8, x9, [sp, #64]
  stp  x10, x11, [sp, #80]
  stp  x12, x13, [sp, #96]
  stp  x14, x15, [sp, #112]
  stp  x16, x17, [sp, #128]
  stp  x18, x30, [sp, #144]
  bl   interrupt
  ldp  x0, x1, [sp, #0]
  ldp  x2, x3, [sp, #16]
  ldp  x4, x5, [sp, #32]
  ldp  x6, x7, [sp, #48]
  ldp  x8, x9, [sp, #64]
  ldp  x10, x11, [sp, #80]
  ldp  x12, x13, [sp, #96]
  ldp  x14, x15, [sp, #112]
  ldp  x16, x17, [sp, #128]
  ldp  x18, x30, [sp, #144]
  add  sp, sp, #176
  eret

// Where the processor goes: 16 places of 128 bytes. All but an interrupt is a mistake, and stops here.
.balign 2048
vectors:
.rept 5
  b    .
  .balign 128
.endr
  b    handle
  .balign 128
.rept 10
  b    .
  .balign 128
.endr

.section .bss
.balign 16
  .skip 16384
stack_top:
