// What --check says, from a process of its own for each way of giving it a program.
const { spawnSync } = require('child_process');
const fs = require('fs');
const os = require('os');
const path = require('path');

const dir = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'check-')));
const put = (name, text) => fs.writeFileSync(path.join(dir, name), text);
put('bad.js', 'var foo bar;\n');
put('good.js', 'throw new Error("ran");\n');
put('good.mjs', 'import "./missing.js";\nthrow new Error("ran");\n');
put('module.js', 'import x from "./missing.js";\nexport default x;\n');
put('bad.mjs', 'export var p = 5; var foo bar;\n');
put('pre.cjs', 'console.log("preload");\n');

function check(args, input) {
  const child = spawnSync(process.execPath, args, { cwd: dir, input, encoding: 'utf8', env: { ...process.env, VELA_ERRORS: 'node' } });
  const said = child.stderr.split(dir).join('.').split(process.execPath).join('node').split('\n');
  // The frames below the report are each runtime's own.
  const report = said.filter((line) => /^(\.|\[stdin\]|SyntaxError|Error:|node: )/.test(line));
  console.log(args.join(' '), child.status, JSON.stringify(child.stdout), report.join(' | '));
  // A report that starts in Node's own loader has no such line in Vela.
  if (child.status === 1 && !said[0].startsWith('node:internal') && said[0] !== '') console.log('  starts', JSON.stringify(said[0]));
}

for (const flag of ['-c', '--check']) {
  check([flag, 'bad.js']);
  check([flag, 'good.js']);
  check([flag, 'good']);
  check([flag, 'good.mjs']);
  check([flag, 'module.js']);
  check([flag, 'bad.mjs']);
  check([flag, 'nope.js']);
  check([flag], 'var foo bar;');
  check([flag, '-'], 'return 1');
  check(['--input-type=module', flag], 'export var p = 5; var foo bar;');
  check(['--input-type=module', flag], 'export default await 1;');
  check(['-r', './pre.cjs', flag, 'bad.js']);
  check([flag, '-e', 'foo']);
  check([flag, '-p', 'foo']);
}
fs.rmSync(dir, { recursive: true });
