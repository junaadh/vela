'use strict';
// Stack lines are remembered by where they are: the same place at other depths, other
// places, code made while running, limits, and async parts.
const out = [];
const show = (e) => out.push(String(e.stack).split('\n').filter((l, i) => i === 0 || l.includes('stack_lines.cjs') || l.includes('<anonymous>') && l.includes('eval'))
  .map(l => l.replace(/\(?[^ (]*[\\/]stack_lines\.cjs/g, 'FILE').replace(/\)$/, '')).join('|'));
const make = (m) => new Error(m);
function deep(n) { return n === 0 ? make('deep') : deep(n - 1); }
for (let i = 0; i < 3; i++) { show(make('a' + i)); show(deep(i)); try { null.x; } catch (e) { show(e); } }
show(make('other place')); show(new TypeError('here')); show((() => new RangeError('arrow'))());
class Q extends Error { constructor(m) { super(m); this.name = 'Q'; } static of() { return new Q('static'); } get g() { return new Q('getter'); } }
show(new Q('x')); show(Q.of()); show(new Q('y').g); show([1].map(function mapped() { return new Q('in map'); })[0]);
const limit = Error.stackTraceLimit;
for (const n of [0, 1, 2, limit]) { Error.stackTraceLimit = n; show(deep(4)); show(deep(4)); }
const holder = {}; function outer() { inner(); } function inner() { Error.captureStackTrace(holder, inner); } outer(); show(holder); outer(); show(holder);
const fs = [1, 2].map(n => new Function('make', '\n'.repeat(n) + 'return make("made" + ' + n + ')')); for (let i = 0; i < 2; i++) for (const f of fs) out.push(f(make).message);
let caught = 0; const same = new Set(); for (let i = 0; i < 5000; i++) { try { throw new Error('é' + (i % 2)); } catch (e) { caught++; same.add(e.stack); } } out.push(caught + ' ' + same.size);
const e1 = make('é'), e2 = make('é'); e2.message = 'later'; show(e1); show(e2); out.push(String(e1.stack === e2.stack));
module.exports = out.join('\n');
