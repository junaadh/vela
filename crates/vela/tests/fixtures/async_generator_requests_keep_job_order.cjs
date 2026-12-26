'use strict';
const log = console.log;
function mark(label) {
  process.nextTick(() => log('tick', label));
  queueMicrotask(() => log('micro', label));
  Promise.resolve(label).then(x => { log('then', x); return x; }).then(x => log('chain', x));
}
async function* stream(label) {
  try {
    mark(label);
    yield Promise.resolve(label + ' one');
    try { yield label + ' two'; } catch (e) { log('caught', e); yield Promise.resolve('recovered'); }
    return Promise.resolve('complete');
  } finally {
    log('finally', label);
    await 0;
    log('closed', label);
  }
}
const report = (label,p) => p.then(r => log(label, r.value, r.done), e => log(label, 'error', e));
(async () => {
  mark('start');
  for await (const x of stream('break')) { log('loop', x); mark('break body'); break; }
  log('after break');
  const it = stream('queued');
  await Promise.all([report(1,it.next()), report(2,it.next()), report(3,it.throw('boom')),
    report(4,it.return(Promise.resolve('early'))), report(5,it.next()), report(6,it.throw('late'))]);
  const before = stream('before');
  await Promise.all([report(7,before.return(9)), report(8,before.next())]);
  const fail = (async function*(){ yield Promise.reject('rejected'); })();
  await Promise.all([report(9,fail.next()),report(10,fail.next())]);
  for await (const x of stream('all')) log('all', x);
  mark('end');
})();
