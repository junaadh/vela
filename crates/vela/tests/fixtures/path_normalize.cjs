// Every short path of these pieces, through what normalizes: a hash for each start, then of all.
const path = require('path');
const { createHash } = require('crypto');
const parts = ['', '/', '//', '.', '..', '...', 'a', '.a', 'a.', '\\', 'C:', '\u{20ac}', 'h\u{e9}', '..a'];
const all = createHash('sha256');
let n = 0;
for (const a of parts) for (const b of parts) {
  const line = [];
  for (const c of parts) for (const d of parts) {
    const p = a + b + c + d, q = [a, b, c, d].join('/');
    for (const { normalize, join, resolve, relative } of [path.posix, path.win32]) {
      line.push(normalize(p), normalize(q), join(a, b, c, d), resolve('/root/x', p), relative('/root/' + p, '/' + q));
      n += 5;
    }
  }
  all.update(line.join('\n'));
  console.log(JSON.stringify([a, b]), createHash('sha256').update(line.join('\n')).digest('hex').slice(0, 12));
}
console.log(n, all.digest('hex'));
const long = '/a/quite/long/path/that/is/normal/already/index.js';
console.log(path.normalize(long) === long, path.resolve(long, '..', 'x/./y//z/'), path.normalize(long + '/'), path.normalize('') + path.normalize('/') + path.normalize('./'));
for (const bad of [undefined, 1, null, {}]) try { path.normalize(bad); } catch (e) { console.log(e.code, e.message); }
