// Ported from Node.js v26.12.1, lib/internal/vm/module.js (MIT: see crates/vela-node/LICENSE):
// `importModuleDynamicallyWrap`. `vm.SourceTextModule` and `vm.SyntheticModule` are not there yet.

import assert from 'node:internal/assert';
import { codes } from 'node:internal/errors';
import { isModuleNamespaceObject } from 'node:internal/util/types';
import type { ImportModuleDynamicallyCallback } from 'node:internal/modules/esm/utils';
import type { ImportModuleDynamically } from 'node:internal/vm';

const { ReflectApply } = primordials;

const { ERR_VM_MODULE_NOT_MODULE } = codes;

// Node's module_wrap binding has these.
const kSourcePhase = 1;
const kEvaluationPhase = 2;

const PHASE_MAP: { __proto__: null; [phase: number]: string } = {
  __proto__: null,
  [kSourcePhase]: 'source',
  [kEvaluationPhase]: 'evaluation',
};

function phaseEnumToPhaseName(phase: number): string {
  const phaseName = PHASE_MAP[phase];
  assert(phaseName !== undefined, `Invalid phase value: ${phase}`);
  return phaseName;
}

export function importModuleDynamicallyWrap(
  importModuleDynamically: Exclude<ImportModuleDynamically, symbol>,
): ImportModuleDynamicallyCallback {
  const importModuleDynamicallyWrapper: ImportModuleDynamicallyCallback = async (specifier, referrer, attributes, phase) => {
    const phaseName = phaseEnumToPhaseName(phase);
    const m = await ReflectApply(importModuleDynamically, undefined, [specifier, referrer, attributes, phaseName]);
    if (isModuleNamespaceObject(m)) {
      if (phase === kSourcePhase) throw new ERR_VM_MODULE_NOT_MODULE();
      return m;
    }
    throw new ERR_VM_MODULE_NOT_MODULE();
  };
  return importModuleDynamicallyWrapper;
}
