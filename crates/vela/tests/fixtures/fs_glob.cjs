'use strict';
// `fs.glob`, `path.matchesGlob` and their patterns, matched by minimatch as Node matches them.
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');

const root = fs.mkdtempSync(path.join(os.tmpdir(), 'fs-glob-'));
process.chdir(root);
for (const file of ['a/b/c/d/e.js', 'a/c/d/c/b', 'a/c/d/e/b', 'a/x/.y/b.md', 'a/.z/q.js', 'f/g.txt', 'f/G2.TXT', '.hidden', 'n1', 'n2', 'n10']) {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, '');
}
fs.symlinkSync('../f', 'a/link');

const patterns = [
  '*', '**', '**/*.js', 'a/b/**', 'a//c//d//*//b', 'a/*/+(c|g)/./d', 'a/**/../*', 'a/{b,c}/**/e*', 'n{1..2}', 'n?', 'n[!1]',
  '**/*.txt', 'A/B/C', 'a/.*/*', 'a/**/.y/*', 'missing/*', 'a/b/c/', '@(a|f)/*', '!(a)', './a/b', '../' + path.basename(root) + '/f/*',
  'a/link/**', '**/g.txt', '[[:alpha:]]*', 'a/*(x|b)/*',
];
const stable = (text) => text.replaceAll(path.basename(root), 'ROOT');
for (const pattern of patterns) console.log(stable(JSON.stringify(pattern)), stable(fs.globSync(pattern).sort().join(' ')));
console.log(fs.globSync(['f/*', '*/g.txt']).sort());
console.log(fs.globSync('**', { exclude: ['a', '**/*.txt'] }).sort());
console.log(fs.globSync('**', { exclude: (name) => name.startsWith('a') }).sort());
console.log(fs.globSync('*', { cwd: 'a', withFileTypes: true }).map((e) => `${e.name}:${e.isDirectory()}:${e.isSymbolicLink()}`).sort());

for (const [name, pattern] of [
  ['a/b', 'a/*'], ['a/b/c', 'a/*'], ['a/.b', 'a/*'], ['a/B', 'a/b'], ['x.js', '*.{js,ts}'], ['a/b/c', 'a/**'],
  ['abc', '!abc'], ['#a', '#a'], ['a\\b', 'a/b'], ['ab', 'a+(b)'], ['', ''], ['a/../b', 'a/../b'],
]) {
  console.log(JSON.stringify([name, pattern]), path.posix.matchesGlob(name, pattern), path.win32.matchesGlob(name, pattern));
}
try {
  path.matchesGlob(1, 'a');
} catch (e) {
  console.log(e.code, e.message);
}

(async () => {
  const found = [];
  for await (const entry of fs.promises.glob('**/*.js')) found.push(entry);
  console.log(found.sort());
  fs.glob('f/*', (error, names) => {
    console.log(error, names.sort());
    process.chdir(os.tmpdir());
    fs.rmSync(root, { recursive: true, force: true });
  });
})();
