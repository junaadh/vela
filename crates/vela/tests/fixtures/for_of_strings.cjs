// for...of over strings of every kind, and what a program does to their iteration.
const wide = 'żółw', pairs = 'a\u{1f600}b' + String.fromCharCode(0xd83d), long = 'latin caf\xe9 '.repeat(30);
const texts = { empty: '', one: 'x', short: 'abc', nul: 'a\x00b', latin: 'caf\xe9', wide, pairs, long, built: ['q', 'r', 's'].join('') + 'tuvwxyz', part: long.slice(3, 60), narrowed: (wide + 'abc').slice(4) };
for (const [name, text] of Object.entries(texts)) {
  const seen = [];
  for (const c of text) seen.push(c);
  console.log(name, seen.length, seen.map((c) => c.codePointAt(0).toString(16)).join(' ').slice(0, 80), seen.join('') === text, seen.every((c, i) => c === [...text][i]));
}
function walk(text) {
  let out = '';
  outer: for (const c of text) {
    if (c === 'b') continue;
    for (const d of text) if (d === 'c' && c === 'c') break outer; else if (d === 'b') break;
    out += c;
  }
  return out;
}
console.log(walk('abab'), walk('aabcd'), walk('żabcd'), walk('dcba'));
const kept = [];
for (const c of 'xyz') kept.push(() => c);
console.log(kept.map((f) => f()).join());
let c0;
for (c0 of 'end');
console.log(c0);
for (const { length } of 'ab') console.log(length);
const holder = {};
for (holder.at of 'pq') console.log(holder.at);
let grown = 'ab';
for (const c of grown) if (grown.length < 8) grown += c + c;
console.log(grown);
function* each(text) { for (const c of text) yield c; }
console.log([...each('gen')].join('|'));
(async () => { let s = ''; for (const c of 'later') { await null; s = c + s; } console.log(s); after(); })();
function first(text) { for (const c of text) return c; }
console.log(first('return'), first(''), first(wide));
try { for (const c of 'throw') { if (c === 'r') throw new Error('at ' + c); } } catch (e) { console.log(e.message); }
for (const c of new String('box')) console.log(c);
for (const bad of [5, null, undefined, true, Symbol('s')]) { try { for (const c of bad); } catch (e) { console.log(e.name); } }

const parts = [true, false, null, undefined, 0, -0, 1.5, NaN, 1e21, 'text', '', wide, 'long enough not to be short', 12n, [1, [2]]];
let joined = 0;
for (const a of parts) for (const b of parts) { const t = `${a}-${b}${a}`; if (t !== String(a).concat('-', String(b), String(a))) console.log('wrong', t); joined += t.length; }
console.log(joined, `${true}${null}`, `${undefined}`, 'a' + true + null + undefined, false + 'x', `${'x'.repeat(90)}${undefined}`.length);
try { `${true}${Symbol('s')}`; } catch (e) { console.log(e.name); }

function after() {
  const proto = Object.getPrototypeOf(''[Symbol.iterator]()), { next } = proto;
  let calls = 0;
  proto.next = function () { calls++; return next.call(this); };
  for (const c of 'abc');
  console.log('patched next', calls);
  proto.next = next;
  proto.return = function () { console.log('return called'); return {}; };
  for (const c of 'abc') break;
  delete proto.return;
  const own = String.prototype[Symbol.iterator];
  String.prototype[Symbol.iterator] = function () { return ['own'].values(); };
  for (const c of 'abc') console.log(c);
  String.prototype[Symbol.iterator] = own;
  for (const c of 'ok') { console.log(c); if (c === 'o') String.prototype[Symbol.iterator] = () => { throw 1; }; }
}
