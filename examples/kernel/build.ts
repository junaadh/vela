import { defineBuild } from 'vela:build';

export default defineBuild({
  optimize: { runtime: 'none' },
  executables: {
    kernel: {
      main: 'src/kernel.ts',
      output: 'dist/kernel.elf',
      // Where the processor starts, and where it jumps into TypeScript.
      sources: ['boot/*.S'],
      entry: '_start',
      target: 'aarch64-none-elf',
      link: { script: 'boot/kernel.ld' },
      // A kernel keeps its hands off the registers for fractions.
      flags: ['-mgeneral-regs-only'],
    },
  },
  steps: {
    // `vela build --step run`
    run: {
      needs: ['kernel'],
      run: ['qemu-system-aarch64', '-M', 'virt', '-cpu', 'cortex-a57', '-nographic', '-kernel', 'dist/kernel.elf'],
    },
  },
});
