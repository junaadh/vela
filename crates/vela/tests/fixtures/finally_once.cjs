// A `finally` is one piece of code, whichever way its `try` is left: five nested levels, left
// from each of them by falling out, `return`, `break`, `continue` and `throw`.
const vm = require('node:vm');
const show = (name, value) => console.log(name, value);

function nested(at, how, log) {
  let round = 0;
  outer: for (;;) {
    if (round++ === 2) return 'rounds';
    inner: for (const x of ['x', 'y']) {
      try {
        log.push(1 + x);
        if (at === 1) { if (how === 'return') return 'r1'; if (how === 'break') break outer; if (how === 'next') continue inner; if (how === 'throw') throw new Error('t1'); }
        try {
          if (at === 2) { if (how === 'return') return 'r2'; if (how === 'break') break outer; if (how === 'next') continue outer; if (how === 'throw') throw new Error('t2'); }
          try {
            if (at === 3) { if (how === 'return') return 'r3'; if (how === 'break') break inner; if (how === 'next') continue inner; if (how === 'throw') throw new Error('t3'); }
            try {
              if (at === 4) { if (how === 'return') return 'r4'; if (how === 'break') break outer; if (how === 'next') continue outer; if (how === 'throw') throw new Error('t4'); }
              try {
                if (at === 5) { if (how === 'return') return 'r5'; if (how === 'break') break inner; if (how === 'next') continue inner; if (how === 'throw') throw new Error('t5'); }
                log.push('in');
              } finally {
                log.push('f5');
                for (const y of [1, 2]) { if (y === 2) break; log.push(y); }
              }
            } catch (error) {
              log.push('c4 ' + error.message);
              if (how === 'throw' && x === 'y') throw new Error('again');
            } finally {
              log.push('f4');
              try { log.push('t'); } finally { log.push('f'); }
            }
          } finally {
            log.push('f3');
          }
        } catch (error) {
          log.push('c2 ' + error.message);
          return 'caught';
        } finally {
          log.push('f2');
        }
      } finally {
        log.push('f1');
      }
      log.push('next');
    }
    log.push('round');
  }
  return 'out';
}
for (const how of ['fall', 'return', 'break', 'next', 'throw']) {
  for (let at = 1; at <= 5; at++) {
    const log = [];
    let result;
    try { result = nested(at, how, log); } catch (error) { result = 'threw ' + error.message; }
    show(how + at, result + ' ' + log.join());
  }
}

// What a finally does itself, and what is left of what it interrupts.
const tries = {
  returnOver() { try { return 1; } finally { return 2; } },
  returnOverThrow() { try { throw new Error('gone'); } finally { return 2; } },
  // The return in the inner try is given up: the first one goes on.
  givenUp() { try { return 'first'; } finally { out: { try { return 'second'; } finally { break out; } } } },
  throwGivenUp() { try { throw 'first'; } finally { out: { try { throw 'second'; } finally { break out; } } } },
  throwOver() { try { throw 'first'; } finally { throw 'second'; } },
  valueFirst() { let n = 1; try { return n; } finally { n = 2; } },
  object() { const o = { n: 1 }; try { return o; } finally { o.n = 2; } },
  closures() { const all = []; for (let i = 0; i < 3; i++) { try { if (i === 1) continue; all.push(() => i); } finally { let j = i * 10; all.push(() => j); } } return all.map((f) => f()); },
  loop() { let n = 0; for (let i = 0; i < 5; i++) { try { if (i % 2) continue; if (i === 4) break; n += 10; } finally { n++; } } return n; },
  labelled() { const log = []; block: { try { break block; } finally { log.push('f'); } log.push('no'); } log.push('after'); return log; },
  undefinedValue() { try { return; } finally { } },
  inSwitch(x = 2) { const log = []; switch (x) { case 2: try { break; } finally { log.push('f'); } case 3: log.push('no'); } return log; },
  many() { const out = []; for (let i = 0; i < 7; i++) out.push((() => { try { if (i === 0) return 'a'; if (i === 1) return 'b'; if (i === 2) throw 'c'; if (i === 3) return 'd'; for (;;) { if (i === 4) break; return 'e' + i; } } catch (error) { return 'caught ' + error; } finally { out.push('f'); } return 'end'; })()); return out; },
};
for (const name in tries) {
  let result;
  try { result = tries[name](); } catch (error) { result = 'threw ' + error; }
  show(name, result);
}

// Many ways out of small ones, one in the other.
function crowded(x, log) {
  for (let round = 0; round < 2; round++) {
    try {
      try {
        if (x === 0) return 'a'; if (x === 1) return 'b'; if (x === 2) return 'c'; if (x === 3) return 'd';
        if (x === 4) return 'e'; if (x === 5) return 'f'; if (x === 6) return 'g'; if (x === 7) return 'h';
        if (x === 8) return 'i'; if (x === 9) return 'j'; if (x === 10) break; if (x === 11) continue;
        if (x === 12) return 'k'; if (x === 13) throw 'l'; if (x === 14) break;
        log.push('in');
      } finally { log.push('one' + round); }
    } finally { log.push('two' + round); }
    log.push('after');
  }
  return 'end';
}
for (let x = 0; x <= 15; x++) {
  const log = [];
  let result;
  try { result = crowded(x, log); } catch (thrown) { result = 'threw ' + thrown; }
  show('crowded ' + x, result + ' ' + log.join());
}

