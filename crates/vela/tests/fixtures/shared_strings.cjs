// Long strings made of each other, in every order: none may change when another grows over
// the room beside it. Prints a hash of all of them at the end of each round.
const { createHash } = require('node:crypto');
let seed = Number(process.argv[2] ?? 1);
const rounds = Number(process.argv[3] ?? 6), steps = 250;
const rnd = (n) => { seed = (Math.imul(seed, 1103515245) + 12345) >>> 0; return (seed >>> 8) % n; };
const pick = (list) => list[rnd(list.length)];
const small = () => pick(['', 'a', '<', rnd(1000), 'xyz'.repeat(rnd(40)), '\u{e9}', rnd(12) ? '-' : '\u{20ac}', null, true]);
for (let round = 0; round < rounds; round++) {
  const all = [];
  const seen = [];
  const add = (s) => { all.push(s); seen.push([s.length, s.charCodeAt(0), s.charCodeAt(s.length >> 1), s.charCodeAt(s.length - 1)].join()); };
  for (let i = 0; i < 4; i++) add(pick(['q', 'ab', '\u{e9}', '\u{3b1}']).repeat(1000 + rnd(90000)));
  for (let i = 0; i < steps; i++) {
    const s = rnd(3) ? all[all.length - 1] : pick(all), t = pick(all);
    if (s.length > 400000) { add(s.slice(rnd(300000), 300000 + rnd(100000))); continue; }
    switch (rnd(12)) {
      case 0: add(s + small()); break;
      case 1: add(small() + s); break;
      case 2: add(`${small()}${s}${small()}`); break;
      case 3: add(`${small()}${small()}${s}${small()}${small()}`); break;
      case 4: add(`${s}${small()}${t}`); break;
      case 5: add(`${small()}${s}${s}${small()}`); break;
      case 6: add(s.slice(rnd(s.length), s.length)); break;
      case 7: add(`[${s.slice(0, rnd(s.length))}]`); break;
      case 8: add(`${small()}${t.slice(0, 70000)}${s}`); break;
      case 9: { let u = s; for (let k = 0; k < 6; k++) u = `{${k}${u}${small()}}`; add(u); add(s); break; }
      case 10: { const u = `(${s})`, v = `[${s}]`; add(u); add(v); add(`${u}${v}`.slice(0, 200000)); break; }
      default: add([small(), s, small()].join('')); break;
    }
    if (all.length > 40) { all.splice(0, 10); seen.splice(0, 10); }
  }
  const hash = createHash('sha256');
  let changed = 0;
  all.forEach((s, i) => {
    hash.update(s + '\n');
    if (seen[i] !== [s.length, s.charCodeAt(0), s.charCodeAt(s.length >> 1), s.charCodeAt(s.length - 1)].join()) changed++;
  });
  console.log(round, all.length, changed, hash.digest('hex').slice(0, 16));
}
