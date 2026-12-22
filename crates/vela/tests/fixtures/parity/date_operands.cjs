// Dates as operands: subclasses, patched methods and mixed kinds.
const lines = [];
{
const console = { log: (...parts) => lines.push(parts.map(String).join(' ')) };
const show = (label, v) => console.log(label, JSON.stringify(v, (k, x) => typeof x === 'bigint' ? x + 'n' : typeof x === 'number' && !Number.isFinite(x) ? String(x) : x));
const err = (label, f) => { try { show(label, f()); } catch (e) { console.log(label, 'threw', e.constructor.name, e.message); } };
const ops = (a, b) => [a - b, a * b, a / b, a % b, a ** 0.5, a < b, a <= b, a > b, a >= b, a & b, a | b, a ^ b, a << 1, a >> 1, a >>> 1];
const unary = (d) => { let i = d, j = d, k = d, l = d; return [-d, ~d, +d, Number(d), i++, i, ++j, k--, k, --l]; };
// fused compare-and-branch
const branches = (a, b) => { let out = ''; if (a < b) out += '<'; else out += '.'; if (a <= b) out += '='; else out += '.'; if (a > b) out += '>'; else out += '.'; if (a >= b) out += '='; else out += '.'; return out; };
const all = (label, a, b) => { err(label + ' ops', () => ops(a, b)); err(label + ' branch', () => branches(a, b)); err(label + ' unary', () => unary(a)); };

const d1 = new Date(1000), d2 = new Date(5000), bad = new Date(NaN), zero = new Date(0), neg = new Date(-86400000);
for (const [name, a, b] of [['plain', d2, d1], ['same', d1, d1], ['invalid', bad, d1], ['invalid right', d1, bad], ['zero', zero, neg], ['num left', 7000, d1], ['num right', d2, 3], ['string', d1, '5'], ['string word', d1, 'abc'], ['bool', d1, true], ['null', d1, null], ['undefined', d1, undefined], ['object', d2, { valueOf: () => 2 }], ['array', d2, [3]]]) all(name, a, b);
show('plus and eq', [d1 + 1 === String(d1) + '1', d1 + d2 === String(d1) + String(d2), d1 == d1, d1 == d2, d1 == String(d1), d1 == 1000, d1 != 1000, d1 === d1]);
err('bigint sub', () => d1 - 1n);
err('bigint right', () => 1n * d1);
err('bigint less', () => [d1 < 1001n, d1 > 999n, d1 <= 1000n, 1000n >= d1, bad < 1n]);
err('symbol left', () => Symbol('s') - d1);
err('symbol right', () => d1 - Symbol('s'));
err('symbol less', () => Symbol('s') < d1);
err('symbol greater', () => d1 > Symbol('s'));
let loop = 0; for (let i = 0; i < 20000; i++) loop += new Date(i + 5) - new Date(i); show('loop', loop);
let t = 0; for (let d = new Date(0); d < d1; d++) { t++; if (t > 3) break; } show('inc loop', t);
d1.setTime(2000); show('after setTime', [d2 - d1, +d1]); d1.setTime(1000);

// objects that are not plain
class D extends Date {} show('subclass', ops(new D(9), d1));
class V extends Date { valueOf() { return 42; } } all('subclass valueOf', new V(9), d1);
const log = [];
const own = new Date(1000); own.valueOf = () => { log.push('own'); return 7; }; show('own valueOf', [own - d1, d2 - own, own < d1, +own, Number(own), log.splice(0).length]);
delete own.valueOf; show('own removed', [own - d1, log.splice(0).length]);
const tp = new Date(1000); Object.defineProperty(tp, Symbol.toPrimitive, { value: (h) => { log.push(h); return 3; } }); show('own toPrimitive', [tp - d1, tp * 2, tp + 1, +tp, Number(tp), log.splice(0)]);
const ts = new Date(1000); ts.toString = () => 'ts'; show('own toString', [ts - 0, ts + 1]);
const extra = new Date(1000); extra.tag = 1; show('extra prop', [extra - d1, +extra]);
show('frozen', [Object.freeze(new Date(8000)) - d1]);
const bare = new Date(1000); Object.setPrototypeOf(bare, null); err('null proto sub', () => bare - d1); err('null proto unary', () => +bare); err('null proto number', () => Number(bare));
const other = new Date(1000); Object.setPrototypeOf(other, { valueOf: () => 11 }); show('other proto', [other - d1, +other, Number(other)]);
const fake = Object.create(Date.prototype); err('fake', () => fake - d1); err('fake number', () => Number(fake));
err('proxy', () => new Proxy(d1, {}) - 0);
err('proxy plus', () => +new Proxy(new Date(1), { get(t, k) { log.push(String(k)); const v = Reflect.get(t, k); return typeof v === 'function' ? v.bind(t) : v; } })); show('proxy log', log.splice(0));

// order with a user object, which may patch Date before the date converts
const realValueOf = Date.prototype.valueOf;
const patching = { valueOf() { log.push('a'); Date.prototype.valueOf = function () { log.push('b'); return 100; }; return 500; } };
show('patch in left', [patching - d1, log.splice(0)]); show('still patched', [d2 - d1, log.splice(0)]); Date.prototype.valueOf = realValueOf;
show('patch in right', [d1 - patching, log.splice(0)]); Date.prototype.valueOf = realValueOf; show('restored', [d2 - d1, +d2, log.splice(0)]);
const selfish = new Date(1000); selfish.valueOf = function () { log.push('once'); delete this.valueOf; return 1; };
show('self removing', [selfish - d1, selfish - d1, log.splice(0)]);
const selfish2 = new Date(1000); selfish2.valueOf = function () { delete this.valueOf; return 4000; };
show('self removing in loop', Array.from({ length: 3 }, () => selfish2 - d1));

// patched prototypes
Date.prototype.valueOf = function () { log.push('v'); return 1; }; show('proto valueOf', [d2 - d1, d2 < d1, -d2, Number(d2), d2 + 1 === String(d2) + '1', log.splice(0).length]);
Date.prototype.valueOf = realValueOf; show('proto restored', [d2 - d1, Number(d2), log.splice(0).length]);
Date.prototype.valueOf = () => ({}); err('valueOf object', () => [d2 - 0 === d2 - 0, +d2]); Date.prototype.valueOf = realValueOf;
Object.defineProperty(Date.prototype, 'valueOf', { get() { log.push('get'); return () => 2; }, configurable: true }); show('valueOf getter', [d2 - d1, log.splice(0)]);
Object.defineProperty(Date.prototype, 'valueOf', { value: realValueOf, writable: true, configurable: true }); show('getter restored', [d2 - d1]);
const realTp = Date.prototype[Symbol.toPrimitive];
Object.defineProperty(Date.prototype, Symbol.toPrimitive, { value: (h) => { log.push(h); return 5; }, configurable: true }); show('proto toPrimitive', [d2 - d1, +d2, Number(d2), d2 + 1, log.splice(0)]);
Object.defineProperty(Date.prototype, Symbol.toPrimitive, { value: realTp, configurable: true }); show('toPrimitive restored', [d2 - d1, Number(d2)]);
delete Date.prototype[Symbol.toPrimitive]; show('no toPrimitive', [d2 - d1, d2 + 1 === 5001, +d2]);
Object.prototype[Symbol.toPrimitive] = () => 9; show('object toPrimitive', [d2 - d1, +d2, Number(d2)]); delete Object.prototype[Symbol.toPrimitive];
Object.defineProperty(Date.prototype, Symbol.toPrimitive, { value: realTp, configurable: true });
delete Date.prototype.valueOf; err('no valueOf', () => [String(+d2) === 'NaN', d2 - d1 === d2 - d1]); Object.prototype.valueOf = ((o) => function () { return this instanceof Date ? 77 : o.call(this); })(Object.prototype.valueOf); show('object valueOf', [+d2, d2 - d1]);
Date.prototype.valueOf = realValueOf; show('end', [d2 - d1, Number(d2), +bad]);
Date.prototype.extra = 1; show('proto extended', [d2 - d1, +d2]);
}
module.exports = lines.join('\n').trimEnd();
