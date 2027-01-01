'use strict';
const out = [];
const run = (name, f, ...sets) => { for (let r = 0; r < 4000; r++) for (const a of sets) { let v; try { v = f(...a); } catch (e) { v = e.name + ': ' + e.message; } if (r === 0 || r === 3999) out.push(name + ' ' + String(v)); } };
function sw(x) { switch (x) { case 0: return 'zero'; case 1: return 'one'; case 2: return 'two'; case 3: return 'three'; case 65: return 'A'; case -1: return 'minus'; default: return 'other'; } }
run('switch', sw, [0], [-0], [1.0], [4 / 2], [2.5], [NaN], [Infinity], [2 ** 32 + 1], [-1], ['1'], [null], [true], [1n], ['A'.charCodeAt(0)]);
run('charswitch', (s, i) => sw(s.charCodeAt(i)), ['A', 0], ['A', 5]);
class L { constructor() { this.length = 7; } get() { return this.length; } }
class M { get length() { return 9; } get() { return this.length; } }
const len = x => x.length;
run('length', len, [new L()], [new M()], [[1, 2]], ['abc'], [{}], [Object.create({ length: 3 })], [function (a, b) {}], [new Uint8Array(4)], [null], [5], [[, , ,]], [new Proxy({ length: 1 }, {})], ['x'.repeat(50) + 'y']);
run('own', o => o.get(), [new L()], [new M()]);
const eq = (a, b) => (a == b) + ' ' + (a != b), o1 = {}, v = { valueOf() { return 3; } };
run('loose', eq, ['a', 'a'], ['1', 1], [o1, o1], [o1, {}], [null, undefined], [null, 0], ['', 0], [true, 1], [true, '1'], [v, 3], [3, v], [1n, 1], ['1', 1n], [NaN, NaN], [Symbol.iterator, Symbol.iterator], [[1], 1], [eq, 'x'], [1.5, '1.5'], [o1, null]);
const forin = o => { let s = ''; for (const k in o) { if (k === 'del') delete o.gone; s += k; } return s; };
run('forin', o => forin(o()), [() => ({ a: 1, b: 2 })], [() => ({ del: 1, gone: 2, c: 3 })], [() => [1, 2, 3]], [() => Object.create({ up: 1 }, { x: { value: 1, enumerable: true } })], [() => 'ab'], [() => null]);
const set = new Set([1, 'b', 3]), map = new Map([[1, 'x'], ['k', 2]]);
run('forof', s => { let t = ''; for (const x of s) t += String(x) + ';'; return t; }, [set], [map], ['h\u{1F600}i'], [[1, , 3]], [map.keys()], [new Uint8Array(3)]);
run('grow', () => { const s = new Set([1, 2]); let n = 0; for (const x of s) { if (n < 6) s.add(n + 10); s.delete(1); n++; } return n; }, []);
const node = Object.assign([1, 2, 3], { pos: 1, end: 2 }), odd = Object.assign([1, 2], { [Symbol.iterator]: function* () { yield 'mine'; } });
const spread = a => { const [x, y] = a; let n = ''; for (const e of a) n += e; return [x, y, ...a].join() + n; };
run('nodearray', spread, [node], [odd], [[1, , 3]], [[]]);
globalThis.loose = 1; run('free', () => { globalThis.loose++; return typeof loose + (loose > 0) + Math.max(1, 2) + parseInt('12'); }, []);
run('unbound', () => nothing, []);
function host() {} run('fnprop', (f, x) => { f.errors = x; f['two'] = x; return f.errors + f.two + f.name + f.length; }, [host, 1], [host, 'z']);
run('fnname', f => { f.name = 'q'; return f.name; }, [host]);
run('setindex', (a, k, x) => { a[k] = x; return JSON.stringify(a); }, [[], 'k', 1], [{}, 1, 2], [Object.freeze([1]), 0, 2], [Object.freeze({}), 'a', 1], [new Uint8Array(2), 1, 300], [new Uint8Array(2), 0, { valueOf() { return 7; } }], [{ set z(v) { this.got = v; } }, 'z', 4], [null, 'a', 1], [[1, 2], 'length', 1]);
const exp = {}; let inner = 5; Object.defineProperty(exp, 'val', { enumerable: true, get: function () { return inner; } }); Object.defineProperty(exp, 'fn', { enumerable: true, get: function () { return host2; } }); function host2(a) { return a + inner; }
run('getter', () => { inner++; return typeof exp.val + typeof exp.fn(1) + (exp.fn(1) - exp.val); }, []);
run('tdz', () => { const e = {}; Object.defineProperty(e, 'late', { get: function () { return late; } }); const r = e.late; let late = 1; return r; }, []);
// `===` of strings however each is held: constants, those of another file or `eval`, made ones short
// and long, a byte a unit and two; and of what is no string.
const texts = ['', 'a', 'ab', 'abcde', 'abcdef', 'default', '[object Object]', '[object Array]', 'number', 'object', 'MemberExpression', 'MemberExpressioN', 'h' + String.fromCodePoint(0x1f600), String.fromCodePoint(0x100), 'x'.repeat(40)];
const held = texts.concat(texts.map(t => ('_' + t).slice(1)), texts.map(t => [...t].join('')), texts.map(t => eval(JSON.stringify(t))), texts.map(t => JSON.parse(JSON.stringify(t))), [undefined, null, 0, -0, 1, 1.5, 2 / 2, NaN, true, 1n, 2n ** 70n, 2n ** 70n, {}, out, eq, Symbol.iterator, 'default', 'MemberExpression', 'abcdef']);
const strict = (a, b) => a === b, differ = (a, b) => a !== b;
const matrix = f => { let s = ''; for (const a of held) for (const b of held) s += f(a, b) ? 1 : 0; return s; };
const first = matrix(strict), not = matrix(differ);
for (let r = 0; r < 20; r++) if (matrix(strict) !== first || matrix(differ) !== not) out.push('strict differs in round ' + r);
let wrong = 0, at = 0;
for (const a of held) for (const b of held) { const same = typeof a === typeof b && (typeof a === 'string' ? a.length === b.length && !(a < b) && !(b < a) : Object.is(a, b) ? !Number.isNaN(a) : a === 0 && b === 0); if (first[at] !== (same ? '1' : '0') || not[at] === first[at]) wrong++; at++; }
out.push('strict ' + held.length + ' wrong ' + wrong + ' ' + [...first].filter(x => x === '1').length);
const named = t => [t === 'MemberExpression', t === 'default', t === 'abcdef', t === 'a', t === '', t === '[object Array]', t !== 'object'].map(Number).join('');
for (let r = 0; r < 200; r++) held.forEach(named);
out.push(held.map(named).join());
// Floats in whole functions, and the built-ins that their code does itself.
const show = n => Array.isArray(n) ? n.map(show).join() : Object.is(n, -0) ? '-0' : String(n);
const odds = [0, -0, 1, -3, NaN, Infinity, -Infinity, 1.5, -1.5, -0.25, 2147483647, -2147483648, 4294967296.5, 1e300, '3', 'x', null, undefined, true, [2], { valueOf() { return 7; } }];
const pairs = odds.flatMap(x => odds.map(y => [x, y]));
const over = (name, f) => { let line; for (let r = 0; r < 30; r++) line = pairs.map(([x, y]) => f(x, y)).join(';'); out.push(name + ' ' + line); };
over('math', (x, y) => show([Math.min(x, y), Math.max(x, y), Math.floor(x), Math.ceil(x), Math.trunc(x), Math.sqrt(x), Math.abs(x)]));
over('floats', (x, y) => show([x + y, x - y, x * y, x / y, x / 2, x * 0.5 - y, x < y, x <= y, x > y, x >= y, x / y | 0]));
run('floatindex', (a, n) => show([a[n / 2], a[Math.floor(n / 3)]]), [[1, 2, 3], 4], [[1, 2, 3], 3], [[1, 2, 3], -0], [{ 1.5: 'k', 2: 'o' }, 3]);
const own = { sqrt: x => x + 1, floor: Math.sqrt, push(v) { return 'mine' + v; } };
run('likes', o => show([o.sqrt(16), o.floor(16), o.push(1)]), [own], [{ sqrt: Math.sqrt, floor: Math.floor, push: x => x }], [Math.max === null ? own : { sqrt: Math.abs, floor: Math.ceil, push: Math.trunc }]);
const pushed = (a, x) => { const n = a.push(x); return n + ':' + a.length + ':' + a[n - 1]; };
run('push', (x, f) => { const a = [1]; pushed(a, x); if (f) f(a); return pushed(a, x); }, [2], [2.5], [3, Object.freeze], [3, Object.preventExtensions], [4, Object.seal]);
const root = x => Math.sqrt(x), sqrt = Math.sqrt;
run('replaced', k => { if (k === 2000) Math.sqrt = () => 'other'; if (k === 3000) Math.sqrt = sqrt; return root(16); }, ...Array.from({ length: 4 }, (_, i) => [i * 1000]));
console.log(out.join('\n'));
