// Ported from Node.js v26.12.1, lib/internal/util/inspector.js (MIT: see crates/vela-node/LICENSE).
// Vela has no inspector (`process.features.inspector` is false), so a command falls through
// to `onError`, which is Node's path when the inspector is unavailable.

import { validatePort } from 'node:internal/validators';

const {
  ArrayPrototypeSome,
  RegExpPrototypeExec,
  SafeWeakMap,
} = primordials;

const kMinPort = 1024;
const kMaxPort = 65535;
/** Vela: what `process.debugPort` is in Node unless an option says otherwise. */
const kDebugPort = 9229;
const kInspectArgRegex = /--inspect(?:-brk|-port)?|--debug-port/;

const _isUsingInspector = new SafeWeakMap<string[], boolean>();
export function isUsingInspector(execArgv: string[] = process.execArgv): boolean {
  if (!_isUsingInspector.has(execArgv)) {
    _isUsingInspector.set(execArgv,
                          ArrayPrototypeSome(execArgv, (arg) => RegExpPrototypeExec(kInspectArgRegex, arg) !== null) ||
      RegExpPrototypeExec(kInspectArgRegex, `${process.env.NODE_OPTIONS}`) !== null);
  }
  return _isUsingInspector.get(execArgv)!;
}

let debugPortOffset = 1;
export function getInspectPort(inspectPort?: number | (() => number)): number {
  if (typeof inspectPort === 'function') {
    inspectPort = inspectPort();
  } else if (inspectPort == null) {
    inspectPort = kDebugPort + debugPortOffset;
    if (inspectPort > kMaxPort)
      inspectPort = inspectPort - kMaxPort + kMinPort - 1;
    debugPortOffset++;
  }
  validatePort(inspectPort);

  return inspectPort;
}

export function sendInspectorCommand<T>(
  _cb: (session: never) => T,
  onError: () => T,
): T {
  return onError();
}
