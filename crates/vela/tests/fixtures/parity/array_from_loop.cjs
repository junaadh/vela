// Array.from(array, f): what f sees when the array changes, and stacks.
const lines = [];
{
const console = { log: (...parts) => lines.push(parts.map(String).join(' ')) };
const out = []; const show = (n, f) => { try { out.push(n + ' ' + JSON.stringify(f())); } catch (e) { out.push(n + ' ' + e.name + ' ' + e.stack.split('\n').slice(1, 4).map((l) => l.trim().split(' (')[0].replace(/ \/.*/, '')).join('|')); } };
show('plain', () => Array.from([1, 2, 3], (x, i, ...r) => [x, i, r.length])); show('this', () => Array.from([1], function () { return this.a; }, { a: 5 }));
show('grow', () => { const a = [1, 2, 3]; return Array.from(a, (x) => { if (a.length < 8) a.push(x * 2); return x; }); }); show('grow far', () => { const a = [1]; return Array.from(a, (x) => { if (a.length < 300) a.push(x + 1); return x; }).length; });
show('shrink', () => { const a = [1, 2, 3, 4]; return Array.from(a, (x) => { a.length = 2; return x; }); }); show('pop', () => { const a = [1, 2, 3, 4]; return Array.from(a, (x) => { a.pop(); return x; }); });
show('hole', () => Array.from([1, , 3], (x) => String(x))); show('hole made', () => { const a = [1, 2, 3]; return Array.from(a, (x) => { delete a[1]; return String(x); }); }); show('getter', () => { const a = [1, 2, 3]; return Array.from(a, (x, i) => { if (!i) Object.defineProperty(a, 1, { get() { return 'got'; } }); return x; }); });
show('empty', () => Array.from([], () => 1)); show('throw', () => Array.from([1, 2], (x) => { if (x > 1) throw new Error('no'); })); show('builtin', () => Array.from(['1', '2', '3'], Number)); show('string', () => Array.from([1, 2], String)); show('parseInt', () => Array.from(['10', '10', '10'], parseInt));
show('sub', () => { class B extends Array {} const r = B.from([1, 2], (x) => x + 1); return [r instanceof B, r.length]; }); show('nested', () => Array.from([[1, 2], [3]], (x) => Array.from(x, (y) => y * 2))); show('reads', () => { const a = [1, 2]; const r = Array.from(a, (x) => x); r.push(9); return [a, r, Object.getOwnPropertyDescriptor(r, 0)]; });
show('iter', () => { const a = [1, 2]; a[Symbol.iterator] = function* () { yield 7; }; return Array.from(a, (x) => x + 1); }); const next = Object.getPrototypeOf([][Symbol.iterator]()).next; show('cached next', () => Array.from([1, 2, 3], (x) => { Object.getPrototypeOf([][Symbol.iterator]()).next = () => ({ done: true }); return x; })); Object.getPrototypeOf([][Symbol.iterator]()).next = next; show('len like', () => Array.from({ length: 3 }, (_, i) => i * i)); show('gc', () => { let n = 0; for (const s of Array.from(Array.from({ length: 20000 }, (_, i) => i), (i) => 'text number ' + i)) n += s.length; return n; });
for (const bad of [null, undefined]) try { Array.from(bad); } catch (e) { out.push(e.name + ' ' + e.message); }
console.log(out.join('\n'));
}
module.exports = lines.join('\n').trimEnd();
