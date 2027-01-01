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
