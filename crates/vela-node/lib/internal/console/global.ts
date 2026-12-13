// Ported from Node.js v26.12.1, lib/internal/console/global.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`.

// See https://console.spec.whatwg.org/#console-namespace
// > For historical web-compatibility reasons, the namespace object
// > for console must have as its [[Prototype]] an empty object,
// > created as if by ObjectCreate(%ObjectPrototype%),
// > instead of %ObjectPrototype%.

// Since in Node.js, the Console constructor has been exposed through
// require('console'), we need to keep the Console constructor but
// we cannot actually use `new Console` to construct the global console.
// Therefore, the console.Console.prototype is not
// in the global console prototype chain anymore.

const {
  FunctionPrototypeBind,
  ObjectCreate,
  ReflectDefineProperty,
  ReflectGetOwnPropertyDescriptor,
  ReflectOwnKeys,
} = primordials;

import {
  Console,
  kBindProperties,
  type Console as ConsoleInstance,
  type ConsoleConstructor,
} from 'node:internal/console/constructor';

/** The global `console`: a console namespace, which also carries the Console class. */
export interface GlobalConsole extends ConsoleInstance {
  Console: ConsoleConstructor;
}

// Vela: Node writes `{ __proto__: {} }`; ObjectCreate makes the same object, typed as what
// the loop below and kBindProperties make of it.
const globalConsole: GlobalConsole = ObjectCreate({});

// Since Console is not on the prototype chain of the global console,
// the symbol properties on Console.prototype have to be looked up from
// the global console itself. In addition, we need to make the global
// console a namespace by binding the console methods directly onto
// the global console with the receiver fixed.
for (const prop of ReflectOwnKeys(Console.prototype)) {
  if (prop === 'constructor') { continue; }
  const desc = ReflectGetOwnPropertyDescriptor(Console.prototype, prop);
  // Vela: never so, as `prop` is one of its own keys; TypeScript needs to be told.
  if (desc === undefined) { continue; }
  if (typeof desc.value === 'function') { // fix the receiver
    const name = desc.value.name;
    desc.value = FunctionPrototypeBind(desc.value, globalConsole);
    ReflectDefineProperty(desc.value, 'name', { __proto__: null, value: name });
  }
  ReflectDefineProperty(globalConsole, prop, desc);
}

globalConsole[kBindProperties](true, 'auto');

// This is a legacy feature - the Console constructor is exposed on
// the global console instance.
globalConsole.Console = Console;

// Vela: Node's `module.exports` is this object: the default and `"module.exports"` export.
export default globalConsole;
export { globalConsole as 'module.exports' };
