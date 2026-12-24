// Calls of what bind makes, warm and cold, with more and fewer arguments than parameters.
'use strict';
const show = (f) => { try { return JSON.stringify(f()) ?? 'undefined'; } catch (e) { return e.name + ': ' + e.message; } };
const self = { tag: 'self' };
function none() { return [this && this.tag]; }
function two(a, b) { return [this && this.tag, a, b]; }
function rest(a, ...more) { return [this && this.tag, a, more]; }
function args(a) { return [arguments.length, ...arguments]; }
function dflt(a, b = 'b', c = a) { return [a, b, c]; }
function captured(a, b) { return [() => [a, b, this.tag]].map((f) => f()); }
function* gen(a, b) { yield a; yield b; }
class C { constructor(a, b) { this.a = a; this.b = b; this.nt = new.target === C; } }
class D extends C { constructor(...x) { super(...x); this.d = 1; } }
function sloppy() { return Function('return typeof this')(); }
const arrow = (a, b, c) => [a, b, c];
for (let round = 0; round < 3; round++) {
  for (const f of [none, two, rest, args, dflt, captured, arrow, C, D, sloppy, (a) => [...gen.bind(null, a)(2)]]) {
    for (const bound of [[], [1], [1, 2], [1, 2, 3, 4]]) {
      const b = f.bind(self, ...bound), bb = b.bind({ tag: 'other' }, 'x');
      console.log(f.name, bound.length, show(() => b()), show(() => b('p')), show(() => b('p', 'q', 'r')), show(() => bb('p')), show(() => [b.name, b.length, bb.name, bb.length, 'prototype' in b]),
        show(() => new b('n')), show(() => new b('n') instanceof b));
    }
  }
}
const o = { m: two.bind(self, 1), get g() { return two.bind(this, 2); }, tag: 'o' };
console.log(show(() => o.m(5)), show(() => o.g(6)), show(() => o.m.call({ tag: 'no' }, 7)), show(() => o.m.apply(null, [8, 9])), show(() => [1, 2].map(two.bind(self, 'i'))));
const named = two.bind(self); Object.defineProperty(named, 'name', { value: 'mine' }); console.log(named.name, named.bind().name, show(() => named(1, 2)));
const frozen = Object.freeze(two.bind(self, 1)); console.log(show(() => frozen(2)), Object.isFrozen(frozen));
const extra = two.bind(self, 1); extra.x = 1; delete extra.length; console.log(show(() => extra(2)), extra.bind(null, 3).length, Object.getOwnPropertyNames(extra));
const deep = [two]; for (let i = 0; i < 50; i++) deep.push(deep[i].bind(self, i)); console.log(show(() => deep[50]()));
function thrower(a) { throw new Error('at ' + a); } const tb = thrower.bind(null, 1);
for (let i = 0; i < 3; i++) try { tb(); } catch (e) { console.log(e.message, e.stack.split('\n').length > 2, /thrower/.test(e.stack)); }
let depth = 0; const again = function () { depth++; loop(); }, loop = again.bind(null); try { loop(); } catch (e) { console.log(e.name, depth > 1000); }
let made = 0; class E { constructor() { made++; } } class F extends E { constructor() { const f = () => super(); f(); } } for (let i = 0; i < 5; i++) new F(); console.log(made);
class G { constructor(x) { if (x > 0) return new G(x - 1); this.x = x; } } for (let i = 0; i < 4; i++) console.log(show(() => new G(i)));
class H extends Object { constructor() { } } for (let i = 0; i < 3; i++) console.log(show(() => new H()), show(() => C()), show(() => C.bind()()));
const words = ['', 'a', 'h\u{e9}', '\u{20ac}', 'abcdefgh', 'q'.repeat(15), 'r'.repeat(16), 's'.repeat(17), 't'.repeat(33)];
for (const a of [...words, -0, 0, 7, 1.5, NaN, null, undefined, true, 12n, 1e21]) console.log(words.map((w) => (a + w) + '|' + (w + a)).join(','));
for (const w of words) console.log([-20, -17, -2, -1, 0, 1, 2, 16, 40, -2147483648].map((i) => w.slice(i) + '|' + w.slice(0, i) + '|' + w.slice(1, i)).join());
