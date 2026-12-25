'use strict';
// `?.` in every place: what it gives, what it evaluates, and what it throws.
const log = (...args) => console.log(...args);
const seen = [];
const at = (name, value) => (seen.push(name), value);
const trace = (name, f) => {
  seen.length = 0;
  let result;
  try { result = f(); } catch (error) { result = `${error.name}: ${error.message}`; }
  log(name, result, seen.join(' '));
};
const full = { b: { c: { d: 1, zero: 0, nil: null, f(x) { return [this === full.b.c, x]; } } }, f(x) { return [this === full, x]; } };

for (const [kind, a] of Object.entries({ full, null: null, undefined: undefined, zero: 0, empty: '', no: false, part: { b: null } })) {
  log(kind);
  trace('value', () => a?.b?.c?.d);
  trace('rest', () => a?.b.c.d);
  trace('late', () => a?.b?.c.d);
  trace('key', () => a?.[at('k', 'b')]?.[at('l', 'c')]);
  trace('call', () => a?.f?.(at('arg', 2)));
  trace('method', () => a?.b?.c?.f(at('arg', 3)));
  trace('keyed method', () => a?.b?.c?.[at('m', 'f')]?.(at('arg', 4)));
  trace('grouped', () => (a?.b).c);
  trace('grouped call', () => (a?.f)(at('arg', 5)));
  trace('if', () => { if (a?.b?.c) return 'yes'; return 'no'; });
  trace('not', () => { if (!a?.b?.c?.zero) return 'yes'; else return 'no'; });
  trace('and', () => (a?.b?.c && at('right', 'and')));
  trace('or', () => (a?.b?.c?.zero || at('right', 'or')));
  trace('if and', () => { if (a?.b && at('mid', true) && a?.b?.c?.d) return 'yes'; return 'no'; });
  trace('if or', () => { if (a?.b?.c?.zero || at('mid', false) || a?.b) return 'yes'; return 'no'; });
  trace('cond', () => (a?.b?.c?.d ? 'yes' : 'no'));
  trace('nullish', () => a?.b?.c?.d ?? at('right', 'default'));
  trace('nullish value', () => a?.b?.c?.nil ?? at('right', 'default'));
  trace('nullish kept', () => a?.b?.c?.zero ?? at('right', 'default'));
  trace('nullish nested', () => a?.b?.x ?? a?.b?.c?.d ?? at('right', 'default'));
  trace('while', () => { let n = 0, o = a; while (o?.b) { o = o.b; n++; } return n; });
  trace('for', () => { let n = 0; for (let o = a; o?.b?.c; o = o.b) n++; return n; });
  trace('do', () => { let n = 0; do n++; while (n < 3 && a?.b); return n; });
  trace('statement', () => { a?.f?.(at('arg', 6)); a?.b?.c; return seen.length; });
  trace('typeof', () => typeof a?.b?.c);
  trace('compare', () => [a?.b === undefined, a?.b == null, a?.b?.c?.d > 0]);
  trace('template', () => `${a?.b?.c?.d}`);
  trace('spread', () => [...(a?.b?.c?.f(1) ?? [])].length);
}

// Values that are already there stay as they were on both ways.
function kept(a, x) { return [x, x + 1, a?.b?.c?.d, x * 2, a?.b ?? x, x]; }
log(kept(full, 5)[4] === full.b, kept(null, 5), kept({ b: 0 }, 5));
function typed(o, n) { let s = 0; for (let i = 0; i < n; i++) s += o?.v ?? i; return s; }
log(typed({ v: 2 }, 10), typed(null, 10), typed({ v: 'x' }, 2), typed({}, 4));

// delete
const holder = () => ({ a: 1, b: { c: 2, d: { e: 3 } } });
{
  let o = holder(); log(delete o?.a, o);
  o = holder(); log(delete o?.b.c, o); o = holder(); log(delete o?.b?.d?.e, o); o = holder(); log(delete o?.[at('k', 'a')], o);
  o = null; log(delete o?.a, delete o?.a.b.c, delete o?.[at('unread', 'a')], seen.includes('unread'));
  trace('delete frozen', () => delete Object.freeze({ a: 1 })?.a);
  trace('delete call', () => delete full?.f(1));
  trace('delete deep', () => { const p = { b: null }; return delete p?.b.c; });
}

// Names, private members, `super`, generators, async functions.
log((null?.x ?? (() => {})).name === '', (() => { const named = full?.none ?? function () {}; return named.name; })());
class Priv {
  #p = { q: 7 }; #m() { return this.#p.q; }
  static read(o) { return [o?.#p?.q, o?.#m(), o?.#p.q]; }
}
log(Priv.read(new Priv()), Priv.read(null));
class Base { get v() { return null; } m() { return { n: 8 }; } }
class Derived extends Base { m() { return [super.v?.x, super.m?.()?.n, super.none?.()]; } }
log(new Derived().m());
function* gen(a) { const r = a?.f?.(yield 1) ?? (yield 2); if (a?.[yield 3]) yield 'found'; return r; }
for (const a of [full, null]) { const g = gen(a), out = []; let step = g.next(); while (!step.done) { out.push(step.value); step = g.next('b'); } log(out, step.value); }
(async () => {
  for (const a of [full, null]) {
    log(await a?.f?.(await 9), (await a?.b)?.c?.d ?? (await 'later'));
    if (a?.b?.c?.f(await 1)) log('truthy'); else log('falsy');
  }
  try { await full?.none(); } catch (error) { log(error.name, error.stack.split('\n')[1].match(/:(\d+:\d+)\)?$/)[1]); }
  try { full?.b.none.x; } catch (error) { log(error.message, error.stack.split('\n')[1].match(/:(\d+:\d+)\)?$/)[1]); }
  try { if (full?.b.none.x) log('no'); } catch (error) { log(error.message, error.stack.split('\n')[1].match(/:(\d+:\d+)\)?$/)[1]); }
})();
log(eval('null?.x'), eval('({ b: { c: 4 } })?.b?.c'));

// Parentheses around what is called: it is still called with its object.
{
  const o = { n: 1, f(...args) { return [this === o, args.length]; }, get g() { return this.f; }, deep: null }, key = 'f', other = 'no';
  log((o.f)(), ((o.f))(1), (o[key])(1, 2), (o?.f)(), (o?.[key])(1), (o.f)(...[1, 2]), (o?.f)(...[1]), (o.g)());
  log((o.f)`a${1}`, (o?.f)`a`, ((o[key]))``);
  log((0, o.f)()[0], (o.f || 0)()[0], (true && o.f)()[0]);
  class Q { #m() { return this.n; } n = 3; static s(q) { return [(q.#m)(), (q?.#m)()]; } }
  log(Q.s(new Q()));
  class R extends Q { m() { return (super.toString)() === String(this); } }
  log(new R().m());
  const fails = (f) => { try { f(); log('no error'); } catch (e) { log(e.name, e.message, e.stack.split('\n')[1].match(/:(\d+:\d+)\)?$/)[1]); } };
  fails(() => (o.none)());
  fails(() => (o?.none)());
  fails(() => (o.deep?.f)());
  fails(() => (o.deep.f)());
  fails(() => (o[other])(1));
  // What a promise or a module calls is called with nothing.
  Promise.resolve(1).then(function () { log(this); }).finally(function () { log(this); });
  queueMicrotask(function () { log(this); });
}
