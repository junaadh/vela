'use strict';
// Work for the thread pool begins when it is asked for, also while the program goes on, and a
// request's callback is called from the loop: what it throws is an uncaught exception.
const crypto = require('node:crypto');
const fs = require('node:fs');
const { AsyncLocalStorage } = require('node:async_hooks');

const until = (ms) => { const end = performance.now() + ms; while (performance.now() < end); };

const file = __dirname + '/pool_starts_at_once.' + process.pid;
fs.writeFile(file, 'text', () => {
  fs.rmSync(file);
  const from = performance.now();
  let left = 4;
  for (let i = 0; i < 4; i++) {
    crypto.pbkdf2('secret', 'salt', 1, 32, 'sha512', () => { if (--left === 0) next(); });
  }
  until(5);
});
until(300);
// Its three steps are one piece of work, which ended while the program did not look.
console.log('written meanwhile', fs.existsSync(file) || 'gone');

function next() {
  const storage = new AsyncLocalStorage();
  // One after the other: two at once can end in either order.
  storage.run('kept', () => fs.stat(__filename, () => { console.log('storage', storage.getStore()); missing(); }));
}

function missing() {
  fs.stat(__filename + '.none', (error) => {
    process.nextTick(() => console.log('tick'));
    Promise.resolve().then(() => console.log('microtask'));
    console.log(error.code);
    process.once('uncaughtException', (error, origin) => {
      console.log(error.message, origin);
      const order = [];
      let flood = 2000;
      for (let i = 0; i < 2000; i++) fs.access(__filename, () => { if (--flood === 0) console.log('all', order.length); order.push(i); });
    });
    throw new Error('from the callback');
  });
}
