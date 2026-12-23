// libuv's functions, on Vela's own loop: what the handles say, which phase runs when beside the
// program's own timers, immediates and jobs, and what keeps the program alive. uv.txt is what
// Node 26 prints.
'use strict';
const addon = require('./uv.node');

const log = (text) => {
  console.log(text);
  // The ticks and jobs of a callback run before the next one.
  if (/^(idle|check|timer 1)/.test(text)) Promise.resolve().then(() => console.log(`  job of ${text}`));
};
const finished = () => new Promise((done) => process.once('beforeExit', done));

// What JavaScript throws in a callback stays with the addon: later calls fail quietly, and the
// next function of the addon the program calls throws it.
const throwing = () => {
  process.on('uncaughtException', (error) => console.log('caught', error.message));
  addon.setup((text) => {
    console.log(text);
    if (/^(idle|timer)/.test(text)) throw new Error(`from ${text}`);
  });
  addon.phases();
  process.once('beforeExit', () => addon.timers());
};

const all = async () => {
  addon.setup(log);
  for (const name of ['facts', 'phases', 'timers', 'threads', 'async', 'queue', 'polls']) {
    console.log(`-- ${name}`);
    if (name === 'phases') {
      let left = 3;
      const next = () => {
        console.log('immediate');
        if (--left > 0) setImmediate(next);
      };
      setImmediate(next);
    }
    addon[name]();
    // Threads leave nothing on the loop to wait for.
    if (name !== 'threads') await finished();
  }
};

if (process.argv[2] === 'throws') throwing();
else all();
