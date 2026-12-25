// How ES modules written as CommonJS fail, and how the program hears of what its main module throws.
const { spawnSync } = require('node:child_process');
const run = (...args) => {
  const { stdout, status } = spawnSync(process.execPath, args, { cwd: __dirname, encoding: 'utf8' });
  console.log(args.join(' '), status);
  console.log(stdout.replaceAll(__dirname, '.'));
};
for (const main of ['typed/requires.js', 'typed/exports.js', 'typed/dirname.js', 'requires.mjs', 'exports.mjs', 'awaits_requires.mjs', 'awaits_exports.mjs',
  'awaits_filename.mjs', 'imports.mjs', 'imports_awaits.mjs', 'catches.mjs', 'other.mjs', 'later.mjs', 'throws.mjs', 'throws.cjs']) {
  run('--require', './listen.cjs', main);
}
for (const main of ['listens.mjs', 'listens_later.mjs', 'listens_awaits.mjs', 'loads.cjs']) run(main);
for (const main of ['throws.mjs', 'throws.cjs']) run('--import', './listen.cjs', main);
run('--require', './listen.cjs', '--input-type=module', '-e', 'require("fs")');
run('--require', './listen.cjs', '--input-type=module', '-e', 'await 1; module');
run('--require', './listen.cjs', '-e', 'nothing');
