// Each built-in iterator's next on what it is not for.
const lines = [];
{
const console = { log: (...parts) => lines.push(parts.map(String).join(' ')) };
const lines = []; const print = (...a) => lines.push(a.map(String).join(' '));
const its = { arr: () => [1].values(), str: () => 'a'[Symbol.iterator](), map: () => new Map([[1, 2]]).values(), set: () => new Set([1]).values(), re: () => 'a'.matchAll(/a/g) }; for (const [n, mk] of Object.entries(its)) { const N = mk().next; for (const [k, v] of Object.entries({ obj: {}, num: 1, nul: null, und: undefined, inh: Object.create(mk()), ...Object.fromEntries(Object.entries(its).map(([a, b]) => ['it_' + a, b()])) })) { try { const r = N.call(v); print(n, k, r.done, String(r.value)); } catch (e) { print(n, k, e.name, e.message); } } } for (const h of [() => Iterator.prototype.toArray.call(Object.create([1, 2].values())), () => [...Iterator.prototype.map.call({ next: [].values().next }, (x) => x)], () => [...{ [Symbol.iterator]() { return Object.create([1].values()); } }]]) { try { print(String(h())); } catch (e) { print(e.name, e.message); } }
module.exports = lines.join('\n');
}
module.exports = lines.join('\n').trimEnd();
