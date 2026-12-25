'use strict';
const { bench, suite, before, after, beforeEach, afterEach } = require('node:bench');
const take = (b) => b.record({ operations: 100, duration_ns: 1000n, detail: { phase: b.phase, index: b.index } });
before(() => {}); after(() => {}); beforeEach(() => {}); afterEach(() => {});
suite('outer', { tags: ['Fast', 'fast', 'IO'] }, () => {
  bench('plain', { samples: 3, warmup: 1, params: { size: 4, kind: 'x' } }, take);
  bench.skip('skipped', take);
  suite('inner', () => {
    bench('done early', { samples: 9, warmup: 0 }, (b) => { take(b); b.diagnostic('note', { detail: [1] }); if (b.index === 1) b.done(); });
  });
});
bench('fails', { samples: 2, warmup: 0 }, () => { throw new TypeError('no'); });
bench('no record', { samples: 1, warmup: 0 }, () => {});
