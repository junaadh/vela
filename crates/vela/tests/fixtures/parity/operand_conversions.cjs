const lines = [];
const print = (...a) => { lines.push(a.map(String).join(" ")); };
// Operators on ordinary objects: conversion order, hints, errors, stacks. Synchronous.
const out = [];
const log = (...a) => out.push(a.join(' '));
const run = (name, f) => {
  try {
    const r = f();
    log(name, typeof r, String(r));
  } catch (e) {
    log(name, 'threw', e.constructor.name, e.code === undefined ? '' : e.code);
  }
};
const v = (n, tag = 'v') => ({ valueOf() { log(' valueOf', tag, arguments.length, this.tag === tag); return n; }, tag });
const s = (t, tag = 's') => ({ toString() { log(' toString', tag, arguments.length); return t; } });
const both = (a, b, tag) => ({
  valueOf() { log(' valueOf', tag); return a; },
  toString() { log(' toString', tag); return b; },
});

const ops = {
  add: (a, b) => a + b, sub: (a, b) => a - b, mul: (a, b) => a * b, div: (a, b) => a / b,
  rem: (a, b) => a % b, pow: (a, b) => a ** b, lt: (a, b) => a < b, le: (a, b) => a <= b,
  gt: (a, b) => a > b, ge: (a, b) => a >= b, eq: (a, b) => a == b, ne: (a, b) => a != b,
  and: (a, b) => a & b, or: (a, b) => a | b, xor: (a, b) => a ^ b, shl: (a, b) => a << b,
  shr: (a, b) => a >> b, ushr: (a, b) => a >>> b,
  jlt: (a, b) => { if (a < b) return 'yes'; return 'no'; },
  jgt: (a, b) => { if (a > b) return 'yes'; return 'no'; },
  jle: (a, b) => { if (a <= b) return 'yes'; return 'no'; },
};
const operands = () => [
  ['num-obj', 7, v(2, 'b')], ['obj-num', v(7, 'a'), 2], ['obj-obj', v(7, 'a'), v(2, 'b')],
  ['str-obj', '7', v(2, 'b')], ['objS-obj', v('7', 'a'), v(2, 'b')], ['obj-str', v(7, 'a'), '2'],
  ['ts-ts', s('12', 'a'), s('3', 'b')], ['big-big', v(9n, 'a'), v(2n, 'b')], ['big-num', v(9n, 'a'), 2],
  ['num-big', 2, v(9n, 'b')], ['bool-obj', true, v(1, 'b')], ['undef', v(undefined, 'a'), v(null, 'b')],
  ['null-obj', null, v(0, 'b')], ['sym', Symbol('q'), v(1, 'b')], ['objsym', v(Symbol('z'), 'a'), v(1, 'b')],
  ['arr-obj', [3], v(2, 'b')], ['obj-arr', v(2, 'a'), [3]],
];
for (const [name, op] of Object.entries(ops)) {
  for (const [kind, a, b] of operands()) run(name + ' ' + kind, () => op(a, b));
}

const unary = {
  neg: (x) => -x, plus: (x) => +x, not: (x) => ~x,
  inc: (x) => { x++; return x; }, post: (x) => { const y = x++; return [y, x]; },
  dec: (x) => { --x; return x; }, addImm: (x) => x + 1, subImm: (x) => x - 1,
  mulImm: (x) => x * 3, remImm: (x) => x % 3, plusEq: (x) => { x += 2; return x; },
};
for (const [name, op] of Object.entries(unary)) {
  for (const [kind, x] of [['num', v(5)], ['str', v('5')], ['big', v(5n)], ['ts', s('8')]]) run(name + ' ' + kind, () => op(x));
}

// Which method: the original valueOf is skipped, an object result goes on to the next.
run('both', () => both(1, 'x', 'p') + 1);
run('vo-object', () => both({}, '4', 'p') - 1);
run('vo-object-add', () => both([], 'x', 'p') + 1);
run('vo-this', () => ({ valueOf() { log(' vo'); return this; } }) + '');
run('vo-this-lt', () => ({ valueOf() { log(' vo'); return this; } }) < 1);
run('both-objects', () => both({}, {}, 'p') * 2);
run('ts-object', () => ({ toString() { log(' ts'); return {}; } }) * 2);
run('second-object-a', () => both({}, {}, 'a') < v(1, 'b'));
run('second-object-b', () => v(1, 'a') < both({}, {}, 'b'));
run('b-rest', () => v(1, 'a') + both({}, 'r', 'b'));
run('plain', () => ({}) + 1);
run('plain-lt', () => ({}) < 1);
run('null-proto', () => Object.create(null) + 1);
run('null-proto-vo', () => Object.assign(Object.create(null), { valueOf: () => 4 }) * 2);
run('inherited', () => Object.create({ valueOf() { return this.n; } }, { n: { value: 6 } }) * 2);
run('vo-not-function', () => ({ valueOf: 3, toString: () => '9' }) - 1);
run('neither', () => ({ valueOf: 3, toString: 4 }) - 1);
run('boxed', () => [new Number(3) + 1, new String('a') + 'b', new Boolean(false) + 1, Object(5n) + 1n]);
run('date', () => [typeof (new Date(0) + 1), new Date(5) - new Date(2), new Date(5) < v(9)]);
run('getter', () => ({ get valueOf() { log(' get'); return () => { log(' call'); return 2; }; } }) * 3);
run('getter-ts', () => ({ get toString() { log(' get ts'); return () => '2'; } }) * 3);
run('toPrimitive', () => ({ [Symbol.toPrimitive](h) { log(' hint', h); return 2; }, valueOf() { log(' no'); return 9; } }) + 1);
run('toPrimitive-null', () => ({ [Symbol.toPrimitive]: null, valueOf: () => 3 }) + 1);
run('proxy', () => new Proxy({ valueOf: () => 2 }, { get(t, k) { log(' trap', String(k)); return t[k]; } }) + 1);
run('proxy-method', () => ({ valueOf: new Proxy(() => 2, { apply() { log(' apply'); return 8; } }) }) + 1);
run('class-vo', () => ({ valueOf: class { constructor() { log(' ran'); } } }) + 1);
run('class-ts', () => ({ toString: class {} }) * 1);
run('bound', () => ({ valueOf: function () { return this.k; }.bind({ k: 11 }) }) + 1);
run('builtin-vo', () => [({ valueOf: Number }) + 1, ({ valueOf: Math.random }) < 2, ({ valueOf: Date.now }) > 0]);
run('generator-vo', () => ({ valueOf: function* () {}, toString: () => '5' }) * 1);
run('async-vo', () => ({ valueOf: async () => 1, toString: () => '6' }) * 1);
run('sloppy-this', () => { const o = { valueOf: new Function('return typeof this') }; return o + ''; });
run('fn-program', () => {
  const o = { valueOf: new Function('log', 'return function () { return 40; }')(log) };
  return [o + 2, o < 50, -o];
});
run('mutate', () => {
  const b = { valueOf: () => 1 };
  const a = { valueOf() { b.valueOf = () => 100; return 1; } };
  return a + b;
});
run('becomes-getter', () => {
  const o = { valueOf() { Object.defineProperty(o, 'toString', { get() { log(' late get'); return () => '7'; } }); return {}; } };
  return o - 0;
});

