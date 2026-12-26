const addon = require(process.argv[2] ?? './work.node');
const log = (...args) => console.log(...args);
const run = (options) => new Promise((resolve) => addon.queue(options, (...args) => resolve(args)));
(async () => {
  log('statuses', addon.statuses().join());

  // Execute is not on this thread, and complete comes after this turn.
  const first = run({ input: 21 });
  log('queued');
  process.nextTick(() => log('tick'));
  log('first', await first);

  // Ticks and jobs run after each complete.
  await Promise.all([1, 2, 3].map((n) => new Promise((resolve) => addon.queue({ input: n, delay: n * 15 }, (status, result) => {
    log('complete', n, status, result);
    process.nextTick(() => log('tick of', n));
    Promise.resolve().then(() => { log('job of', n); resolve(); });
  }))));

  addon.stats();
  await Promise.all(Array.from({ length: 12 }, () => run({ delay: 20 })));
  log('at once', addon.stats());

  log('again', await run({ input: 5, again: 1 }));
  log('deep', await run({ input: 5, deep: 6000 }));

  // Four that wait for the gate fill the pool; the fifth can still be cancelled.
  const held = [1, 2, 3, 4].map((input) => { let id; const done = new Promise((resolve) => { id = addon.queue({ input, delay: -1 }, (...args) => resolve(args)); }); return { id, done }; });
  let fifth;
  const cancelled = new Promise((resolve) => { fifth = addon.queue({ input: 5, delay: -1 }, (...args) => resolve(args)); });
  await new Promise((resolve) => setTimeout(resolve, 100));
  log('cancel running', addon.cancel(held[0].id));
  log('cancel waiting', addon.cancel(fifth), 'and again', addon.cancel(fifth));
  log('cancelled', await cancelled);
  addon.open_gate();
  log('held', JSON.stringify(await Promise.all(held.map(({ done }) => done))));

  // What complete or its callback throws is uncaught, and the loop goes on.
  const caught = (count) => new Promise((resolve) => process.on('uncaughtException', function heard(error, origin) {
    log('uncaught', error.message, error.code, origin);
    if (--count === 0) { process.removeListener('uncaughtException', heard); resolve(); }
  }));
  const both = caught(2);
  addon.queue({ throws: 1 }, () => {});
  await new Promise((resolve) => setTimeout(resolve, 20));
  addon.queue({}, () => { throw new Error('thrown by the callback'); });
  await both;

  // What the program sets in process.env, `getenv` sees.
  process.env.ADDON_SEES = 'set';
  log('getenv', addon.variable('ADDON_SEES'));
  delete process.env.ADDON_SEES;
  log('getenv', addon.variable('ADDON_SEES'));

  process.on('exit', () => log('exit, silent work done:', addon.gate_value() === 7));
  addon.silent();
})();
