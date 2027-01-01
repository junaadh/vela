import { defineBuild } from 'vela:build';

// A kernel keeps its hands off the registers for fractions.
const whole = '-mgeneral-regs-only';

export default defineBuild({
  optimize: { runtime: 'none' },
  // The same TypeScript for two machines. `imports` in package.json says what `#machine` is for each.
  executables: {
    arm: {
      main: 'src/kernel.ts',
      output: 'dist/arm.elf',
      // Where the processor starts, and where it jumps into TypeScript.
      sources: ['boot/arm.S'],
      entry: '_start',
      target: 'aarch64-none-elf',
      link: { script: 'boot/arm.ld' },
      // Before memory is mapped, this processor reads only whole words where they begin.
      flags: [whole, '-mstrict-align'],
    },
    x86: {
      main: 'src/kernel.ts',
      output: 'dist/x86.elf',
      conditions: ['x86'],
      sources: ['boot/x86.S'],
      entry: '_start',
      target: 'x86_64-none-elf',
      link: { script: 'boot/x86.ld' },
      // An interrupt writes below the stack, where C would keep things otherwise.
      flags: [whole, '-mno-red-zone'],
    },
  },
  steps: {
    // `vela build run-arm`
    'run-arm': {
      needs: ['arm'],
      run: ['qemu-system-aarch64', '-M', 'virt', '-cpu', 'cortex-a57', '-nographic', '-kernel', 'dist/arm.elf'],
    },
    'run-x86': {
      needs: ['x86'],
      run: ['qemu-system-x86_64', '-nographic', '-no-reboot', '-kernel', 'dist/x86.elf'],
    },
  },
});
