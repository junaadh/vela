const t = (f) => { try { f(); return 'ok'; } catch (e) { return e.constructor.name + ': ' + e.message; } };
console.log(t(() => { 'use strict'; Array.prototype.x = 1; }), t(() => { 'use strict'; Object.defineProperty = 1; }), t(() => { 'use strict'; const o = {}; o.toString = () => 'mine'; if (String(o) !== 'mine') throw new Error('not overridden'); }));
console.log(Object.isFrozen(Array.prototype), Object.isFrozen(setTimeout), Object.isFrozen(console), Object.isFrozen(globalThis), typeof globalThis.__velaFreezeIntrinsics);
import('node:worker_threads').then(({ Worker }) => new Worker('console.log(Object.isFrozen(Array.prototype))', { eval: true }));
console.log(Object.isFrozen(escape), Object.isFrozen(unescape), Object.isFrozen(Object.getPrototypeOf(function* () {}).prototype));
