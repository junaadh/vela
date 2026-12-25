// `module.syncBuiltinESMExports`: named imports of built-ins follow `module.exports` when asked.
import fs, { readFile, writeFile as write } from 'node:fs';
import * as ns from 'node:fs';
import module, { createRequire, syncBuiltinESMExports } from 'node:module';
import path, { sep } from 'node:path';
import { join, read, sep as otherSep, util } from './other.mjs';

const require = createRequire(import.meta.url);
const original = fs.readFile;
const mock = function mock() { return 'mocked'; };
const dynamic = await import('fs');
console.log(syncBuiltinESMExports.name, syncBuiltinESMExports.length, module.syncBuiltinESMExports === syncBuiltinESMExports);
console.log(require('fs') === fs, dynamic === ns, ns.default === fs, readFile === original, Object.prototype.toString.call(ns));

fs.readFile = mock;
console.log('before', readFile === original, ns.readFile === original, read() === original);
console.log('returns', syncBuiltinESMExports());
console.log('after', readFile(), ns.readFile(), read()(), dynamic.readFile === mock, (await import('node:fs')).readFile === mock);
console.log('others', typeof write, write === fs.writeFile, sep, otherSep());

path.sep = '|';
path.join = mock;
util.default.added = 1;
fs.added = 1;
delete fs.writeFile;
module.syncBuiltinESMExports();
console.log(sep, otherSep(), join(), write, 'writeFile' in ns, 'added' in ns, 'added' in util);

let reads = 0;
Object.defineProperty(fs, 'readFile', { configurable: true, get() { reads++; return reads; } });
syncBuiltinESMExports();
console.log(readFile, readFile, reads);
Object.defineProperty(fs, 'readFile', { configurable: true, get() { throw new RangeError('from the getter'); } });
try { syncBuiltinESMExports(); } catch (error) { console.log(error.name, error.message); }
Object.defineProperty(fs, 'readFile', { configurable: true, writable: true, enumerable: true, value: original });
syncBuiltinESMExports();
console.log(readFile === original);
try { ns.readFile = 1; } catch (error) { console.log(error.name, error.message); }
console.log(Object.keys(ns).length === new Set(Object.keys(ns)).size, Object.keys(ns).includes('ReadStream'));

// Nothing assigns to a namespace, whatever kind of property it would be.
const own = await import('./other.mjs');
const tries = {
  variable: () => { own.count = 1; }, function: () => { own.named = 1; }, missing: () => { own.nope = 1; }, computed: () => { own['co' + 'unt'] = 1; },
  counted: () => { own.count++; }, tag: () => { own[Symbol.toStringTag] = 1; }, deleted: () => delete own.count, absent: () => delete own.nope,
  defined: () => Object.defineProperty(own, 'count', { value: 5 }), reflected: () => Reflect.set(own, 'count', 1),
};
for (const [name, attempt] of Object.entries(tries)) {
  try { console.log(name, attempt()); } catch (error) { console.log(name, error.name, error.message); }
}
