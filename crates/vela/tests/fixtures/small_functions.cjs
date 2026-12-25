// Calls of small functions, which may be lowered as their bodies: nothing may show that they are.
const log = (...values) => console.log(...values);
const attempt = (name, run) => {
  try { log(name, run()); } catch (error) {
    log(name, error.name + ': ' + error.message, error.stack.split('Object.<anonymous>')[0].match(/at (?:Object\.)?[\w.<>]+ /g)?.join(''));
  }
};

function isDigit(c) { return c >= 48 && c <= 57; }
function isLetter(c) { return c >= 65 && c <= 90 || c >= 97 && c <= 122; }
function isWord(c) { return isLetter(c) || isDigit(c) || c === 95; }
function other(c, version) { order.push('other'); if (version === 13) throw new RangeError('unlucky ' + c); return version > 1 ? 'unicode' : c.nothing.more; }
function isPart(c, version, kind) { return isWord(c) || c === 36 || (kind === 1 ? c === 45 || c === 58 : false) || c > 127 && other(c, version); }
function size(c) { if (c >= 65536) { return 2; } if (c === -1) { return 0; } return 1; }
function sum(a, b) { return a + b * 2 - 1; }
function bits(a, b) { return ((a & b) !== 0) === true ? a >>> 1 : ~~b; }
function kindOf(x) { return typeof x === 'string' ? 'text' : x == null ? 'none' : x; }
function first(a) { return a && a !== 7; }
function either(a, b) { return a || b; }
function nested(a) { if (a) { if (a > 5) return 'big'; } return 'end'; }
function falls(a) { if (a === 1) return 'one'; else if (a === 2) return 'two'; }
function nothing() { return; }
function negative(a) { return -a; }
let order = [];

// What it is given.
const inputs = [48, 57, 58, 97, 95, 36, 45, 200, -1, 65536, 1e9, NaN, -0, Infinity, '50', '', 'a', true, null, undefined, 50n, {}, [55], { valueOf() { order.push('valueOf'); return 50; } },
  { toString() { order.push('toString'); return '66'; } }, { [Symbol.toPrimitive](hint) { order.push(hint); return 49n; } }, Symbol('s'), new Date(NaN)];
for (const [name, f] of Object.entries({ isDigit: (x) => isDigit(x), isWord: (x) => isWord(x), isPart: (x) => isPart(x, 2), jsx: (x) => isPart(x, 2, 1), size: (x) => size(x), sum: (x) => sum(x, 3),
  sum2: (x) => sum(3, x), bits: (x) => bits(x, 6), kindOf: (x) => kindOf(x), first: (x) => first(x), either: (x) => either(x, 'b'), nested: (x) => nested(x), falls: (x) => falls(x), negative: (x) => negative(x),
  tested: (x) => (isDigit(x) ? 'yes' : 'no'), joined: (x) => (!isWord(x) && size(x) ? 1 : 2) })) {
  log('--', name);
  inputs.forEach((input, at) => { order = []; attempt(at, () => f(input)); if (order.length) log('  ', order.join()); });
}

// Too few and too many arguments, and spread ones.
order = [];
const note = (value) => { order.push(value); return value; };
log(isDigit(), size(), sum(1), kindOf(), falls(), nothing(), first(), either(undefined));
log(isDigit(note(50), note(1), note(2)), nothing(note(3)), size(...[note(70000)]), order);
log(isDigit(50), isDigit(5), sum(1, 2), Object.is(negative(0), -0), kindOf('x'), kindOf(null), first(0), first(7), size(-1), isPart(45, 2, 1), isPart(45, 2, 0));

// The arguments are evaluated once, in order, whatever is called after.
{
  order = [];
  const from = { get a() { order.push('a'); return 200; }, get b() { order.push('b'); return 2; }, get c() { order.push('c'); throw new Error('c'); } };
  let i = 0;
  log(isPart(from.a, from.b), isPart(from.b, from.a), sum(i++, i++), sum(i, i = '4'), sum(i, i), i, order);
  attempt('getter', () => isPart(from.a, from.c));
}

// Errors, and where they are said to be.
attempt('throws', () => isPart(300, 13));
attempt('type error', () => isPart(300, 0));
attempt('BigInt', () => sum(1n, 2));
attempt('BigInts', () => sum(1n, 2n));
attempt('Symbol', () => isWord(Symbol('q')));
function caller(c) { const found = isWord(c); return found; }
attempt('deeper', () => caller({ valueOf() { throw new Error('valueOf ' + new Error('x').stack.match(/at (?:Object\.)?[\w.]+ /g).slice(0, 5).join('')); } }));

