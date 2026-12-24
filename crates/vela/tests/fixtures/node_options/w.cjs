const { Worker, isMainThread, workerData } = require('worker_threads');
if (isMainThread) {
  const show = (label, options) => new Promise((done) => {
    const w = new Worker(__filename, { ...options, workerData: label });
    w.on('error', (e) => console.log(label, 'error', e.code, e.message));
    w.on('exit', done);
  });
  (async () => {
    console.log('main', process.execArgv, process.env.NODE_OPTIONS === '--require ./a.cjs');
    await show('plain', {});
    await show('env without', { env: {} });
    await show('env other', { env: { NODE_OPTIONS: '--require ./b.cjs' } });
    await show('env same', { env: { ...process.env } });
    await show('execArgv empty', { execArgv: [] });
    await show('execArgv require', { execArgv: ['--require', './b.cjs'] });
    process.env.NODE_OPTIONS = '--require ./b.cjs';
    await show('changed env', {});
    await show('changed env, execArgv', { execArgv: [] });
  })();
} else console.log(workerData, process.execArgv, process.env.NODE_OPTIONS === undefined);
