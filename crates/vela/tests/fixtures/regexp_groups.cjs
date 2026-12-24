// Random patterns with repeated groups, lookbehinds, backreferences and halves of pairs.
// Arguments as those of regexp_runs.cjs. Prints a hash of the matches for every 50.
const { createHash } = require('crypto');
let seed = +(process.argv[2] ?? 1), rounds = +(process.argv[3] ?? 1500);
const rnd = (n) => { seed = (Math.imul(seed, 1103515245) + 12345) >>> 0; return (seed >>> 8) % n; };
const pick = (list) => list[rnd(list.length)];
const chars = ['a', 'b', '-', ':', '\\[', '\\]', '/', '\u{e9}', '\u{20ac}', 'K'];
const classes = ['[^\\s:]', '[^\\s"\'\\[\\]]', '\\w', '[ab]', '[a-z-]', '.', '\\S', '[^a]', '[\\s\\S]', '[^\\w]', '[\u{e9}\u{20ac}a]', '\\D'];
let loops = 0, groups = 0;
// Few loops and none in another: no pattern takes for ever, in any engine.
const face = String.fromCodePoint(0x1f600);
const many = () => loops++ < 3 ? pick(['', '?', '*', '+', '??', '*?', '{1,2}', '{2}', '{0,2}?']) : '';
const loop = () => pick(classes) + (loops++ < 3 ? pick(['+', '*', '+', '*', '{1,}', '{2,}', '{0,3}', '+?', '*?', '']) : '');
const atom = (deep) => {
  const kind = rnd(deep > 2 ? 5 : 11);
  if (kind < 3) return loop() + (rnd(2) ? pick(chars) : '');
  if (kind < 5) return pick(chars);
  if (kind < 7) return '(?:' + alt(deep + 1) + ')' + many();
  if (kind < 9) { groups++; return '(' + alt(deep + 1) + ')' + many(); }
  if (kind === 9) return pick(['(?=', '(?!', '(?<=', '(?<!']) + alt(deep + 1) + ')';
  return groups > 0 ? '\\' + (1 + rnd(groups)) : pick(['^', '$', '\\b']);
};
const seq = (deep) => Array.from({ length: 1 + rnd(deep ? 2 : 3) }, () => atom(deep)).join('');
const alt = (deep) => Array.from({ length: 1 + rnd(deep ? 2 : 3) }, () => seq(deep)).join('|');
const text = () => { let s = ''; const units = ['a', 'b', '-', ':', '[', ']', '/', ' ', '\u{e9}', '\u{20ac}', 'k', 'K', '\n']; units.push(face, face, face[0], face[1]); const few = Array.from({ length: 1 + rnd(4) }, () => pick(units)); const size = 2 + rnd(9); while (s.length < size) s += rnd(5) ? pick(few) : pick(units); return s; };
chars.push(face, face[0]);
let hash = createHash('sha256'), found = 0;
for (let i = 1; i <= rounds; i++) {
  groups = loops = 0;
  const source = alt(0), flags = 'g' + pick(['', '', 'i', 's', 'm', 'u', 'u', 'iu']);
  let re;
  try { re = new RegExp(source, flags); } catch { hash.update('bad'); continue; }
  for (let t = 0; t < 4; t++) {
    const s = text();
    const all = [...s.matchAll(re)].map((m) => [m.index, ...m]);
    found += all.length;
    const line = JSON.stringify([source, flags, s, all, s.match(re), s.replace(re, '<$1>')]);
    if (process.argv[4]) console.log(line);
    hash.update(line);
  }
  if (i % 50 === 0) { console.log(i, found, hash.digest('hex').slice(0, 16)); hash = createHash('sha256'); }
}
