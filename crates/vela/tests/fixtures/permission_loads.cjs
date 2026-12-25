'use strict';
// What a program under --permission is told when a module or a trace file is refused, and which file
// it may start from.
const { spawnSync } = require('node:child_process');
const { mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } = require('node:fs');
const { tmpdir } = require('node:os');
const { join } = require('node:path');

const program = `
const { relative, dirname } = require('node:path');
const above = dirname(__dirname);
const told = async (what, load) => {
  try {
    const value = await load();
    console.log(what, 'gave', typeof value === 'string' ? relative(__dirname, value) : typeof value);
  } catch (error) {
    const { name, code, permission, resource, message } = error;
    console.log(what, name, code, permission, resource && relative(__dirname, resource), Object.keys(error).join(), message.split('\\n')[0].replaceAll(above, 'FOLDER'));
  }
};
(async () => {
  for (const request of ['../out/a.js', '../out/a', '../out/b.mjs', '../out/c.json', '../out', '../out/no', './no', './in.cjs']) {
    await told('require ' + request, () => require(request));
    await told('resolve ' + request, () => require.resolve(request));
  }
  for (const request of ['../out/a.js', '../out/b.mjs', '../out/c.json', '../out', '../out/no.mjs', './nested.mjs', './nested.cjs']) {
    await told('import ' + request, () => import(request));
  }
  await told('literal import', () => import('../out/b.mjs'));
  await told('import of JSON', () => import('../out/c.json', { with: { type: 'json' } }));
  const tracing = require('node:trace_events').createTracing({ categories: ['node', 'v8'] });
  await told('trace', () => tracing.enable());
  console.log(tracing.enabled);
  await told('trace again', () => tracing.enable());
  process.permission.drop('fs.read', __dirname);
  await told('dropped require', () => require('./late.cjs'));
  await told('dropped import', () => import('./late.mjs'));
})();
`;

const folder = realpathSync(mkdtempSync(join(tmpdir(), 'vela-loads-')));
for (const [name, text] of Object.entries({
  'in/main.cjs': program,
  'in/in.cjs': 'module.exports = {};',
  'in/late.cjs': '',
  'in/late.mjs': '',
  'in/nested.cjs': 'require("../out/a.js");',
  'in/nested.mjs': 'import "../out/b.mjs";',
  'out/a.js': 'console.log("a.js runs");',
  'out/b.mjs': 'console.log("b.mjs runs");',
  'out/c.json': '{}',
  'out/package.json': '{}',
})) {
  mkdirSync(join(folder, name, '..'), { recursive: true });
  writeFileSync(join(folder, name), text);
}
const run = (args, input = '') => {
  const { status, stdout, stderr } = spawnSync(process.execPath, args, { cwd: folder, encoding: 'utf8', input });
  console.log('==', args.join(' ').replaceAll(folder, 'FOLDER'), status);
  return { stdout: stdout.trimEnd(), stderr };
};
const allowed = ['--permission', `--allow-fs-read=${join(folder, 'in')}`];
console.log(run([...allowed, 'in/main.cjs']).stdout);
for (const args of [['out/a.js'], ['out/b.mjs'], ['-r', './out/a.js', 'in/in.cjs'], ['--import', './out/b.mjs', 'in/in.cjs'], ['in/nested.cjs'], ['in/nested.mjs']]) {
  const { stdout, stderr } = run([...allowed, ...args]);
  console.log(stdout, stderr.includes('Use --allow-fs-read'));
}
// An empty name is no file: the program comes from stdin.
console.log(run(['', 'one', '--two'], 'console.log(process.argv.slice(1), __filename)').stdout);
rmSync(folder, { recursive: true });
