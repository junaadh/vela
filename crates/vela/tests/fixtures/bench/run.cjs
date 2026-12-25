'use strict';
const { createRunner, runFile, run } = require('node:bench');
(async () => {
  const r = createRunner({ yieldBetweenSamples: false });
  r.bench('x', { samples: 2, warmup: 1 }, (b) => b.record({ operations: 7, duration_ns: 7000n }));
  r.bench('x', { samples: 2 }, () => {});
  for await (const { type, data } of r.run()) console.log(type, data.name, data.line, data.column, data.error?.message, data.summary, data.counts, data.success);
  for (const args of [[1], ['f', { execArgv: ['--check'] }], ['f', { execArgv: ['--bench'] }], ['f', { execArgv: ['-r'] }], ['f', { execArgv: ['--import='] }], ['f', { env: 1 }]])
    try { runFile(...args); } catch (e) { console.log(e.name, e.code, e.message); }
  for await (const { type, data } of runFile(__dirname + '/one.cjs')) if (type === 'bench:complete') console.log(data.name, data.samples.length, data.error?.name, data.error?.message, data.skip);
  try { r.run(); } catch (e) { console.log(e.code, e.message); }
  try { r.bench('late', () => {}); } catch (e) { console.log(e.code, e.message); }
  console.log(process.exitCode);
})();
