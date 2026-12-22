// JSON.stringify with a property list, and toJSON.
const lines = [];
{
const console = { log: (...parts) => lines.push(parts.map(String).join(' ')) };
const show = (label, v) => console.log(label, v === undefined ? '<u>' : v);
const err = (label, f) => { try { show(label, f()); } catch (e) { console.log(label, 'threw', e.constructor.name, e.message.split('\n')[0]); } };
const J = JSON.stringify;
const o = { b: 2, a: 1, c: { a: 3, z: 4, b: [{ a: 5, q: 6 }, 7, 'x', null, undefined, [ { b: 8, c: 9 } ]] }, 1: 'one', 0: 'zero', d: undefined };
for (const list of [['a'], [], ['b', 'a'], ['c', 'b', 'a'], ['a', 'a', 'b', 'a'], [1, '1', 0, -0, '0'], ['c', 'a', 'z', 'q', 'd', 'missing'], [1.5, NaN, Infinity, -1, 1e21, 'length'], ['b', 'c', 'a', 'z', 'q', 1, 0]]) {
  show('list ' + J(list), J(o, list));
  show('indent', J(o, list, 2));
  show('tab', J(o, list, '\t'));
}
show('array top', J([o, [o], 1], ['a']));
show('array own keys', J({ x: [1, 2, 3] }, ['x', '0', 'length']));
show('primitives', [J(1, ['a']), J('s', ['a']), J(null, []), J(true, ['a']), J(undefined, ['a']), J(Symbol(), ['a']), J(() => 1, ['a']), J(NaN, ['a'])].join(' '));
err('bigint', () => J(1n, ['a']));
err('bigint inside', () => J({ a: 1n }, ['a']));
show('unlisted bigint', J({ a: 1, b: 1n }, ['a']));
show('unlisted fn', J({ a: 1, b() {}, s: Symbol() }, ['a', 'b', 's']));

// escapes and two-byte keys
const wide = String.fromCharCode(0x3b1), lone = String.fromCharCode(0xd800), q = 'a"b' + String.fromCharCode(10);
show('keys', J({ [wide]: wide, [lone]: lone, [q]: q, '': 0 }, [q, wide, lone, '']));
show('built key', J({ abc: 1 }, ['a' + 'bc']));

// inherited keys
show('proto names', J({ a: 1 }, ['__proto__', 'constructor', 'toString', 'hasOwnProperty', 'a']));
show('own proto name', J(JSON.parse('{"__proto__": 5, "constructor": 6}'), ['__proto__', 'constructor']));
Object.prototype.inherited = 'yes'; show('inherited', J([{ a: 1 }, { inherited: 'own' }, Object.create(null)], ['inherited', 'a'])); delete Object.prototype.inherited;
Object.defineProperty(Object.prototype, 'got', { get() { return 'getter'; }, configurable: true }); show('inherited getter', J({ a: 1 }, ['got', 'a'])); delete Object.prototype.got;
const bare = Object.create(null); bare.a = 1; show('null proto', J(bare, ['a', 'toString']));
const child = Object.create({ a: 'from parent' }); child.b = 2; show('custom proto', J(child, ['a', 'b']));
class K { constructor() { this.a = 1; } get g() { return 'g'; } }
show('class', J(new K(), ['a', 'g']));

// descriptors
const d = {}; Object.defineProperty(d, 'hidden', { value: 1, enumerable: false }); d.seen = 2;
show('non enumerable', J(d, ['hidden', 'seen']));
let reads = 0; const g = { get a() { reads++; return reads; }, b: 1 };
show('getter', J(g, ['a', 'b']) + ' ' + reads);
show('getter unlisted', J(g, ['b']) + ' ' + reads);
show('frozen', J(Object.freeze({ a: 1, b: 2 }), Object.freeze(['b'])));
show('symbol key', J({ a: 1, [Symbol('s')]: 2 }, ['a']));
show('dates', J({ a: new Date(0), b: [new Date(NaN)] }, ['a', 'b']));
show('raw', J({ a: JSON.rawJSON('1e1000') }, ['a']));
show('boxed values', J({ a: new Number(1), b: new String('s'), c: new Boolean(false) }, ['a', 'b', 'c']));
const boxedPlain = new Number(7); Object.setPrototypeOf(boxedPlain, Object.prototype); show('boxed other proto', J({ a: boxedPlain }, ['a']));
show('map proxy', J({ a: new Map(), b: new Proxy({ a: 1, c: 2 }, {}), c: new Proxy([1], {}) }, ['a', 'b', 'c']));

// lists that stay with the library
const holes = ['a', , 'b']; show('holes', J({ a: 1, b: 2 }, holes));
Array.prototype[1] = 'c'; show('holes proto', J({ a: 1, b: 2, c: 3 }, holes)); delete Array.prototype[1];
show('boxed list', J({ a: 1, 2: 3, b: 4 }, [new String('a'), new Number(2)]));
show('mixed list', J({ a: 1, null: 2, true: 3, undefined: 4 }, ['a', null, true, undefined, {}, ['a']]));
show('proxy list', J({ a: 1, b: 2 }, new Proxy(['b'], {})));
const log = [];
const gl = ['a', 'b']; Object.defineProperty(gl, 0, { get() { log.push('item'); return 'b'; } }); show('getter list', J({ a: 1, b: 2 }, gl) + ' ' + log.splice(0));
const ex = ['a']; ex.extra = 1; show('list extra', J({ a: 1, b: 2 }, ex));
const many = Array.from({ length: 100 }, (_, i) => 'k' + i); show('long list', J({ k99: 1, k0: 2, x: 3 }, many));
show('object replacer', J({ a: 1 }, { 0: 'b', length: 1 }));
show('number replacer', J({ a: 1 }, 5));
const cyc = { a: 1 }; cyc.self = cyc;
show('cycle unlisted', J(cyc, ['a']));
err('cycle', () => J(cyc, ['self']));
let deep = { a: 1 }; for (let i = 0; i < 100; i++) deep = { a: deep }; show('deep', J(deep, ['a']).length);

// toJSON
show('tojson', J({ toJSON() { return 1; } }));
show('tojson results', [J({ toJSON() { return 's'; } }), J({ toJSON() {} }), J({ toJSON() { return null; } }), J({ toJSON() { return NaN; } }), J({ toJSON() { return Symbol(); } }), J({ toJSON() { return () => 1; } }), J({ toJSON() { return true; } })].map(String).join(' '));
show('tojson object', J({ toJSON() { return { a: [1, { toJSON: () => 2 }] }; } }));
let calls = 0; const self = { a: 1, toJSON(k) { calls++; log.push([k, this === self, arguments.length]); return this; } };
show('tojson self', J(self) + ' ' + calls + ' ' + J(log.splice(0)));
show('tojson boxed', J({ toJSON() { return new Number(3); } }));
show('tojson result not again', J({ toJSON() { return { toJSON() { return 'twice'; }, a: 1 }; } }));
show('tojson in list', J({ a: { toJSON(k) { return k + '!'; } }, b: { a: 1, toJSON() { return { a: 2, c: 3 }; } } }, ['a', 'b']));
show('tojson top list', J({ toJSON() { return { a: 1, b: 2 }; } }, ['b']));
show('tojson array', J(Object.assign([1, 2], { toJSON() { return 'arr'; } })));
const tg = { get toJSON() { log.push('get'); return function () { log.push('call'); return 5; }; } };
show('tojson getter', J(tg) + ' ' + log.splice(0));
err('tojson throws', () => J({ toJSON() { throw new RangeError('no'); } }));
err('tojson bigint', () => J({ toJSON() { return 1n; } }));
err('bigint plain', () => J(5n));
BigInt.prototype.toJSON = function () { log.push(typeof this); return String(this); }; show('bigint toJSON', J(5n) + J({ a: 6n }) + ' ' + log.splice(0));
err('bigint toJSON returns bigint', () => J({ toJSON() { return 1n; } }));
delete BigInt.prototype.toJSON;
show('own wrapper key', J(1, function (k, v) { log.push([k, Object.keys(this), this[''] === 1]); return v; }) + J(log.splice(0)));
const order = [];
const list = ['a']; Object.defineProperty(list, 0, { get() { order.push('list'); return 'a'; } });
const space = new Number(2); space.valueOf = () => { order.push('space'); return 2; };
show('order', J({ get toJSON() { order.push('get'); return () => { order.push('call'); return { a: 1 }; }; } }, list, space) + ' ' + order);
order.length = 0; show('order2', J({ toJSON() { order.push('call'); return 1; } }, undefined, space) + ' ' + order);

// patched Array.prototype.toJSON / Object.prototype.toJSON
Object.prototype.toJSON = function () { return 'all'; };
show('object toJSON', J({ a: 1 }, ['a']) + J([1], ['a']) + J(1));
delete Object.prototype.toJSON;
Array.prototype.toJSON = function () { return 'arr'; };
show('array toJSON', J({ a: [1] }, ['a']));
delete Array.prototype.toJSON;

let total = 0; for (let i = 0; i < 20000; i++) total += J({ a: i, b: 'x' + i, c: [i] }, ['a', 'c', 'i' + (i % 50)]).length + J({ toJSON() { return i; } }).length;
show('churn', total);
}
module.exports = lines.join('\n').trimEnd();
