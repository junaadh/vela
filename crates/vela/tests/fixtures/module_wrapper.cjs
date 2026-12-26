// A program's own `Module.wrapper` and `Module.wrap`, for what is required after.
const Module = require('module');
const fs = require('fs');
const os = require('os');
const path = require('path');
const { spawnSync } = require('child_process');

const dir = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'wrap-')));
const put = (name, text) => fs.writeFileSync(path.join(dir, name), text);
for (const n of [1, 2, 3, 4]) put(`m${n}.js`, 'module.exports = typeof added === "string" ? added : "none";\n');
put('unwrapped.js', 'return 1;\n');
put('none.js', "require('module').wrapper = ['', ''];\n");
const load = (name) => require(path.join(dir, name));
const [head, tail] = Module.wrapper;

console.log(load('m1.js'));
Module.wrapper[0] += 'var added = "by an element";';
console.log(load('m2.js'), Module.wrap('x').includes('by an element'));
Module.wrapper = [head + 'var added = "by the wrapper";', tail];
console.log(load('m3.js'));
Module.wrapper = [head, tail];
const own = Module.wrap;
Module.wrap = (source) => own(`var added = "by wrap"; ${source}`);
console.log(load('m4.js'));
Module.wrap = own;
// A literal `require`, which the compiler links.
Module.wrapper = [head + 'var added = "for a literal require";', tail];
console.log(require('./module_wrapper_dep.js'));
Module.wrapper = ['', ''];
try { load('unwrapped.js'); } catch (error) { console.log(error.name); }

for (const flag of ['-c', '--check']) {
  const child = spawnSync(process.execPath, ['-r', './none.js', flag, 'unwrapped.js'], { cwd: dir, encoding: 'utf8', env: { ...process.env, VELA_ERRORS: 'node' } });
  console.log(child.status, child.stderr.includes('SyntaxError'), child.stderr.startsWith(path.join(dir, 'unwrapped.js')));
}
fs.rmSync(dir, { recursive: true });
