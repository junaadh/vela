// Spreading generators and iterators: what is read, and when bodies run.
const lines = [];
{
const console = { log: (...parts) => lines.push(parts.map(String).join(' ')) };
const show = (n, f) => { try { console.log(n, JSON.stringify(f())); } catch (e) { console.log(n, e.name, e.message); } }; let reads = 0; const mk = (k, x) => ({ [Symbol.iterator]() { let i = 0; const f = () => ({ done: i++ > 2, value: i }); return { get next() { reads++; return x === undefined ? f : x; } }; } });
show('spread', () => [...mk()]); show('reads', () => reads); reads = 0; show('pattern', () => { const [a, b] = mk(); return [a, b, reads]; }); reads = 0; show('rest', () => { const [a, ...b] = mk(); return [a, b, reads]; }); show('call', () => Math.max(...mk())); 
function* g() { const got = yield 1; yield got; try { yield* [5, 6]; } finally { yield 'f'; } return 9; } show('g', () => [...g()]); show('part', () => { const it = g(); it.next(); return [...it]; }); show('twice', () => { const it = g(); return [[...it], [...it]]; }); let self; function* re() { yield 1; yield [...self]; } show('re', () => { self = re(); return [...self]; }); show('after re', () => [...self]); function* th() { yield 1; throw new RangeError('x'); } show('th', () => { const it = th(); try { [...it]; } catch (e) { return [e.message, [...it]]; } }); function* patch() { yield 1; Object.getPrototypeOf(g.prototype).next = () => ({ done: true }); yield 2; yield 3; } const pn = Object.getPrototypeOf(g.prototype).next; show('patch', () => [...patch()]); show('patched', () => [...g()]); Object.getPrototypeOf(g.prototype).next = pn; function* gc() { for (let i = 0; i < 50000; i++) yield { i, s: 'text ' + i }; } show('gc', () => { const a = [...gc()]; let n = 0; for (const x of a) n += x.i + x.s.length; return [a.length, n]; }); function* inner() { const x = [...g()]; yield x; yield* g(); } show('inner', () => [...inner()]);

for (const [n, next] of [['none', undefined], ['null', null], ['5', 5]]) try { [...{ [Symbol.iterator]: () => ({ next }) }]; } catch (e) { console.log(n, e.name); }
}
module.exports = lines.join('\n').trimEnd();
