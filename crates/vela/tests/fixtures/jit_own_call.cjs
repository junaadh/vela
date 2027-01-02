const J = Object.prototype.hasOwnProperty, out = [];
const sym = Symbol('s');
class C { x = 1; m() {} static y = 2 }
const keys = ['a', 'length', '0', '1', 'x', 'm', 'y', 'toString', '__proto__', sym, 7];
const subjects = () => [{ a: 1, x: undefined }, [1, , 3], 'ab', 5, new C(), C, new Uint8Array(1), new Proxy({ a: 1 }, { getOwnPropertyDescriptor: (t, k) => (out.push('trap ' + String(k)), Reflect.getOwnPropertyDescriptor(t, k)) }), Object.create({ a: 1 }), new String('hi'), { [sym]: 1, 7: 'n' }];
function ask(o, k) { return J.call(o, k) ? 1 : 0; }
for (let round = 0; round < 1500; round++) {
  const row = subjects().map(o => keys.map(k => ask(o, k)).join(''));
  if (round % 500 === 0) out.push(row.join(' '));
  else out.length = Math.min(out.length, 200);
}
for (const bad of [null, undefined]) try { ask(bad, 'a'); out.push('no'); } catch (e) { out.push(e.constructor.name + ' ' + e.message); }
const d = { p: 1, q: 2 };
for (let i = 0; i < 3000; i++) { if (i === 2000) delete d.p; if (i === 2500) d.p = 0; if (i % 500 === 0) out.push(ask(d, 'p') + '' + ask(d, 'q') + J.call(d, 'z')); }
// Another `call`, and another method through the same site.
const odd = { call: (o, k) => 'own ' + k };
for (const f of [J, odd, Object.prototype.propertyIsEnumerable, J]) for (let i = 0; i < 2; i++) out.push(String(f.call({ a: 1 }, 'a')));
console.log(out.join('\n'));