// Which function a name is.
function changed(a) { return a === 1; }
log(changed(1)); changed = (a) => 'changed ' + a; log(changed(1));
function swapped(a) { return a === 1; }
[swapped] = [() => 'swapped']; log(swapped(1));
function counted(a) { return a === 1; }
attempt('counted', () => { counted++; return counted(1); });
function twice(a) { return 1; }
function twice(a) { return 2; }
log(twice());
function declared(a) { return 1; }
var declared; log(declared());
function assigned(a) { return 1; }
var assigned = () => 'assigned'; log(assigned());
for (var looped of [() => 'loop']) log(looped());
function looped() { return 'function'; }
log(looped());
(function (isDigit) { log(isDigit(50)); })(() => 'parameter');
(function () { var isDigit = () => 'var'; log(isDigit(50)); })();
(function () { log(isDigit(50)); function isDigit() { return 'inner'; } })();
{ const isDigit = (c) => c === 1; log(isDigit(50), isDigit(1)); }
try { throw () => 'caught'; } catch (isDigit) { log(isDigit(50)); }
(function isDigit(c) { return c === 0 ? 'self' : log(isDigit(c - 1)); })(1);
{ function block(a) { return a === 1; } log(block(1)); }
log(block(2));
class isWord2 { static isDigit(c) { return isDigit(c); } static go() { return this.isDigit(50); } }
log(isWord2.go());
attempt('unset', () => { const value = early(note('evaluated')); const early = (a) => a === 1; return value; });
log(order.includes('evaluated'));
log(isDigit.call(null, 50), [48, 5].map(isDigit), isDigit.name, isDigit.length, typeof isDigit);
isDigit.extra = 1; log(isDigit.extra, new isDigit(50) instanceof isDigit);

// Functions that call themselves and each other.
function even(n) { return n === 0 ? true : odd(n - 1); }
function odd(n) { return n === 0 ? false : even(n - 1); }
function down(n) { return n > 0 ? down(n - 1) : n; }
log(even(10), odd(10), even(7), down(100), down('3'));
attempt('for ever', () => { function ever(n) { return n === 1 ? ever(n) : 2; } return [ever(2), (() => { try { return ever(1); } catch (error) { return error instanceof RangeError; } })()]; });

// Variables they read.
function parser(text) {
  var token = 0, flags = 3, late;
  let block = 5;
  function current() { return token; }
  function next() { return token = text.charCodeAt(at++); }
  var at = 0;
  function has(flag) { return (flags & flag) !== 0; }
  function inFirst() { return has(1); }
  function isLate() { return late === undefined; }
  function isBlock() { return block === 5; }
  function given() { return text; }
  function optional(kind) { if (current() === kind) { next(); return true; } return false; }
  function run() {
    const seen = [];
    while (next() === next()) seen.push(current(), isWord(current()));
    seen.push(optional(98), current(), optional(98), current(), optional(99));
    flags = 2; seen.push(has(1), has(2), inFirst()); flags = '1'; seen.push(has(1), inFirst()); flags = { valueOf: () => 1 }; seen.push(has(1));
    seen.push(isLate()); late = 1; seen.push(isLate(), isBlock()); block = 6; seen.push(isBlock(), given());
    {
      let token = 'shadow', flags = 0;
      seen.push(current(), has(1), token, flags, (() => [current(), has(1)])().join());
    }
    return ((token) => [...seen, current(), token])('parameter');
  }
  return { run, deep: () => () => () => [current(), has(1), given()], set: (value) => { token = value; } };
}
const one = parser('aabbbc'), two = parser('zz');
log(one.run().join(' '));
two.set('two'); one.set('one');
log(one.deep()()(), two.deep()()());

// With `arguments`, `with` and `eval` near.
function mapped(a) { const isIt = () => a === 1; arguments[0] = 1; return isIt(); }
log(mapped(0));
function own(a) { return arguments.length; }
log(own(1, 2, 3));
log(new Function('o', 'function f(a) { return a === 1; } with (o) { return [f(1), f(2)]; }')({ f: () => 'with' }));

// In generators and async functions.
function* each() { const isIt = (a) => a > 1; for (let i = 0; i < 3; i++) { const got = yield isIt(i); if (isDigit(got)) yield 'digit'; } return isIt(yield 'last'); }
const it = each();
log(it.next().value, it.next(50).value, it.next().value, it.next(3).value, it.next(50).value, it.next().value, it.next(9));
(async () => { const isIt = (a, b) => a === b; log(isIt(await 1, await 1), sum(await 2, isDigit(await 50) ? await 3 : 4)); })();

// An error says how the value was written.
{
  const nothing = () => undefined, five = () => 5, same = (a) => a, big = (a) => a > 1;
  const say = (name, f) => { try { f(); log(name, 'none'); } catch (error) { log(name, error.message); } };
  say('call', () => nothing()()); say('parens', () => (nothing())()); say('member', () => five().x()); say('key', () => same({})[same('k')]());
  say('argument', () => same(5)()); say('boolean', () => big(2)()); say('new', () => new (five())()); say('new member', () => new (same({}).x)());
  say('pattern', () => { const { x } = nothing(); }); say('assigned', () => { let x; ({ x } = nothing()); });
  say('tag', () => nothing()`x`); say('property', () => nothing().x);
  try { five()?.x(); } catch (error) { log('optional', error.message.startsWith('five(...)')); }
  say('kept', () => { const kept = nothing(); kept(); }); say('in', () => 'x' in five()); say('instanceof', () => 1 instanceof five());
}
