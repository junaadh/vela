// `--test`: files in processes of their own and in one, what the options select, the order
// of a seed, reruns, global setup, reporters of the program's own, and watching.
'use strict';
const { spawn, spawnSync } = require('node:child_process');
const { mkdtempSync, mkdirSync, realpathSync, rmSync, writeFileSync } = require('node:fs');
const { tmpdir } = require('node:os');
const { join } = require('node:path');

const dir = realpathSync(mkdtempSync(join(tmpdir(), 'runner-')));
const files = {
  'a.test.js': `const { test, describe, it } = require('node:test');
test('passes', () => { console.log('out ' + process.env.NODE_TEST_WORKER_ID); });
test('fails', () => { throw new TypeError('no', { cause: new Error('why') }); });
test('skipped', { skip: 'later' }, () => {});
describe('group', { tags: ['slow'] }, () => { it('inner', () => {}); it('todo', { todo: true }, () => { throw 1; }); });
`,
  'sub/b.test.mjs': `import { test } from 'node:test';
test('only this', { only: true }, () => {});
test('not this', () => { console.error('err'); });
`,
  'node_modules/c.test.js': 'throw new Error("not a test of ours");',
  'empty.test.cjs': '',
  'bad.js': 'syntax error here',
  'mocks.js': `const { test, mock } = require('node:test');
const assert = require('node:assert');
test('a class', () => {
  class A { constructor(x) { this.x = x; } static make() { return new this(1); } }
  const B = mock.fn(A);
  const b = new B(2);
  assert.ok(b instanceof A && b instanceof B && b.x === 2 && B.make().x === 1);
  assert.strictEqual(B.name + B.length, 'A1');
  assert.deepStrictEqual(B.mock.calls.map((c) => [c.arguments, c.target === A]), [[[2], true], [[1], true]]);
});
`,
  'reporter.mjs': `export default async function* (source) {
  for await (const { type, data } of source) if (type === 'test:pass' || type === 'test:fail') yield type + ' ' + data.name + '\\n';
}`,
  'setup.mjs': `export function globalSetup() { console.log('setup'); }
export async function globalTeardown() { console.log('teardown'); }`,
  'dep.js': 'module.exports = 1;',
  'watched.js': `require('node:test')('dep is ' + require('./dep.js'), () => {});`,
};
for (const name in files) {
  mkdirSync(join(dir, name, '..'), { recursive: true });
  writeFileSync(join(dir, name), files[name]);
}

const env = { ...process.env, VELA_ERRORS: 'node' };
delete env.NODE_TEST_CONTEXT;
// What a file wrote to stderr reaches the runner through a pipe of its own: where its lines fall
// among those of stdout is not said, in Node either, so they are compared apart.
function plain(text) {
  const stderr = [];
  const rest = text.replaceAll(dir, 'DIR')
    .replace(/duration_ms:? [\d.]+/g, 'duration')
    .replace(/\([\d.]+ms\)/g, '(T)')
    // The frames of the library itself, and the program's name in a hint.
    .replace(/^.*(node:|Promise\.all \(index|lines matching cause).*\n/gm, '')
    .replace(/`\S+ --trace-warnings/g, '`node --trace-warnings')
    .replace(/^(# )?(\(Use `node --trace-warnings .*|err)\n/gm, (line) => (stderr.push(line), ''));
  return stderr.length === 0 ? rest : rest + '-- stderr of the files:\n' + stderr.join('');
}
function run(...args) {
  const child = spawnSync(process.execPath, ['--test', ...args], { cwd: dir, env, encoding: 'utf8' });
  console.log('==', args.join(' ').replaceAll(dir, 'DIR'), child.status, child.signal);
  console.log(plain(child.stdout));
  return child;
}

run();
run('--test-reporter=tap');
run('--test-isolation=none', '--test-reporter=tap');
run('--test-only', '--test-reporter=tap', 'sub');
run('--test-reporter=tap', '--test-name-pattern=/^only/', 'sub/*.mjs');
run('--test-reporter=tap', '--test-skip-pattern=fails', '--experimental-test-tag-filter=not slow', 'a.test.js');
run('--test-reporter=./reporter.mjs', '--test-shard=2/3');
run('--test-reporter=./reporter.mjs', '--test-global-setup=setup.mjs', 'sub/b.test.mjs');
run('--test-reporter=./reporter.mjs', '--test-random-seed=7', '--test-concurrency=1');
run('--test-reporter=./reporter.mjs', 'mocks.js');
run('--test-reporter=./reporter.mjs', '--test-rerun-failures=state.json', 'a.test.js');
run('--test-reporter=dot', '--test-rerun-failures=state.json', 'a.test.js');
console.log(/Could not find '.*missing\.js'/.test(run('missing.js').stderr));
for (const args of [['-e', '1'], ['--check'], ['--test-isolation=thread'], ['--test-reporter=']]) {
  const { status, stderr } = run(...args);
  console.log(status, /not both|invalid value for --test-isolation|requires an argument/.exec(stderr)?.[0]);
}

// A change of what a test file requires runs it again.
const child = spawn(process.execPath, ['--test', '--watch', '--test-reporter=./reporter.mjs', 'watched.js'], { cwd: dir, env });
let seen = '';
let change;
child.stdout.setEncoding('utf8').on('data', (text) => {
  seen += text;
  // Again if the first change came before the watcher was up.
  if (text.includes('dep is 1')) change = setInterval(() => writeFileSync(join(dir, 'dep.js'), 'module.exports = 2;'), 1500);
  if (text.includes('dep is 2')) child.kill();
});
child.on('exit', () => {
  clearInterval(change);
  console.log('== --watch');
  console.log(seen);
  rmSync(dir, { recursive: true });
});
