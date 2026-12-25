// Values that arrive from several places, and ones that must be kept apart from the variable
// they were read from.
const log = (...values) => console.log(...values);
const pick = (a, b) => (a ? b : null) ?? 'none';

function changedAfter(x) {
  const before = x; let y = x;
  x = x + 1; y = y ? y * 2 : 7;
  const between = x > 3 ? x : y;
  x = between + 1;
  return [before, x, y, between];
}
log(changedAfter(1), changedAfter(5), changedAfter(0));

// The value read is still wanted once the variable has another.
function readThenWritten(x) {
  return [x, x = x ? x + 1 : 5, x, (x = 9) && x, x++ + (x > 9 ? x : 0), x];
}
log(readThenWritten(1), readThenWritten(0));
function swaps(a, b, c, n) {
  for (let i = 0; i < n; i++) { [a, b] = [b, a]; const t = c; c = a; a = t; b = b === c ? b : a; }
  return [a, b, c];
}
log(swaps(1, 2, 3, 1), swaps(1, 2, 3, 2), swaps(1, 2, 3, 5));
function previous(list) {
  let last; const out = [];
  for (const item of list) { const held = last; last = item ?? 'empty'; out.push(held === undefined ? 'first' : held, last === item); }
  return [out, last];
}
log(previous([1, null, 3]), previous([]));

function nested(a, b, c) {
  const x = a ? b ? 1 : c ? 2 : 3 : b || c || 4;
  const y = (a && b) || (b && c) || x;
  const z = a ?? b ?? c ?? (x > 2 ? y : x);
  return [x, y, z, x === y ? z : y === z ? x : [x, y, z].length];
}
for (const a of [0, 1, null]) for (const b of ['', 'b', undefined]) for (const c of [0, 'c']) log(nested(a, b, c));

// The arms call, throw and leave.
function arms(n, f) {
  let kept = n;
  try {
    kept = n > 2 ? f(n) : n === 2 ? (() => { throw new Error('two'); })() : kept;
    return [kept, n];
  } catch (error) { return [kept, error.message, n]; } finally { kept = 'gone'; n = -1; }
}
log(arms(1, String), arms(2, String), arms(3, String), arms(4, () => { throw new Error('f'); }));
function handler(n) {
  let state = 'start';
  for (let i = 0; i < 4; i++) {
    const old = state;
    try { state = i % 2 ? 'odd' + i : old; if (i === n) throw state; } catch (caught) { return [old, state, caught, i]; }
  }
  return state;
}
log(handler(0), handler(1), handler(3), handler(9));

function labelled(rows) {
  let found = null, seen = 0;
  outer: for (const row of rows) {
    for (const cell of row) { seen++; const value = cell < 0 ? null : cell; if (value === null) continue outer; if (value > 9) { found = value; break outer; } }
  }
  return [found, seen];
}
log(labelled([[1, -1, 20], [3, 10, 4]]), labelled([[-1], []]));

// Each round has its own variable.
const made = [];
for (let i = 0, step = 1; i < 6; i += step) { const own = i > 2 ? i * 10 : i; step = own > 2 ? 2 : 1; made.push(() => [i, own, step]); }
log(made.map((f) => f()));

// Set aside and gone on with.
function* gives(n) {
  let sum = 0;
  while (n > 0) { const got = yield sum; const add = got ? got : n; const was = sum; sum = was + add; n = add > 5 ? 0 : n - 1; }
  return sum;
}
const running = gives(3);
log(running.next(), running.next(), running.next(4), running.next(8), running.next());
(async () => {
  const wait = async (value) => value;
  let total = 0;
  for (let i = 0; i < 4; i++) { const old = total; total = i % 2 ? await wait(old + i) : old + (await wait(i ? i : 10)); if (total - old !== (i || 10)) log('wrong', i); }
  log(total);
})();

// Numbers until they are not.
function mixed(values) {
  let best = 0, text = '';
  for (let i = 0; i < values.length; i++) { const value = values[i]; const old = best; best = value > best ? value : best; text += old === best ? '=' : pick(value, best); }
  return [best, text];
}
log(mixed([1, 2, 2, 3.5]), mixed([1, '2', 3, 'x', 4n]), mixed([]));
