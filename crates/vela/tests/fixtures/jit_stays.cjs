// What hot code does itself: methods that only store, `for...of` over what is no array, `typeof`,
// truth and `==`, and `RegExp`s with `y`. Each runs often enough to be compiled, and then meets
// what it was not compiled for.
const out = [];
const say = (...all) => out.push(all.join(' '));
const face = String.fromCodePoint(0x1F600), lone = String.fromCharCode(0xD800);

class Tokens {
  constructor() { this.last = null; this.count = 0; }
  update(previous) { this.last = previous; }
  none(previous) {}
  finish(type) { const previous = this.last; this.update(type); this.none(previous); return previous; }
}
class Seen extends Tokens {
  set last(value) { this.count = (this.count || 0) + 1; this.kept = value; }
  get last() { return this.kept; }
}
function finishes(tokens, n) {
  let text = '';
  for (let i = 0; i < n; i++) text = tokens.finish(i & 7);
  return text + ' ' + tokens.last + ' ' + tokens.count;
}
say(finishes(new Tokens(), 100000), finishes(new Seen(), 100000));
const frozen = Object.freeze(new Tokens());
try { say(finishes(frozen, 100)); } catch (e) { say(e.constructor.name, frozen.last, frozen.count); }
class Put { put(v) { 'use strict'; this.x = v; } }
try { const f = new Put(); for (let i = 0; i < 20000; i++) f.put(i); Object.freeze(f); f.put(1); say('stored', f.x); } catch (e) { say(e.constructor.name); }

function split(string, sep) {
  const parts = [];
  let current = '';
  for (const letter of string) {
    if (letter === sep) { parts.push(current.trim()); current = ''; } else current += letter;
  }
  parts.push(current.trim());
  return parts.join('|');
}
const line = ('a b, c,d , e' + face + 'f,' + lone + ',g').repeat(20);
for (let i = 0; i < 400; i++) split(line, ',');
say(split(line, ','));
say(split(['x', ',', 'y'], ','), split(new Set(['s', ',', 't']), ','), split('', ','));
say(split((function* () { yield 'g'; yield ','; yield 'h'; })(), ','));
try { split(12, ','); } catch (e) { say(e.constructor.name); }

class Class {}
const values = [0, -0, 1, -1, 0.5, NaN, Infinity, '', 'a', '0', 'false', 'a longer string than that', 'x'.repeat(40).slice(40), 'abcdefghij'.slice(3, 3), 0n, 1n, -(2n ** 70n), true, false, null, undefined,
  {}, [], [0], Class, Math.max, () => 1, Class.bind(null), new Proxy(Class, {}), new Proxy(function () {}, {}), new Proxy({}, {}), Symbol('s'), Symbol(), new Uint8Array(2), new Number(0), new String(''), /a/, Object.create(null), Map];
function kinds(v) {
  let s = '';
  if (typeof v === 'number') s += 'n';
  if (typeof v === 'string') s += 's';
  if (typeof v === 'boolean') s += 'b';
  if (typeof v === 'object') s += 'o';
  if (typeof v === 'function') s += 'f';
  if (typeof v === 'undefined') s += 'u';
  if (typeof v === 'symbol') s += 'y';
  if (typeof v === 'bigint') s += 'i';
  if (typeof v !== 'object') s += '!';
  if (v) s += '+'; else s += '-';
  s += !v ? '0' : '1';
  return s;
}
for (let i = 0; i < 3000; i++) kinds(i), kinds('a'), kinds({});
say(values.map(kinds).join(' '));
for (let i = 0; i < 300; i++) for (const v of values) kinds(v);
say(values.map(kinds).join(' '));

function loose(a, b) { let n = 0; if (a == b) n += 1; if (a != b) n += 2; return n; }
for (let i = 0; i < 20000; i++) loose('ab', i & 1 ? 'ab' : 'cd');
const some = ['', 'ab', 'cd', 'abc', 'a longer string than that', ['a longer', 'string than that'].join(' '), '1', 1, 1.0, 0, -0, NaN, '0', null, undefined, true, false, 1n, '[object Object]', 'a,b', values[21], values[22], Math.max];
say(some.map(a => some.map(b => loose(a, b)).join('')).join(' '));
let converted = 0;
const converts = { valueOf() { converted++; return 1; } };
for (let i = 0; i < 100; i++) loose(converts, 1), loose(converts, converts), loose(converts, null);
say(converted, loose(converts, '1'), converted);

function sticky(re, text, from) {
  re.lastIndex = from;
  const tested = re.test(text), after = re.lastIndex;
  re.lastIndex = from;
  const m = re.exec(text);
  return [tested, after, m && m.index, m && m.join(','), re.lastIndex, RegExp.$1, RegExp.lastMatch].join(':');
}
const patterns = [/ab/y, /(a)(b+)/y, /^ab/y, /ab$/y, /(x|a)b/y, /[a-z]+\d/y, /a*/y, /(?:[^\S\n]|\/\*.*?\*\/)*/y, /AB/iy, /\bab/y, /(?<=c)ab/y, /a.b/uy, /(a)b/gy, /ab/dy, /(?<first>a)b/y];
const texts = ['ab', 'abab', 'xxabbbcab', 'cab', '', 'a1 /* c */  b', face + 'ab', 'a'.repeat(100) + 'b'];
for (let i = 0; i < 300; i++) for (const re of patterns) sticky(re, 'xxabab', i % 7);
for (const re of patterns) say(texts.map(t => [0, 1, 2, 3, t.length, t.length + 1, -5, 1.5, NaN].map(from => sticky(re, t, from)).join(' ')).join(' / '));
say('ababxab'.match(/ab/y)[0], String('ababxab'.match(/ab/gy)), String('xab'.match(/ab/y)), 'ababxab'.replace(/ab/gy, '_'), String('abab'.split(/b/y)), 'xab'.search(/ab/y));
const held = /ab/y;
Object.defineProperty(held, 'lastIndex', { writable: false });
try { for (let i = 0; i < 100; i++) held.test('ab'); say('no error'); } catch (e) { say(e.constructor.name); }

console.log(out.join('\n'));