// Iterators close between the finallys.
const closing = (log, name) => ({ [Symbol.iterator]: () => ({ next: () => ({ value: name, done: false }), return() { log.push('close ' + name); return {}; } }) });
function iterators(how, log) {
  again: for (const a of closing(log, 'a')) {
    try {
      for (const b of closing(log, 'b')) {
        try {
          if (how === 'return') return a + b;
          if (how === 'break') break again;
          if (how === 'throw') throw new Error(a + b);
          break;
        } finally { log.push('inner'); }
      }
    } finally { log.push('outer'); }
    return 'later';
  }
  return 'done';
}
for (const how of ['return', 'break', 'throw', 'fall']) {
  const log = [];
  let result;
  try { result = iterators(how, log); } catch (error) { result = 'threw ' + error.message; }
  show('iterators ' + how, result + ' ' + log.join());
}

// Generators: return() and throw() go through, a yield in a finally holds them up.
function* generator(log) {
  try {
    try { log.push('start'); const got = yield 1; log.push('got ' + got); yield 2; } finally { log.push('f1'); const sent = yield 'held'; log.push('sent ' + sent); }
  } finally { log.push('f2'); }
  return 'end';
}
for (const how of ['next', 'return', 'throw']) {
  const log = [], g = generator(log), steps = [g.next()];
  for (const value of ['a', 'b', 'c', 'd']) {
    try { steps.push(steps.length === 1 ? g[how](value) : g.next(value)); } catch (error) { steps.push('threw ' + error); }
  }
  show('generator ' + how, JSON.stringify(steps) + ' ' + log.join());
}
function* overrides() { try { yield 1; } finally { return 'mine'; } }
const over = overrides(); over.next(); show('overrides', JSON.stringify([over.return('yours'), over.next()]));
function* delegates(log) { try { yield* generator(log); } finally { log.push('outside'); } }
{ const log = [], g = delegates(log); g.next(); show('delegates', JSON.stringify([g.return('r'), g.next('s'), g.next()]) + ' ' + log.join()); }

// Constructors: what is returned is looked at once the finally has run.
class Base {}
class Derived extends Base { constructor(value) { try { return value; } finally { super(); this.set = true; } } }
show('derived', [new Derived(undefined).set, new Derived({ own: 1 }).own]);
try {
  new Derived(1);
} catch (error) {
  show('derived refuses', error.name + ' ' + error.stack.split('\n').some((line) => /finally_once\.cjs:\d+:\d+/.test(line)));
}

// Where errors were thrown first, and in the finally itself.
const places = (error) => error.stack.split('\n').filter((line) => line.includes('finally_once.cjs')).slice(0, 3).map((line) => line.replace(/\(?\/.*\//, ''));
function thrower() { throw new Error('there'); }
function through() { try { try { thrower(); } finally { show('through', 1); } } finally { show('through', 2); } }
function inside() { try { return 1; } finally { try { null.x; } finally { show('inside', 1); } } }
for (const run of [through, inside]) try { run(); } catch (error) { show(run.name, places(error)); }

// The value of a script.
for (const source of [
  '1; try { 2; } finally { 3; }',
  '1; try { 2; throw 4; } catch { 5; } finally { 6; }',
  'for (var i = 0; i < 2; i++) { try { 7; continue; } finally { 8; } }',
  'a: { 1; try { 9; break a; } finally { 10; } }',
  'do { 1; try { 2; } finally { 3; break; } } while (false)',
]) show(source, vm.runInThisContext(source));

// A copy for each way out would be three times as much code with each level.
let within = 'n++;';
for (let level = 0; level < 12; level++) within = `try { if (x === ${level}) return n; if (x === ${level + 20}) throw n; n++; } finally { ${within} }`;
const inFinally = new Function('x', 'let n = 0;' + within + ' return n;');
show('in a finally', [0, 5, 11, 12].map((x) => inFinally(x)));
for (const x of [20, 25, 31]) try { inFinally(x); } catch (thrown) { show('in a finally threw', thrown); }
let deep = 'n++;';
for (let level = 0; level < 9; level++) deep = `try { if (x === ${level}) return n; if (x === ${level + 20}) throw n; ${deep} } finally { n++; try { n += 2; } finally { if (x === ${level + 40}) return 'over'; n++; } }`;
const many = new Function('x', 'let n = 0;' + deep + ' return n;');
show('deep', [0, 3, 8, 9, 40, 45, 48].map((x) => many(x)));
for (const x of [20, 24, 28]) try { many(x); } catch (thrown) { show('deep threw', thrown); }

// Async functions and async generators.
const later = (value) => new Promise((resolve) => setImmediate(resolve, value));
async function waits(how, log) {
  for (const round of [1, 2]) {
    try {
      try {
        log.push(await later('t' + round));
        if (how === 'return') return await later('value');
        if (how === 'throw') throw await later('thrown');
        if (how === 'break') break;
        if (how === 'next') continue;
      } finally { log.push(await later('f1')); }
    } finally { log.push(await later('f2')); }
    log.push('after');
  }
  return 'end';
}
async function* agen(log) { try { try { yield 1; yield 2; } finally { log.push(await later('f1')); yield 'held'; } } finally { log.push(await later('f2')); } }
(async () => {
  for (const how of ['fall', 'return', 'throw', 'break', 'next']) {
    const log = [];
    show('async ' + how, await waits(how, log).then((value) => 'gave ' + value, (error) => 'threw ' + error) + ' ' + log.join());
  }
  const log = [], g = agen(log);
  show('async generator', JSON.stringify([await g.next(), await g.return('r'), await g.next(), await g.next()]) + ' ' + log.join());
  const seen = [];
  for await (const x of agen(seen)) { seen.push(x); if (x === 1) break; }
  show('for await', seen.join());
  const order = [];
  const tick = async () => { for (let i = 0; i < 6; i++) { order.push(i); await null; } };
  const returns = async () => { try { return 'r'; } finally { order.push('f'); } };
  await Promise.all([tick(), returns().then((r) => order.push(r)), (async () => { try { await null; } finally { order.push('g'); } })().then(() => order.push('h'))]);
  show('ticks', order.join());
})();