// Recursion and generators at the same instruction.
const depth = (n) => ({ valueOf: () => (n === 0 ? 0 : depth(n - 1) < 1000 ? n : -1) });
run('recursion', () => depth(200) < 201);
const chain = (n) => ({ valueOf: () => (n === 0 ? 0 : chain(n - 1) + chain(0) + 1) });
run('recursion-add', () => chain(100) + chain(3));
run('overflow', () => { const o = { valueOf: () => o + 1 }; return o + 1; });
run('after-overflow', () => v(1) + 1);
run('in-generator', () => {
  function* g() {
    const a = v(3, 'a');
    yield a < v(4, 'b');
    yield a + v(4, 'b');
    try { yield a - { valueOf() { throw new RangeError('x'); } }; } catch (e) { yield e.name; }
    yield -a;
  }
  return [...g()];
});
run('generator-from-valueOf', () => {
  function* g() { yield v(1) + 1; yield 2; }
  return { valueOf: () => { let t = 0; for (const x of g()) t += x; return t; } } * 2;
});
run('loop', () => {
  let n = 0;
  const limit = { valueOf: () => 1000 };
  for (let i = 0; i < limit; i++) n += i < limit ? 1 : 0;
  return n;
});
run('strings-alloc', () => {
  let t = '';
  for (let i = 0; i < 20000; i++) t = (s('ab') && { toString: () => 'ab' }) + ('' + i);
  return t;
});
run('throw-then-reuse', () => {
  let n = 0;
  for (let i = 0; i < 200; i++) {
    const a = { valueOf() { if (i % 3 === 0) throw new Error('a'); return i; } };
    const b = { valueOf() { if (i % 5 === 0) throw new Error('b'); return 1; } };
    try { n += a + b; if (a < b) n++; } catch (e) { n -= e.message.charCodeAt(0); }
  }
  return n;
});

// Stack positions: the operator's own line and column, not the instruction before it.
const where = (e) => e.stack.split('\n').filter((l) => l.includes('operand_conversions')).slice(0, 4)
  .map((l) => l.match(/:(\d+):(\d+)\)?$/).slice(1).join(':')).join(' ');
const bad = { valueOf() { throw new Error('in valueOf'); } };
const trace = (name, f) => { try { f(); log(name, 'no throw'); } catch (e) { log(name, e.message, where(e)); } };
let z = 0;
trace('add', () => {
  z = 1;
  return bad
    + 1;
});
trace('sub-b', () => {
  z = 2;
  return 1 -
    bad;
});
trace('second', () => {
  z = 3;
  return v(1) *
    bad;
});
trace('lt', () => {
  z = 4;
  const r = bad < 2;
  return r;
});
trace('if', () => {
  z = 5;
  if (bad < 2) z = 6;
});
trace('neg', () => {
  z = 7;
  return -
    bad;
});
trace('inc', () => {
  let c = bad;
  z = 8;
  c++;
});
trace('rest', () => {
  z = 9;
  return { valueOf: () => ({}), toString() { throw new Error('in toString'); } }
    + 1;
});
trace('typeerror', () => {
  z = 10;
  return { valueOf: () => ({}), toString: () => ({}) }
    + 1;
});
trace('mix', () => {
  z = 11;
  return v(1n) +
    1;
});
trace('getter-method', () => {
  const o = { get m() { throw new Error('in getter'); } };
  z = 12;
  o.m();
});
trace('getter-method-after', () => {
  const o = { get m() { return () => { throw new Error('in method'); }; } };
  z = 13;
  o.m();
});
log('captured', (() => {
  let e;
  const o = { valueOf() { e = new Error(); return 1; } };
  z = 14;
  const r = o - 1;
  return where(e) + ' ' + r;
})());

print(out.join('\n'));

module.exports = lines.join("\n").trimEnd();
