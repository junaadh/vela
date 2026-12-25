// A callback of node:fs runs as the request async_hooks saw made.
const fs = require('fs');
const { createHook, executionAsyncId } = require('async_hooks');

const seen = new Map();
const hook = createHook({
  init(id, type) { if (type === 'FSREQCALLBACK') seen.set(id, ['init']); },
  before(id) { seen.get(id)?.push('before'); },
  after(id) { seen.get(id)?.push('after'); },
  destroy(id) { seen.get(id)?.push('destroy'); },
}).enable();

const report = (label) => () => {
  const own = seen.get(executionAsyncId());
  console.log(label, own !== undefined, own?.join());
};
const later = () => setImmediate(() => {
  hook.disable();
  console.log([...seen.values()].some((events) => events.join() === 'init,before,after,destroy'));
});
fs.readFile(__filename, () => {
  report('readFile')();
  fs.stat(__filename, () => {
    report('stat')();
    fs.writeFile(require('path').join(require('os').tmpdir(), 'vela-fs-hooks-' + process.pid), 'x', () => {
      report('writeFile')();
      fs.unlink(require('path').join(require('os').tmpdir(), 'vela-fs-hooks-' + process.pid), later);
    });
  });
});
