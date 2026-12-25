// module.enableCompileCache and its like, and what NODE_DEBUG_NATIVE=COMPILE_CACHE says of the cache.
const { spawnSync } = require('node:child_process');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const module_ = require('node:module');

const root = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'compile-cache-')));
const at = (name) => path.join(root, name);
const files = {
  'main.cjs': `const a = require('./a.cjs'); console.log(a.f(2)); require('module').flushCompileCache(); console.log(require('./b.cjs').g()); import('./m.mjs').then((m) => console.log(m.default));`,
  'a.cjs': 'exports.f = (x) => x * 2;',
  'b.cjs': "exports.g = () => 'b';",
  'm.mjs': "import { readFileSync } from 'node:fs'; export default typeof readFileSync;",
  'main.mjs': "import m from './m.mjs'; import { getCompileCacheDir } from 'node:module'; console.log(m, typeof getCompileCacheDir());",
  'on.cjs': "const m = require('module'); const t = (r) => JSON.stringify(r); console.log(t(m.enableCompileCache(JSON.parse(process.env.GIVEN)))); console.log(t(m.enableCompileCache('other')), m.getCompileCacheDir());",
  'empty.cjs': '',
  'file': '',
};
for (const [name, text] of Object.entries(files)) fs.writeFileSync(at(name), text);

// The build's tag, the user, names made of hashes, and sizes and hashes are each one's own.
const plain = (text) => text.replaceAll(root, '').replaceAll(process.version, 'VERSION')
  .replace(/VERSION-\w+-[0-9a-f]{8}(-\d+)?/g, (_, user) => (user ? 'TAG-USER' : 'TAG'))
  .replace(/(TAG(?:-USER)?\/)[0-9a-f]{8}(\.\w{6})?/g, (_, dir, part) => dir + (part ? 'FILE.PART' : 'FILE'))
  .replace(/\[(\d+) (\d+) \d+ \d+ \d+\]/g, '[$1 $2 ...]').replace(/size=\d+/g, 'size')
  .replace(/hash mismatch: expected \d+, actual \d+/g, 'hash mismatch');
function run(title, args, env) {
  const all = { ...process.env, NODE_DEBUG_NATIVE: 'COMPILE_CACHE', NODE_COMPILE_CACHE: 'cache', VELA_CODE_CACHE: '0', ...env };
  for (const name of Object.keys(all)) if (all[name] === undefined) delete all[name];
  const { status, stdout, stderr } = spawnSync(process.execPath, args, { cwd: root, encoding: 'utf8', env: all });
  console.log(`== ${title}: ${status}\n${plain(stdout)}`);
  // Node writes them in the order of its hash table.
  console.log(plain(stderr).split('\n').filter(Boolean).sort().join('\n'));
}
run('first', ['main.cjs']);
run('again', ['main.cjs']);
run('esm', ['main.mjs']);
fs.writeFileSync(at('a.cjs'), 'exports.f = (x) => x * 3;');
run('changed', ['main.cjs']);
fs.writeFileSync(at('a.cjs'), 'exports.f = (x) => x + 10;');
run('longer', ['main.cjs']);
run('read-only', ['main.mjs'], { NODE_COMPILE_CACHE_READONLY: '1' });
run('disabled', ['main.mjs'], { NODE_DISABLE_COMPILE_CACHE: '1' });
const none = { NODE_COMPILE_CACHE: undefined };
for (const [title, given] of Object.entries({
  string: 'by-api', portable: { directory: './x/../portable', portable: true }, absent: { directory: 'absent', readOnly: true }, file: 'file', under: 'file/under',
})) {
  run(title, ['-r', './on.cjs', 'empty.cjs'], { ...none, GIVEN: JSON.stringify(given) });
}
run('api disabled', ['-r', './on.cjs', 'empty.cjs'], { ...none, GIVEN: '"by-api"', NODE_DISABLE_COMPILE_CACHE: '' });
run('api after variable', ['-r', './on.cjs', 'empty.cjs'], { GIVEN: '"by-api"' });
console.log(fs.readdirSync(root).sort());

for (const given of [0, null, false, Symbol(0), { directory: 5 }]) {
  try {
    module_.enableCompileCache(given);
  } catch (error) {
    console.log(error.name, error.code, error.message);
  }
}
try {
  module_.flushCompileCache(1);
} catch (error) {
  console.log(error.name, error.code, error.message);
}
console.log(module_.getCompileCacheDir(), module_.constants, Object.isFrozen(module_.constants.compileCacheStatus));
for (const name of ['enableCompileCache', 'flushCompileCache', 'getCompileCacheDir']) console.log(name, module_[name].name, module_[name].length);
fs.rmSync(root, { recursive: true });
