// Captured variables read one after the other, and counted up, where that fails half way.
const attempt = (f) => { try { return f(); } catch (error) { return `${error.name}: ${error.message}`; } };
const show = (value) => typeof value === 'bigint' ? `${value}n` : Object.is(value, -0) ? '-0' : String(value);

function counter(start) {
  let count = start, other = 'other', last = 'last';
  return {
    after: () => count++,
    before: () => ++count,
    alone: () => { count++; },
    three: () => [count, other, last, count].map(show).join('/'),
    twice: () => { const a = count++, b = count++; return `${show(a)}:${show(b)}`; },
    swap: () => { [other, last] = [last, other]; },
    until: (end) => { let rounds = 0; while (count < end && rounds < 5) { count++; rounds++; } return rounds; },
    set: (value) => { count = value; },
  };
}
const starts = [0, -1, 2147483646, 2147483647, -2147483649, 1.5, -0, NaN, Infinity, 9007199254740992, '7', 'text', '', null, undefined, true, 5n, 9223372036854775807n, [3], {}, { valueOf: () => 41 }, { valueOf() { throw new TypeError('no number'); } }, Symbol('s')];
for (const start of starts) {
  const c = counter(start);
  const out = [attempt(c.after), attempt(c.before), attempt(c.alone), attempt(c.three), attempt(c.twice), attempt(() => c.until(10)), attempt(c.three)];
  c.swap(); c.set(1);
  console.log(out.map((value) => attempt(() => show(value))).join(' | '), c.three(), c.after(), c.three());
}

// Set up too late: the first of two, the second, the one counted.
function late(which) {
  let seen = [];
  const pair = () => { seen.push('in'); return [a, b]; };
  const add = () => a + b;
  const count = () => { b++; };
  const run = () => [pair, add, count].map((f) => attempt(() => String(f()))).join(', ');
  if (which === 0) seen.push(run());
  let a = 1;
  if (which <= 1) seen.push(run());
  let b = 2;
  seen.push(run(), run());
  return seen.join('; ');
}
for (let round = 0; round < 3; round++) for (const which of [0, 1, 2]) console.log(late(which));

// A constant, and a variable whose conversion changes it.
const fixed = 1;
console.log(attempt(() => { fixed++; }), attempt(() => fixed + fixed));
let own = { valueOf() { own = 100; return 5; } };
const step = () => own++;
console.log(step(), own, step(), own);

// The value read before the call that changes it.
let x = 1, y = 2;
const change = () => { x = 10; y = 20; return 0; };
const mixed = () => x + y + change() + x + y;
console.log(mixed(), mixed());
const branch = (first) => { let at = 0; const f = () => { if (first) at++; const a = at, b = x; return first ? a + b : b - a; }; return [f(), f(), f()]; };
console.log(branch(true), branch(false));

// Where the error is.
const where = () => { let line; try { const f = () => [x, later]; f(); let later = 1; } catch (error) { line = error.stack.split('\n')[1].match(/:(\d+:\d+)/)[1]; } return line; };
console.log(where(), where());
