// Which of the Atomics check the length, the buffer and each argument first, as Node's V8
// orders it: every operation while the valueOf of each argument grows, shrinks or detaches
// the buffer.
'use strict';
const show = (f) => { try { const v = f(); return typeof v === 'object' ? JSON.stringify(v, (k, x) => typeof x === 'bigint' ? x + 'n' : x instanceof Promise ? 'promise' : x) : String(v); } catch (e) { return e.constructor.name + ': ' + e.message.replace(/^.* is not a shared/, 'not a shared'); } };
// `and`, `or`, `sub`, `xor` and `exchange` go the way `add` does.
const ops = { load: ['index'], store: ['index', 'value'], add: ['index', 'value'], compareExchange: ['index', 'value', 'value2'], wait: ['index', 'value', 'time'], waitAsync: ['index', 'value', 'time'], notify: ['index', 'time'] };
const changes = { none: null, grow: (b) => b.growable !== undefined ? b.grow(32) : b.resize(32), shrink: (b) => b.resize(0), some: (b) => b.resize(8), detach: (b) => b.transfer() };
const out = [];
for (const [op, args] of Object.entries(ops))
  for (const shared of [true, false])
    for (const Type of [Int32Array, BigInt64Array])
      for (const start of [0, 16])
        for (const tracking of [true, false])
          for (const [name, change] of Object.entries(changes))
            for (let at = 0; at < args.length; at++)
              for (const index of [0, 1, 5]) {
                if (Type === BigInt64Array && !(start && tracking)) continue;
                if (index === 1 && !(start && name !== 'none')) continue;
                if (name === 'none' && at) continue;
                if (shared && (name === 'shrink' || name === 'detach' || name === 'some')) continue;
                if (!tracking && (start === 0 || (name !== 'shrink' && name !== 'detach' && name !== 'none'))) continue;
                const buffer = shared ? new SharedArrayBuffer(start, { maxByteLength: 64 }) : new ArrayBuffer(start, { maxByteLength: 64 });
                const array = tracking ? new Type(buffer) : new Type(buffer, 0, start / Type.BYTES_PER_ELEMENT);
                const log = [];
                const values = args.map((kind, i) => {
                  const plain = kind === 'index' ? index : kind === 'time' ? (op === 'notify' ? 1 : 0) : Type === BigInt64Array ? (i === 2 ? 7n : 0n) : (i === 2 ? 7 : 0);
                  return { valueOf() { log.push(kind); if (i === at && change) change(buffer); return plain; } };
                });
                const result = show(() => Atomics[op](array, ...values));
                out.push([op, shared ? 'S' : 'A', Type.name.slice(0, 3), start, tracking ? 't' : 'f', name, args[at] + at, index, '->', result, log.join(), show(() => array.join())].join(' '));
              }
for (const size of [1, 1.5, 1.9, 2, 2.5, 3, 4, 4.9, 8, 8.000001, -1.5, '4', '8.5', 4.5, -0, NaN, true, [4], { valueOf: () => 4 }]) out.push('isLockFree ' + show(() => Atomics.isLockFree(size)));
console.log(out.join('\n'));
for (const op of ['load', 'store', 'add', 'and', 'exchange', 'or', 'sub', 'xor', 'compareExchange', 'wait', 'waitAsync', 'notify']) {
  const array = new Int32Array(new ArrayBuffer(16));
  array.buffer.transfer();
  console.log(op, show(() => Atomics[op](array, 0, 0, 0)));
}
