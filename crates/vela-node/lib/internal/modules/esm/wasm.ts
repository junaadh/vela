// Ported from Node.js v26.12.1, lib/internal/modules/esm/translators.js (MIT: see
// crates/vela-node/LICENSE): its `wasm` translator. The compiler makes a module of the names a
// file imports and exports, whose text calls these.

import { readFileSync } from 'node:fs';
import { codes } from 'node:internal/errors';
import { getOptionValue } from 'node:internal/options';
import { emitExperimentalWarning } from 'node:internal/util';
import { Global, Instance, LinkError, Module } from 'node:internal/wasm';

const { ArrayPrototypePush, ObjectAssign, ObjectCreate, SafeMap, SafeWeakMap, StringPrototypeStartsWith } = primordials;

type Namespace = Record<string, unknown>;

const compiled = new SafeMap<string, Module>();
/** The exports of the instance behind a module's namespace, its globals not read. */
const instances = new SafeWeakMap<object, Namespace>();

const isReserved = (name: string): boolean =>
  StringPrototypeStartsWith(name, 'wasm:') || StringPrototypeStartsWith(name, 'wasm-js:');

/** The module of the file at `path`, known as `url`: one, whichever way it is imported. */
export function sourceOf(url: string, path: string): Module {
  const known = compiled.get(url);
  if (known !== undefined) { return known; }
  if (getOptionValue('--jitless')) { throw new codes.ERR_WEBASSEMBLY_NOT_SUPPORTED('WebAssembly module imports'); }
  let module: Module;
  try {
    module = new Module(readFileSync(path), {
      builtins: ['js-string'],
      importedStringConstants: 'wasm:js/string-constants',
    });
  } catch (error) {
    const failed = error as Error;
    failed.message = `${path}: ${failed.message}`;
    throw failed;
  }
  const imports = Module.imports(module);
  for (let i = 0; i < imports.length; i++) {
    const { module: from, name } = imports[i];
    if (isReserved(from)) { throw new LinkError(`Invalid Wasm import "${from}" in ${url}`); }
    if (isReserved(name)) { throw new LinkError(`Invalid Wasm import name "${name}" in ${url}`); }
  }
  const exports = Module.exports(module);
  for (let i = 0; i < exports.length; i++) {
    const { name } = exports[i];
    if (isReserved(name)) { throw new LinkError(`Invalid Wasm export name "${name}" in ${url}`); }
  }
  compiled.set(url, module);
  return module;
}

/** Runs the file: the values of its exports, in their order. `self`: its own namespace, when it
 * exports globals. */
export function instantiate(url: string, path: string, imported: [name: string, namespace: Namespace][], self: object | undefined): unknown[] {
  const module = sourceOf(url, path);
  emitExperimentalWarning('Importing WebAssembly module instances');
  const wanted = Module.imports(module);
  const imports: Record<string, Namespace> = ObjectCreate(null);
  for (let i = 0; i < imported.length; i++) {
    const { 0: name, 1: namespace } = imported[i];
    const instance = instances.get(namespace);
    if (instance === undefined) {
      imports[name] = namespace;
      continue;
    }
    // Of another such file: its globals themselves, not their values.
    const wrapped: Namespace = ObjectAssign({ __proto__: null }, namespace);
    for (let j = 0; j < wanted.length; j++) {
      const { module: from, name: member, kind } = wanted[j];
      if (kind === 'global' && from === name && instance[member] !== undefined) { wrapped[member] = instance[member]; }
    }
    imports[name] = wrapped;
  }
  const exports = new Instance(module, imports).exports as Namespace;
  if (self !== undefined) { instances.set(self, exports); }
  const described = Module.exports(module);
  const values: unknown[] = [];
  for (let i = 0; i < described.length; i++) {
    const { name, kind } = described[i];
    let value = exports[name];
    if (kind === 'global') {
      try {
        ({ value } = value as Global);
      } catch {
        // A `v128` has no value in JavaScript.
        value = undefined;
      }
    }
    ArrayPrototypePush(values, value);
  }
  return values;
}
