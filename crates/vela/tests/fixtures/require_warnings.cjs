// What Node warns of around `require`: a cycle, `module.parent`, a `main` that names no file.
const fs = require('fs');
const path = require('path');
const os = require('os');
const { execFileSync } = require('child_process');

const root = fs.mkdtempSync(path.join(os.tmpdir(), 'parity-'));
process.on('exit', () => fs.rmSync(root, { recursive: true, force: true }));
const put = (name, text) => {
  fs.mkdirSync(path.dirname(path.join(root, name)), { recursive: true });
  fs.writeFileSync(path.join(root, name), text);
};
const show = (text) => console.log(String(text).replaceAll(fs.realpathSync(root), '.').replaceAll(root, '.'));
const run = (flags, name) => show(execFileSync(process.execPath, [...flags, path.join(root, name)], { encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] }).trim());
const log = "process.on('warning', (w) => console.log(w.name, w.code, w.message));\n";

put('a.js', log + "exports.early = 1;\nrequire('./b');\nexports.late = 2;\nconsole.log(Object.getPrototypeOf(exports) === Object.prototype);\n");
put('b.js', "const a = require('./a');\nconsole.log(a.early, a.late, a.__esModule, Object.keys(a), a[Symbol.for('s')], Object.getOwnPropertyDescriptor(a, 'none'));\n");
run([], 'a.js');

put('parent.js', log + 'console.log(module.parent);\nmodule.parent = 1;\nconsole.log(module.parent);\n');
run([], 'parent.js');
run(['--pending-deprecation'], 'parent.js');

put('pkg/package.json', '{"main":"nope.js"}');
put('pkg/index.js', 'module.exports = "index";');
put('main/use.js', log + "console.log(require('../pkg'));\n");
run([], 'main/use.js');

