const out = [];
function take(a) { return a.pop(); }
function drain(n) { const a = []; for (let i = 0; i < n; i++) a.push(i, 'x' + i); let s = 0, t = ''; while (a.length) { const v = a.pop(); if (typeof v === 'number') s += v; else t = v; } return s + t; }
const proto = [1, , 3]; Object.setPrototypeOf(proto, null);
class Sub extends Array { pop() { return 'own'; } }
class Bare extends Array {}
const makers = [() => [1, 2], () => [], () => [1, , ], () => Object.freeze([1]), () => Object.seal([1]), () => [undefined, null], () => new Array(3), () => Sub.from([1]), () => Bare.from([4, 5]), () => ({ pop: () => 'object' }), () => Object.assign([1, 2], { pop: function () { return 'mine ' + this.length; } }), () => Object.assign([7], { extra: 1 }), () => Object.defineProperty([1, 2], 'length', { writable: false })];
for (let round = 0; round < 3000; round++) {
  const row = makers.map(make => { const a = make(); try { return String(take(a)) + ':' + a.length; } catch (e) { return e.constructor.name + ' ' + e.message; } });
  if (round % 1000 === 0) out.push(row.join(' | '));
}
out.push(drain(20000));
try { take(undefined); } catch (e) { out.push(e.constructor.name, e.message, e.stack.split('\n')[1].replace(/.*:(\d+):(\d+).*/, '$1:$2')); }
try { take({}); } catch (e) { out.push(e.message, e.stack.split('\n')[1].replace(/.*:(\d+):(\d+).*/, '$1:$2')); }
Array.prototype[1] = 'inherited';
for (let i = 0; i < 3; i++) { const a = [0, , ]; out.push(String(take(a)), String(a.length)); }
delete Array.prototype[1];
const real = Array.prototype.pop;
for (let i = 0; i < 6000; i++) { if (i === 2000) Array.prototype.pop = function () { return 'replaced'; }; if (i === 4000) Array.prototype.pop = real; const got = take([i]); if (i % 999 === 0) out.push(String(got)); }
console.log(out.join('\n'));
