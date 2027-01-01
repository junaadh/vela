// A generator whose first frame is inside a run that a host function began: getters in a spread, a write
// that sloppy code ignores, and the text of an error each have to find that frame.
const { DatabaseSync } = require('node:sqlite');
const frozen = Object.freeze({ x: 1 }), source = { get a() { return 5; }, b: 6 }, out = [];
function* all(first) {
  const kept = first;
  const copy = { ...source };
  yield [kept, copy.a, copy.b];
  frozen.x = 2;
  yield [kept, frozen.x];
  const nothing = undefined;
  try { nothing.name; } catch (error) { yield [kept, error.message]; }
  const o = { get g() { return kept + 'g'; } };
  yield [kept, o.g];
  try { Map(); } catch (error) { yield [kept, error.message]; }
}
const db = new DatabaseSync(':memory:');
db.function('f', x => { const pad = [1, 2, 3].map(v => v + x); for (const v of all('kept' + x)) out.push(v); return pad.length; });
function deep(n, a, b, c) { return n ? deep(n - 1, a, b, c) : db.prepare('select f(1) as r').get().r; }
out.push(deep(6, 1, 2, 3));
console.log(JSON.stringify(out));

// Native functions called from code that stays where it is: what they give, what they throw and where the
// stack has it, JavaScript they call, and the ways of `call`, `apply` and `bind` to them.
{
const b = new Uint8Array([0,97,115,109,1,0,0,0,1,7,1,96,2,127,127,1,127,2,11,1,3,101,110,118,3,108,111,103,0,0,3,3,2,0,0,7,14,2,4,98,97,99,107,0,1,3,100,105,118,0,2,10,18,2,8,0,32,0,32,1,16,0,11,7,0,32,0,32,1,109,11]);
let deepen = 0;
const { back, div } = new WebAssembly.Instance(new WebAssembly.Module(b), { env: { log(a, n) {
  if (n === 7) throw new RangeError('seven ' + a);
  if (n === 11 && deepen++ < 3) return deeper(200);
  return a + n;
} } }).exports;
// So that the registers are somewhere else when the caller goes on.
function deeper(n) { return n ? deeper(n - 1) + 0 : 1; }
const db2 = new DatabaseSync(':memory:');
db2.function('js', (x) => { if (x === 13n || x === 13) throw new TypeError('thirteen'); return [x, x].map((v) => Number(v) + 1)[1]; });
const one = db2.prepare('select js(?) as r');
const where = (error) => error.stack.split('\n').filter((line) => line.includes('jit_host_runs')).map((line) => line.replace(/.*:(\d+):(\d+)\)?$/, '$1:$2')).slice(0, 2);
const seen = [];
function hot(i, x) {
  let sum = x;
  const kept = { i };
  sum += back(i, i % 5);
  try { sum += back(i, i % 12); } catch (error) { seen.push(error.message, where(error)); }
  try { sum += one.get(i % 20).r; } catch (error) { seen.push(error.message, where(error)); }
  sum += back.call(null, 1, 2) + back.apply(null, [2, 3]) + back.bind(null, 3)(4);
  try { div(1, i % 9 ? 1 : 0); } catch (error) { seen.push(error.constructor.name, where(error)); }
  return sum + kept.i - i;
}
let total = 0;
for (let i = 0; i < 300; i++) total = hot(i, total);
console.log(total, seen.length, JSON.stringify(seen.slice(0, 12)), JSON.stringify(seen.slice(-6)));
function uncaught(i) { return back(i, i === 150 ? 7 : 1); }
try { for (let i = 0; i < 300; i++) uncaught(i); } catch (error) { console.log(error.message, JSON.stringify(where(error))); }
function made() { return new back(1, 2); }
try { made(); } catch (error) { console.log(error.constructor.name); }
}
