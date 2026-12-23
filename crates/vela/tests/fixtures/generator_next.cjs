// Generator.prototype.next entered without its own frame. Synchronous; compare with
// generator_next.node.txt (Node v26.12.1).
'use strict';
const out = (label, f) => {
  try { console.log(label, JSON.stringify(f())); }
  catch (e) { console.log(label, 'throws', e.constructor.name, e.message.replace(/#<\w+>|\[?[\w ]+\]?\.prototype\./g, '_ ')); }
};
function* g(a) { const x = yield a; const y = yield x; return [x, y]; }
out('plain', () => { const it = g(1); return [it.next('lost'), it.next(2), it.next(3), it.next(4)]; });
out('loop', () => { const r = []; for (const v of g(5)) r.push(v); return r; });
out('call', () => [g(1).next.call(g(7)), Reflect.apply(g(1).next, g(8), []), g(1).next.bind(g(9))()]);
out('temporary', () => g({ k: 1 }).next.call(g({ k: 2 })));
out('running', () => { let it; function* s() { it.next(); } it = s(); return it.next(); });
out('after throw', () => { function* t() { yield 1; throw new RangeError('boom'); } const it = t(); it.next(); try { it.next(); } catch (e) { return [e.message, it.next()]; } });
out('catch in caller', () => { function* t() { throw 1; } let n = 0; for (let i = 0; i < 3; i++) { try { t().next(); } catch (e) { n += e; } } return n; });
out('bad receiver', () => g().next.call({}));
out('async generator receiver', () => g().next.call((async function* () {})()));
out('promise receiver', () => g().next.call((async () => {})()));
out('new', () => new (g().next)());
out('nested', () => { function* outer() { for (const v of g(1)) { yield* g(v); } } return [...outer()]; });
out('deep', () => { function* r(n) { if (n) { const it = r(n - 1); yield it.next().value; } else yield 0; } return r(100).next(); });
out('stack', () => { function* t() { yield new Error('here').stack.split('\n')[1].trim().split(' ')[1]; } return t().next(); });
out('patched', () => { const P = Object.getPrototypeOf(g.prototype); const next = P.next; let n = 0; P.next = function (v) { n++; return next.call(this, v); }; const r = []; for (const v of g(1)) r.push(v); P.next = next; return [n, r]; });
