// dirname, basename, extname and join of every short path of some pieces, with every suffix: a hash for
// each start, then of all; and what they throw.
const path = require('path');
const { createHash } = require('crypto');
const pieces = ['', '/', '//', '.', '..', 'a', 'b', '.a', 'a.', 'a.b', '\\', '\u{e9}', '\u{20ac}', '\u{20ac}.b'];
const suffixes = [undefined, '', '/', '.', '..', 'a', 'b', '.b', 'a.b', '/a', 'a/', '//', '\u{e9}', '\u{20ac}', '\u{20ac}.b', 'longer than all of these paths'];
const all = createHash('sha256');
let n = 0;
for (const a of pieces) {
  const line = [];
  for (const b of pieces) for (const c of pieces) for (const d of pieces) {
    const p = a + b + c + d;
    for (const { dirname, basename, extname, join } of [path.posix, path.win32]) {
      line.push(dirname(p), extname(p), join(a, b, c, d));
      for (const suffix of suffixes) line.push(basename(p, suffix));
      line.push(basename(p, p), basename(p, p.slice(1)), basename(p, p + 'x'));
      n++;
    }
  }
  all.update(line.join('\n'));
  console.log(JSON.stringify(a), createHash('sha256').update(line.join('\n')).digest('hex').slice(0, 12));
}
console.log(n, all.digest('hex'));
const show = (f, ...args) => {
  try { console.log(JSON.stringify(f(...args))); } catch (e) { console.log(e.name, e.code, e.message, e.stack.split('\n').slice(1, 3).map((l) => l.trim().replace(/[(].*[)]/, '')).join(' | ')); }
};
const { dirname, basename, extname, join } = path;
for (const f of [dirname, basename, extname, join]) {
  console.log(f.name, f.length);
  for (const bad of [undefined, null, 1, {}, ['a'], new String('a/b'), Symbol('s')]) show(f, bad);
}
show(basename, 'a.b', null);
show(basename, 'a.b', 1);
show(basename, 1, 2);
show(join);
show(join, '', '');
show(join, 'a', 1);
show(join, 1, Symbol('never'));
for (const p of ['///', '/', '//a', '/a', 'a', 'a/', '/a/b//', '.bashrc', 'a..', 'a.b.c', '...', '..a', '/x/..']) console.log(p, [dirname(p), basename(p), basename(p, 'b'), extname(p)]);
