// What Node's lib/internal/bootstrap/node.js does before a program runs, as far as the
// ported modules need it: `process` gets its platform, processor, working directory and
// environment from the host. Vela's own code, not a port: Node's file sets up far more,
// and the rest comes as the modules that need it are ported.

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
