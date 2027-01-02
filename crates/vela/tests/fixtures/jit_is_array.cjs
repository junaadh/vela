const out = [];
const isArray = Array.isArray;
const revoked = Proxy.revocable([], {}); revoked.revoke();
const values = [[], [1], {}, null, undefined, 0, -0, 1.5, 'a', true, Symbol('s'), 1n, () => 0, class {}, Array.prototype, new Proxy([], {}), new Proxy({}, {}), new (class extends Array {})(), new Uint8Array(1), Object.create(Array.prototype), Array];
function ask(x) { return Array.isArray(x) ? 1 : 0; }
function aliased(x) { return isArray(x); }
function loop(list, n) { let c = 0; for (let i = 0; i < n; i++) c += Array.isArray(list[i % list.length]) ? 1 : 0; return c; }
for (let round = 0; round < 3000; round++) {
  const row = values.map(ask).join('') + values.map(aliased).map(Number).join('');
  if (round % 1000 === 0) out.push(row);
}
out.push(loop(values, 100000), loop([[], 1, 'x', []], 100000));
try { ask(revoked.proxy); out.push('no'); } catch (e) { out.push(e.constructor.name, e.message, e.stack.split('\n')[1].replace(/.*:(\d+):(\d+).*/, '$1:$2')); }
// Another function under the same name, then the built-in again.
const real = Array.isArray;
for (let i = 0; i < 6000; i++) { if (i === 2000) Array.isArray = x => 'own ' + typeof x; if (i === 4000) Array.isArray = real; const got = Array.isArray(i % 2 ? [] : i); if (i % 999 === 0) out.push(String(got)); }
console.log(out.join('\n'));
