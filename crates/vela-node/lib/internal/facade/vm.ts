// What an ES module may import from `node:vm` by name beyond its own exports, with
// `--experimental-vm-modules` (see `builtin_facade` in vela-front).
import builtin from 'node:vm';
import type { Module as VmModule, SourceTextModule as VmSourceTextModule, SyntheticModule as VmSyntheticModule } from 'node:internal/vm/module';

export * from 'node:vm';
export { default } from 'node:vm';
export const { Module, SourceTextModule, SyntheticModule } = builtin as typeof builtin & {
  Module: typeof VmModule; SourceTextModule: typeof VmSourceTextModule; SyntheticModule: typeof VmSyntheticModule;
};
