// What arrives at the other end of a worker's port and of an 'advanced' child's channel.
const { inspect } = require('node:util');
const { fork } = require('node:child_process');
const { Worker, isMainThread, parentPort, workerData } = require('node:worker_threads');
const describe = (value) => inspect(value, { depth: 6, breakLength: 160, compact: 9 });
const text = String.fromCharCode(0x4e00, 0xd800, 233);
class Point { constructor() { this.x = 1; } #hidden = 2; get sum() { return this.#hidden; } }
const failed = (error) => { error.stack = 'stack of ' + error.name; return error; };
const values = () => {
  const cycle = { name: 'cycle' };
  cycle.self = cycle;
  const buffer = new ArrayBuffer(4);
  return [
    undefined, -0, NaN, 12345678901234567890n, text, 'x'.repeat(70000).length, [1, , 3], new Date(5), /a+/gi, Object('s'), new Map([[{ k: 1 }, new Set([1])]]),
    new Point(), Object.assign(Object.create(null), { bare: true }), cycle, failed(new RangeError('m', { cause: { code: 1 } })), failed(new (class Mine extends TypeError {})('own')),
    Buffer.from('bytes').length, [new Uint8Array(buffer, 1), new Uint16Array(buffer)], new Float64Array([1.5]), new DataView(new ArrayBuffer(3), 1), new ArrayBuffer(2),
    { get got() { return 'by a getter'; } }, new Array(3).fill(text),
  ];
};
if (process.argv[2] === 'child') {
  process.on('message', (value) => { process.send([describe(value), value]); });
} else if (!isMainThread) {
  parentPort.on('message', (value) => {
    if (value?.shared) { Atomics.add(value.shared, 1, 5); parentPort.postMessage(value.shared.buffer === value.same); return; }
    parentPort.postMessage([describe(value), value]);
  });
  parentPort.postMessage(describe(workerData));
} else {
  const attempt = (send, value) => { try { send(value); return 'sent'; } catch (error) { return error.name + ' ' + error.code + ' ' + error.message; } };
  (async () => {
    const worker = new Worker(__filename, { workerData: values() });
    const next = (from) => new Promise((resolve) => from.once('message', resolve));
    console.log('workerData', await next(worker));
    for (const value of values()) {
      worker.postMessage(value);
      const [there, back] = await next(worker);
      console.log('worker', there, there === describe(back));
    }
    const shared = new Int32Array(new SharedArrayBuffer(8));
    worker.postMessage({ shared, same: shared.buffer });
    console.log(await next(worker), shared);
    for (const value of [() => 1, { f() {} }, Symbol('s'), new WeakMap(), Promise.resolve()]) console.log(attempt((it) => worker.postMessage(it), value));
    worker.postMessage(new DOMException('gone', 'AbortError'));
    const [, exception] = await next(worker);
    console.log(exception instanceof DOMException, exception.name, exception.message, exception.code);
    await worker.terminate();
    const child = fork(__filename, ['child'], { serialization: 'advanced' });
    // `undefined` and a BigInt are no message of a child. A `DataView` shows the bytes it came in.
    for (const value of [...values().filter((it) => it !== undefined && typeof it !== 'bigint' && !(it instanceof DataView)), Buffer.from('a buffer'), [new Uint32Array([7]), new Uint8Array(3)]]) {
      child.send(value);
      const [there, back] = await next(child);
      console.log('child', there, there === describe(back));
    }
    for (const value of [() => 1, { f() {} }, Promise.resolve()]) console.log(attempt((it) => child.send(it), value));
    child.disconnect();
  })();
}
