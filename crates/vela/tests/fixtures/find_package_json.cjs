// `module.findPackageJSON`, and `module.runMain` replaced by a preload or called by the program.
const { findPackageJSON } = require('node:module');
const { mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } = require('node:fs');
const { spawnSync } = require('node:child_process');
const { tmpdir } = require('node:os');
const { join } = require('node:path');
const { pathToFileURL } = require('node:url');

const root = realpathSync(mkdtempSync(join(tmpdir(), 'find-package-')));
const put = (name, text) => {
  mkdirSync(join(root, name, '..'), { recursive: true });
  writeFileSync(join(root, name), text);
  return join(root, name);
};
const show = (text) => String(text).replaceAll(root, 'ROOT');
const told = (label, f) => {
  try {
    console.log(label, show(f()));
  } catch (error) {
    console.log(label, 'throws', error.name, error.code, show(error.message));
  }
};
put('package.json', '{"name":"self","exports":"./a.js"}');
const main = put('a.js', 'console.log("main", require.main === module, process.argv.length)');
const module_ = put('b.mjs', 'console.log("module", import.meta.main)');
put('sub/c.js', '');
put('sub/package.json', '{}');
put('sub/deep/d.js', '');
put('node_modules/plain/lib/index.js', '');
put('node_modules/plain/package.json', '{"exports":"./lib/index.js"}');
put('node_modules/bare/index.js', '');
put('node_modules/@s/p/package.json', '{}');
put('sub/node_modules/plain/package.json', '{}');
const base = pathToFileURL(main).href;

told('none', () => findPackageJSON());
for (const wrong of [null, {}, [], Symbol(), 1, true]) { told('base ' + typeof wrong, () => findPackageJSON('x', wrong)); }
told('symbol', () => findPackageJSON(Symbol('s'), base));
for (const specifier of ['plain', 'plain/lib', 'plain/not/there', '@s/p', '@s/p/x', '@s', '.hidden', 'a%b', 'self', 'nope', 'bare', 'fs',
  '.', './', './a.js', './sub', './sub/', './sub/c.js', './sub/deep', './sub/deep/d.js', './nope.js', './node_modules/bare/index.js', 'node:fs', 'http://a/b']) {
  told(JSON.stringify(specifier), () => findPackageJSON(specifier, base));
}
told('path', () => findPackageJSON('./sub/c.js', main));
told('URL', () => findPackageJSON(pathToFileURL(main)));
told('nearer', () => findPackageJSON('plain', join(root, 'sub/c.js')));
told('no base', () => findPackageJSON('plain'));
told('no base, relative', () => findPackageJSON('./x'));
told('no URL', () => findPackageJSON('plain', 'relative/base'));
told('http base', () => findPackageJSON('plain', 'http://a/b'));

const patch = put('patch.cjs', 'const m = require("module"); const old = m.runMain; m.runMain = function (...given) { console.log("patched", given.length, this === m); old(...given); };');
const own = put('own.cjs', `process.argv.splice(1, 1); require("module").runMain();`);
for (const flags of [['--require', patch, main], ['--require', patch, module_], ['--import', pathToFileURL(patch).href, main], [own, main], [own, join(root, 'nope.js')]]) {
  const { status, stdout, stderr } = spawnSync(process.execPath, flags, { encoding: 'utf8' });
  console.log(show(flags.join(' ')), status, stdout.trim(), show(/^\w*Error.*$/m.exec(stderr)?.[0] ?? ''));
}
rmSync(root, { recursive: true });
