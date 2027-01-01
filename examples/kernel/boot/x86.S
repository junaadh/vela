// The first instructions: memory that is 0, 64 bits, a stack, and then TypeScript.
.intel_syntax noprefix

// Says where to start, for QEMU and others that start a kernel as Xen does (PVH).
.section .note.boot, "a", @note
  .balign 4
  .long 4, 8, 18
  .asciz "Xen"
  .quad _start

// The processor is in its mode of 32 bits here.
.section .text.boot, "ax"
.code32
.global _start
_start:
  cli
  cld
  mov  edi, offset bss_start
  mov  ecx, offset bss_end
  sub  ecx, edi
  shr  ecx, 2
  xor  eax, eax
  rep  stosd
  mov  esp, offset stack_top

  // 64 bits need a page table: the first GiB, each address where it is, in pages of 2 MiB.
  mov  eax, offset second + 3
  mov  dword ptr [first], eax
  mov  eax, offset third + 3
  mov  dword ptr [second], eax
  mov  eax, 0x83
  xor  ecx, ecx
1:
  mov  dword ptr [third + ecx * 8], eax
  add  eax, 0x200000
  inc  ecx
  cmp  ecx, 512
  jne  1b

  mov  eax, offset first
  mov  cr3, eax
  mov  eax, cr4
  or   eax, 0x20
  mov  cr4, eax
  mov  ecx, 0xc0000080
  rdmsr
  or   eax, 0x100
  wrmsr
  mov  eax, cr0
  or   eax, 0x80000000
  mov  cr0, eax
  lgdt [segments_at]
  mov  eax, offset long
  push 8
  push eax
  retf

.code64
long:
  mov  eax, 16
  mov  ds, eax
  mov  es, eax
  mov  ss, eax
  mov  rsp, offset stack_top
  call kmain

  mov  dx, 0x604           // ACPI of QEMU's machine: it is switched off
  mov  ax, 0x2000
  out  dx, ax
2:
  hlt
  jmp  2b

// What TypeScript asks of the processor: `declare function` there, and these here.
.section .text, "ax"
.global writePort           // writePort(port, value)
writePort:
  mov  edx, edi
  mov  eax, esi
  out  dx, al
  ret

.global readPort            // readPort(port)
readPort:
  mov  edx, edi
  in   al, dx
  movzx eax, al
  ret

.global handler             // handler(): where the processor is to go for an interrupt
handler:
  mov  eax, offset handle
  ret

.global listen              // listen(table): interrupts come from now on. An array is where it is, and its length
listen:
  shl  esi, 2
  dec  esi
  sub  rsp, 16
  mov  word ptr [rsp], si
  mov  qword ptr [rsp + 2], rdi
  lidt [rsp]
  add  rsp, 16
  sti
  ret

.global wait                // wait(): sleeps until there is an interrupt
wait:
  hlt
  ret

// An interrupt: all that TypeScript may use is kept, and it goes on as if nothing was.
handle:
  push rax
  push rcx
  push rdx
  push rsi
  push rdi
  push r8
  push r9
  push r10
  push r11
  cld
  call interrupt
  pop  r11
  pop  r10
  pop  r9
  pop  r8
  pop  rdi
  pop  rsi
  pop  rdx
  pop  rcx
  pop  rax
  iretq

.section .rodata, "a"
.balign 8
segments:
  .quad 0
  .quad 0x00af9a000000ffff  // 8: code of 64 bits
  .quad 0x00cf92000000ffff  // 16: data
segments_at:
  .word segments_at - segments - 1
  .long segments

.section .bss, "aw", @nobits
.balign 4096
first:
  .skip 4096
second:
  .skip 4096
third:
  .skip 4096
  .skip 16384
stack_top:
