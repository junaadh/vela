// What a parent hears of its worker's errors, and what a worker may not do, against Node.
const { Worker, isMainThread, threadName, workerData } = require('worker_threads');

if (!isMainThread && workerData === 'unsupported') {
  console.log(process.send, process.channel);
  for (const name of ['abort', 'chdir', 'setuid']) {
    try {
      process[name]();
    } catch (e) {
      console.log(name, process[name].disabled, e.code, e.message);
    }
  }
  for (const run of [() => process.umask(0o600)]) {
    try {
      run();
    } catch (e) {
      console.log(e.name, e.code, e.message);
    }
  }
  console.log(typeof process.umask(), threadName);
} else if (isMainThread) {
  main();
}

function run(label, source, options = {}) {
  return new Promise((resolve) => {
    const seen = [];
    const w = typeof source === 'string' ? new Worker(source, { eval: true, ...options }) : new Worker(source, options);
    w.on('error', (e) => {
      if (e instanceof Error) seen.push(e.name, e.message, e.constructor.name, e.code ?? '', e.cause?.message ?? '');
      else seen.push(typeof e, String(e));
    });
    w.on('exit', (code) => {
      console.log(label, code, seen.join('|'), w.threadId, w.threadName);
      resolve();
    });
  });
}

async function main() {
  console.log(JSON.stringify(threadName));
  await run('throw', "throw new Error('foo')");
  await run('later', "setImmediate(() => { throw new TypeError('later') })");
  await run('props', "const e = new RangeError('r', { cause: new Error('c') }); e.code = 'MINE'; throw e");
  for (const value of ['"boom"', '42', '7n', 'null', 'undefined', 'Symbol.for("a")']) await run(value, `throw ${value}`);
  await run('rejected', "Promise.reject(new Error('rejected'))");
  await run('beforeExit', "process.on('beforeExit', () => { throw new Error('banana') })");
  await run('handled', "process.on('uncaughtException', () => {}); process._fatalException(new Error('x')); throw new Error('y')");
  await run('handler throws', "process.on('uncaughtException', () => { throw new Error('again') }); throw new Error('first')");
  await run('nested', "const { Worker } = require('worker_threads'); new Worker(\"throw new Error('inner')\", { eval: true })");
  await run('exit code', "console.error('said'); process.exit(3)");
  await run('data', new URL('data:text/javascript,export{}'));
  await run('unsupported', require('url').pathToFileURL(__filename), { workerData: 'unsupported', name: ' named ' });

  for (const [filename, options] of [
    ['relative', {}], ['file:///x', {}], ['data:text/javascript,', {}], [new URL('https://a.b'), {}],
    [new URL('file:///x'), { eval: true }], [__filename, { env: 42 }], [__filename, { argv: 'a' }],
  ]) {
    try {
      new Worker(filename, options);
    } catch (e) {
      console.log(e.name, e.code, e.message.replace(__filename, 'here'));
    }
  }
}
