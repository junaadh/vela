// The callback of a request is a turn of its own: ticks and then promise jobs run before the next one.
const fs = require('node:fs');
const dns = require('node:dns');

const seen = [];
let left = 4;
const callback = (name) => () => {
  seen.push(name);
  Promise.resolve().then(() => seen.push(`${name} promise`));
  process.nextTick(() => {
    seen.push(`${name} tick`);
    if (--left === 0) setImmediate(report);
  });
};
function report() {
  // Which request ends first is not ours to say; what follows each callback is.
  for (const name of ['stat', 'readdir', 'open', 'lookup']) {
    const at = seen.indexOf(name);
    console.log(seen.slice(at, at + 3).join(', '));
  }
  thrown();
}
fs.stat(__filename, callback('stat'));
fs.readdir(__dirname, callback('readdir'));
fs.open(__filename, callback('open'));
dns.lookup('127.0.0.1', callback('lookup'));

// One that throws is an uncaught exception, and the callbacks after it still run.
function thrown() {
  process.on('uncaughtException', (error) => console.log('uncaught', error.message));
  let ends = 0;
  const end = () => {
    // After what the one that throws, whichever it was, has said.
    if (++ends === 2) setImmediate(() => console.log('both ran'));
  };
  fs.stat(__filename, () => {
    end();
    throw new Error('first');
  });
  fs.stat(__filename, end);
}
