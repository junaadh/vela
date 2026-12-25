// Domains follow what is asynchronous: requests, promises, timers and ticks.
const fs = require('fs');
const domain = require('domain');
const { createHook, executionAsyncId } = require('async_hooks');
const { spawnSync } = require('child_process');
const say = (...parts) => fs.writeSync(1, parts.join(' ') + '\n');
const child = process.argv[2];

if (child === 'fs') {
  createHook({
    init(id, type, trigger) { if (type !== 'Immediate') say('init', type, trigger); },
    before() { say('before'); },
    after() { say('after'); },
  }).enable();
  const d = domain.create();
  d.on('error', (error) => say('error', error.message, process.domain === d, error.domainThrown));
  d.run(() => fs.stat('nope', () => { say('in', process.domain === d, executionAsyncId()); throw new Error('stat'); }));
} else if (child === 'promise') {
  const d = domain.create();
  d.on('error', (error) => say('error', error.message));
  d.run(() => {
    const promise = Promise.resolve();
    say('own', promise.domain === d, Object.keys(promise).length);
    promise.then(() => { say('then', process.domain === d); return new Promise((done) => setTimeout(done, 1)); })
      .then(() => { say('later', process.domain === d); process.nextTick(() => { throw new Error('tick'); }); });
  });
  say('outside', String(process.domain));
} else if (child === 'nested') {
  const outer = domain.create(), inner = domain.create();
  outer.on('error', (error) => say('outer', error.message));
  inner.on('error', (error) => { say('inner', error.message); throw new Error('second'); });
  outer.run(() => inner.run(() => setTimeout(() => { throw new Error('first'); }, 1)));
} else if (child === 'throws') {
  const d = domain.create();
  d.on('error', () => { throw new Error('from the handler'); });
  process.on('exit', () => say('exit'));
  d.run(() => process.nextTick(() => { throw new Error('first'); }));
} else if (child === 'listener') {
  process.on('uncaughtException', () => { throw new Error('again'); });
  process.on('exit', () => say('exit'));
  setTimeout(() => { throw new Error('first'); }, 1);
} else if (child === 'plain') {
  process.on('uncaughtException', () => say('never'));
  setTimeout(() => { throw new Error('first'); }, 1);
} else {
  const run = (flags, name) => {
    const { status, signal, stdout, stderr } = spawnSync(process.execPath, [...flags, __filename, name], { encoding: 'utf8' });
    const aborted = status === null || status > 128;
    say('#', ...flags, name, aborted ? 'aborted' : status + ' ' + signal, /Error: [\w ]+/.exec(stderr)?.[0]);
    say(stdout.trim());
  };
  for (const name of ['fs', 'promise', 'nested', 'throws', 'listener', 'plain']) run([], name);
  for (const name of ['fs', 'nested', 'throws', 'plain']) run(['--abort-on-uncaught-exception'], name);
}
