// path.relative between every pair of some paths: above, beside, the same, not normal, wide.
const path = require('path');
const { createHash } = require('crypto');
const paths = [
  '/', '//', '/.', '/..', '/a', '/a/', '/a//', '/ab', '/abc/d', '/a/b', '/a/b/c', '/a/bc', '/a/bc/d', '/a/./b', '/a/../b',
  '/b/a', '/b/a/c/d', '/x/y/z/w', '/x/y/zz/w', '/x/y/z', '/h\u{e9}/a', '/h\u{e9}/b', '/\u{20ac}/a', '/\u{20ac}/b/c', '/a/\u{20ac}', '/\u{d800}/a',
  '/a/.b', '/a/..b', '/a/b.', '/a b/c', '/a\\b', '/\0/a',
];
for (const from of paths) {
  const line = paths.map((to) => path.posix.relative(from, to));
  console.log(JSON.stringify(from), JSON.stringify(line.slice(0, 12)), createHash('sha256').update(line.join('\n')).digest('hex').slice(0, 12));
}
// Not absolute: from the current directory.
process.chdir('/');
const near = ['', '.', '..', 'a', './a/', 'a/b', '../a', '/a', '/'];
for (const from of near) console.log(JSON.stringify(from), JSON.stringify(near.map((to) => path.relative(from, to))));
for (const args of [[], ['a'], [1, 'a'], ['a', null], [{}, {}]]) {
  try { path.relative(...args); } catch (e) { console.log(e.code, e.message); }
}
const base = '/some/long/directory/of/a/project/that/has/many/files', file = base + '/routes/index.tsx';
console.log(path.relative(base, file), path.relative(file, base), path.relative(base + '/styles', file));
