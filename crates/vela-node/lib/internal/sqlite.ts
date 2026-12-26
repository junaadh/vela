// What Node's `internalBinding('sqlite')` gives (src/node_sqlite.cc: see crates/vela-node/LICENSE).
// The classes are in crates/vela-node/src/sqlite.rs; here is what is easier in JavaScript.

import * as binding from 'vela:node/sqlite';
import { channel } from 'node:diagnostics_channel';
import { exoticProxies } from 'node:internal/util';

const {
  ObjectDefineProperty,
  ObjectHasOwn,
  ObjectKeys,
  PromiseReject,
  Proxy,
  ReflectApply,
  ReflectGet,
  ReflectGetOwnPropertyDescriptor,
  ReflectSet,
  SafeMap,
  SafeWeakMap,
  SymbolDispose,
  SymbolFor,
  SymbolIterator,
} = primordials;

const queries = channel('sqlite.db.query');
// The host hears of its first subscriber, and that the last is gone.
queries._index = 0;
binding.setTraced(queries.hasSubscribers);

function publish(message: object): void {
  queries.publish(message);
}

const limitsMade = new SafeWeakMap<object, object>();
const limitIndexes = new SafeMap<string | symbol, number>();

/** The `limits` of a database: each is read from the connection, and written to it. */
function limitsOf(database: object): object {
  const made = limitsMade.get(database);
  if (made !== undefined) return made;
  const target: object = {};
  for (let i = 0; i < limitNames.length; i++) {
    ObjectDefineProperty(target, limitNames[i], {
      __proto__: null, value: 0, writable: true, enumerable: true, configurable: false,
    });
  }
  const limits: object = new Proxy(target, {
    get(_target: object, key: string | symbol, receiver: unknown): unknown {
      const index = limitIndexes.get(key);
      return index === undefined ? ReflectGet(target, key, receiver) : limit(database, index);
    },
    set(_target: object, key: string | symbol, value: unknown, receiver: unknown): boolean {
      const index = limitIndexes.get(key);
      if (index === undefined) return ReflectSet(target, key, value, receiver);
      limit(database, index, value);
      return true;
    },
    getOwnPropertyDescriptor(_target: object, key: string | symbol): PropertyDescriptor | undefined {
      const index = limitIndexes.get(key);
      if (index === undefined) return ReflectGetOwnPropertyDescriptor(target, key);
      return { value: limit(database, index), writable: true, enumerable: true, configurable: false };
    },
  });
  exoticProxies.add(limits);
  internalBinding('util').markIntercepted(limits);
  limitsMade.set(database, limits);
  return limits;
}

const { Database, Statement, Session, constants, limitNames, limit, startBackup } = binding.prepareSetup()(
  ObjectKeys, ObjectHasOwn, limitsOf, publish, SymbolIterator, SymbolDispose, SymbolFor('sqlite-type'),
  primordials.IteratorPrototype);
for (let i = 0; i < limitNames.length; i++) limitIndexes.set(limitNames[i], i);

const { SQLITE_OK } = constants;
const SQLITE_BUSY = 5;
const SQLITE_LOCKED = 6;
const SQLITE_DONE = 101;

/** Copies the pages, some at a time. A database that is busy is tried again. */
async function copyPages(id: number, rate: number, progress: Function | undefined): Promise<number> {
  try {
    while (true) {
      const { 0: result, 1: totalPages, 2: remainingPages } = await binding.stepBackup(id, rate);
      if (result !== SQLITE_OK && result !== SQLITE_DONE && result !== SQLITE_BUSY && result !== SQLITE_LOCKED) {
        throw binding.resultError(result);
      }
      if (remainingPages === 0) {
        if (result !== SQLITE_DONE) throw binding.backupError(id);
        return totalPages;
      }
      if (progress !== undefined) ReflectApply(progress, null, [{ totalPages, remainingPages }]);
    }
  } finally {
    binding.endBackup(id);
  }
}

function backup(_sourceDb: object, _path: string | Uint8Array | URL): Promise<number> {
  const { 0: id, 1: rate, 2: progress, 3: error } = ReflectApply(startBackup, undefined, arguments);
  return id === undefined ? PromiseReject(error) : copyPages(id, rate, progress);
}

export { Database, Statement, Session, constants, backup };
