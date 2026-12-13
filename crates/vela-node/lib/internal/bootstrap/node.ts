// What Node's lib/internal/bootstrap/node.js (and realm.js) does before a program runs,
// as far as the ported modules need it: `process` gets its platform, processor, working
// directory and environment from the host, and error stacks are Node's. Vela's own code, not a port: Node's file sets up far more,
// and the rest comes as the modules that need it are ported.

// Formats the messages of Node's errors (see lazyInternalUtilInspect in internal/errors).
import 'node:internal/util/inspect';
import { prepareStackTraceCallback } from 'node:internal/errors';
import { arch, cwd, environment, platform } from 'vela:node/process';

const {
  ObjectDefineProperty,
} = primordials;

function defineValue(name: string, value: unknown): void {
  ObjectDefineProperty(process, name, {
    __proto__: null,
    value,
    writable: true,
    enumerable: true,
    configurable: true,
  });
}

defineValue('platform', platform());
defineValue('arch', arch());
defineValue('cwd', function cwd_(): string {
  return cwd();
});
ObjectDefineProperty(process.cwd, 'name', { __proto__: null, value: 'wrappedCwd' });

// `process.env`: the variables as they were when the program started.
const pairs = environment();
const env: Record<string, string | undefined> = process.env;
for (let i = 0; i < pairs.length; i += 2) {
  env[pairs[i]] = pairs[i + 1];
}

// Node's internal/bootstrap/realm.js: error stacks as Node writes them
// (`TypeError [ERR_X]: ...` for its own errors, `Error.prepareStackTrace` honoured).
const { setPrepareStackTraceCallback } = internalBinding('errors');
setPrepareStackTraceCallback(prepareStackTraceCallback);
