// What the parent of a worker whose program does not compile hears: the error a program would
// catch, and nothing on stderr.
const { once } = require('node:events');
const { join } = require('node:path');
const { pathToFileURL } = require('node:url');
const { Worker } = require('node:worker_threads');

const folder = join(__dirname, 'worker_uncompiled');
const plain = (text) => String(text).replaceAll(pathToFileURL(folder).href, '<url>').replaceAll(folder, '<dir>');

async function run(name, worker) {
  let errors = '';
  worker.stderr.on('data', (chunk) => { errors += chunk; });
  worker.on('online', () => console.log('online'));
  const exit = once(worker, 'exit').then(([code]) => code, () => 'threw');
  const [error] = await new Promise((resolve) => worker.on('error', (...given) => resolve(given)));
  const code = await new Promise((resolve) => worker.on('exit', resolve));
  await exit;
  console.log(name, error instanceof Error, error.constructor.name, error.name, plain(error.message), error.code, plain(error.url), code, JSON.stringify(errors));
  const stack = plain(error.stack).split('\n').filter((line) => !line.startsWith('    at '));
  // Evaluated code is read as TypeScript too, whose parser adds a line.
  console.log(stack.filter((line) => !line.startsWith('Expected ')).join('\n'));
}

(async () => {
  for (const name of ['syntax.cjs', 'syntax.mjs', 'name.mjs', 'missing.mjs', 'package.mjs']) {
    await run(name, new Worker(join(folder, name), { stderr: true }));
  }
  await run('eval', new Worker('let ok;\nabc)', { eval: true, stderr: true }));
  new Worker('abc)', { eval: true });
  process.on('uncaughtException', (error) => console.log('uncaught', error.name, error.message));
})();
