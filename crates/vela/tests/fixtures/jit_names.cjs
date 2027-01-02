// A trace names a method by what it was called on, after the slot that had it was last read.
class Other { constructor(n) { this.n = n; } }
const list = { seen: 0, add(p) { this.seen++; return p.tail.end; } };
class Pile { constructor() { this.seen = 0; } add(p) { this.seen++; return boom(p); } }
function boom(p) { try { if (p.bad) throw new Error('bad'); } finally { p.n = 1; } return 1; }
const pile = new Pile(), held = { pile, list };
const one = p => { const r = list.add(p); return r + 1; };
const two = p => { const r = held.pile.add(p); return r + 1; };
const three = p => { const r = two(p); return r + 1; };
// Leaves its own values all over the frames that come next.
function scrub(n) { const a = new Other(n), b = a, c = a, d = a, e = a, f = a, g = a, h = a, i = a, j = a; return n === 0 ? a.n + b.n + c.n + d.n + e.n + f.n + g.n + h.n + i.n + j.n : scrub(n - 1) + a.n + j.n; }
const names = e => e.stack.split('\n').slice(1, 5).map(l => l.trim().split(' ')[1]).filter(l => !l.includes('/') && !l.includes('<')).join(' ');
const good = { tail: { end: 1 }, bad: false, n: 0 }, bad1 = { tail: null, bad: false, n: 0 }, bad2 = { tail: { end: 1 }, bad: true, n: 0 };
const all = {};
for (const [name, f, bad] of [['one', p => one(p), bad1], ['two', p => two(p), bad2], ['three', p => three(p), bad2]]) {
  for (let round = 0; round < 40; round++) {
    for (let i = 0; i < 3000; i++) f(good);
    scrub(8);
    let seen; try { f(bad); } catch (e) { seen = name + ': ' + names(e); }
    all[seen] = (all[seen] ?? 0) + 1;
  }
}
for (const key in all) console.log(key, all[key]);
