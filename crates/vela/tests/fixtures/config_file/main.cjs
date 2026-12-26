// Runs this program with configuration files of all kinds, and shows what it says of each.
const { spawnSync } = require('node:child_process');
const { mkdtempSync, rmSync, writeFileSync } = require('node:fs');
const { tmpdir } = require('node:os');
const { join } = require('node:path');

const major = Number(process.versions.node.split('.')[0]);
const cwd = mkdtempSync(join(tmpdir(), 'vela-config-'));
const { NODE_OPTIONS, ...clean } = process.env;

function run(title, args, env = {}) {
  const { status, stdout, stderr } = spawnSync(process.execPath, args, { cwd, env: { ...clean, ...env }, encoding: 'utf8' });
  const said = stderr.replaceAll(process.execPath, 'node').trimEnd();
  console.log(`${title}: ${status} ${JSON.stringify(stdout)} ${JSON.stringify(said)}`);
}

const limit = 'Error.stackTraceLimit';
const header = 'require("http").maxHeaderSize';
writeFileSync(join(cwd, 'show.js'), `console.log(${header}, process.execArgv.join(' '), process.argv.slice(2).join(' '))`);
writeFileSync(join(cwd, 'say.js'), 'console.log("said")');
writeFileSync(join(cwd, 'options.env'), 'NODE_OPTIONS="--max-http-header-size=50"\nOTHER=1');

const config = (value) => writeFileSync(join(cwd, 'node.config.json'), typeof value === 'string' ? value : JSON.stringify(value));

// Where a value comes from.
config({ nodeOptions: { 'max-http-header-size': 10 } });
run('the default file', ['--config-file', 'show.js', 'a']);
run('named', ['--config-file=node.config.json', 'show.js']);
run('its old names', ['--experimental-config-file=node.config.json', 'show.js']);
run('its old default', ['--experimental-default-config-file', 'show.js']);
run('not asked for', ['show.js']);
run('after the script', ['show.js', '--config-file']);
run('after --', ['--', 'show.js', '--config-file']);
run('after the code', ['-p', header, '--config-file']);
run('after a value', ['--title', 'x', '--config-file', '-p', `${header} + process.title`]);
run('the command line is over it', ['--config-file', '--max-http-header-size=20', 'show.js']);
run('NODE_OPTIONS is over it', ['--config-file', 'show.js'], { NODE_OPTIONS: '--max-http-header-size=30' });
run('NODE_OPTIONS is all there is', ['--config-file', 'show.js'], { NODE_OPTIONS: '--no-warnings' });
run('a file of variables is over it', ['--config-file', '--env-file=options.env', 'show.js']);
run('and alone', ['--env-file=options.env', 'show.js']);
run('and under NODE_OPTIONS', ['--env-file=options.env', 'show.js'], { NODE_OPTIONS: '--max-http-header-size=30' });
run('not in NODE_OPTIONS', ['show.js'], { NODE_OPTIONS: '--config-file=node.config.json' });

// The kinds of values.
config({ nodeOptions: { 'require': ['./say.js', './say.js'], 'warnings': false, 'title': 'a b' } });
run('a list, a switch and a text', ['--config-file', '-p', 'process.title + process.execArgv']);
config({ nodeOptions: { require: './say.js' } });
run('a list of one', ['--config-file', '-p', '1']);
config({ nodeOptions: { title: '"a b" --max-http-header-size=1' } });
run('more than one option in a value', ['--config-file', '-p', header]);

// What is refused.
for (const [title, value] of Object.entries({
  'no JSON': '{',
  'no object': [],
  'an empty object': {},
  'a schema': { $schema: 'x' },
  'no namespace': { nope: {} },
  'the old namespace': { testRunner: {} },
  'no object in it': { nodeOptions: [] },
  'no option': { nodeOptions: { nope: 1 } },
  'not for the environment': { nodeOptions: { eval: '1' } },
  'one of another namespace': { test: { 'max-http-header-size': 1 } },
  'a number for a switch': { nodeOptions: { warnings: 1 } },
  'a text for a number': { nodeOptions: { 'max-http-header-size': '1' } },
  'a number in a list': { nodeOptions: { require: [1] } },
  'an option of V8': { nodeOptions: { 'stack-trace-limit': 1 } },
  'twice': '{ "nodeOptions": { "warnings": false, "warnings": true } }',
  'this version': { nodeVersion: major, nodeOptions: { 'max-http-header-size': 10 } },
  'a version that is no number': { nodeVersion: 'x' },
  'versions': { configs: [
    { nodeVersion: major - 1, config: { nodeOptions: { 'max-http-header-size': 1 } } },
    { nodeVersion: major, config: { nodeOptions: { 'max-http-header-size': 2 } } },
  ] },
  'versions and more': { configs: [], nodeOptions: {} },
  'versions in versions': { configs: [{ nodeVersion: major, config: { configs: [] } }] },
  'a version without its options': { configs: [{ nodeVersion: major }] },
})) {
  config(value);
  run(title, ['--config-file', 'show.js']);
}
run('no file', ['--config-file=absent.json', 'show.js']);
run('no name', ['--config-file=', 'show.js']);
run('a value of the old default', ['--experimental-default-config-file=x', 'show.js']);

// Of a worker.
config({ nodeOptions: { 'max-http-header-size': 10 } });
run('a worker', ['--config-file', '-e', `new (require('worker_threads').Worker)('console.log(${header})', { eval: true })`]);

rmSync(cwd, { recursive: true });
