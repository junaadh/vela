// How many arguments a function was given, read without its arguments object.
const show = (name, f) => {
  let got;
  try { got = f(); } catch (error) { got = error.name + ': ' + error.message; }
  console.log(name, got);
};
function none() { return arguments.length; }
function two(a, b) { return [arguments.length, a, b]; }
show('fewer, as many, more', () => [two(), two(1), two(1, 2), two(1, 2, 3)]);
show('none', () => [none(), none(undefined), none(1, 2, 3), none.length, two.length]);
show('a parameter assigned', () => { function f(a) { a = 9; return [a, arguments.length]; } return [f(), f(1), f(1, 2)]; });
show('strict', () => { function f(a, b) { 'use strict'; a = 1; return [arguments.length, a, b]; } return [f(), f(0, 5, 6)]; });
show('defaults', () => { function f(a, b = arguments.length, c = a) { return [a, b, c, arguments.length]; } return [f(), f(1), f(1, undefined, 3, 4), f.length]; });
show('a default that reads the count before its own', () => { function f(a = () => arguments.length) { return [a(), arguments.length]; } return [f(), f(undefined, 2)]; });
show('a default before its parameter is there', () => { function f(a = b, b) { return arguments.length; } return f(); });
show('rest', () => { function f(a, ...b) { return [arguments.length, b.length, b]; } return [f(), f(1), f(1, 2, 3)]; });
show('patterns', () => { function f({ a }, [b] = [7]) { return [arguments.length, a, b]; } return [f({ a: 1 }), f({ a: 1 }, [2], 3)]; });
show('one name twice', () => { function f(a, a) { return [arguments.length, a]; } return [f(1), f(1, 2)]; });
show('one name twice, uncounted', () => { function f(a, b, a) { return [(() => a)(), b]; } function g(a, a) { return [a, arguments[0]]; } return [f(1, 2, 3), f(1), g(1, 2)]; });
for (const code of ['"use strict"; (function (a, a) {})', '(a, a) => 1', '(function (a, a) { "use strict"; })', '(function (a, a = 1) {})', '(function (a, ...a) {})', '(function ([a], a) {})', '({ m(a, a) {} })', '(class { constructor(a, a) {} })', '(class { m(a, a) {} })', '(function* (a, a) {})', '(async function (a, a) {})']) show(code, () => typeof eval(code));
show('a var by the name of a parameter', () => { function f(a) { var a; return [arguments.length, a]; } return [f(), f(4, 5)]; });
show('a function by the name of a parameter', () => { function f(a) { function a() {} return [arguments.length, typeof a]; } return f(4, 5); });
show('arguments assigned', () => { function f(a) { arguments = [1, 2, 3, 4]; return [arguments.length, a]; } return f(1); });
show('the length assigned', () => { function f() { arguments.length = 7; return arguments.length; } return f(1); });
show('the length counted up', () => { function f() { arguments.length++; return arguments.length; } return f(1); });
show('the length added to', () => { function f() { arguments.length += 2; return [arguments.length, arguments]; } return f(1); });
show('the length deleted', () => { function f() { return [delete arguments.length, arguments.length]; } return f(1); });
show('the length a target', () => { function f() { [arguments.length] = [5]; ({ a: arguments.length } = { a: arguments.length + 1 }); return arguments.length; } return f(1); });
show('the length of a loop', () => { function f() { for (arguments.length of [3, 4]); return arguments.length; } return f(1); });
show('a var', () => { function f() { var arguments; return arguments.length; } return f(1, 2); });
show('a var with a value', () => { function f() { var arguments = 'abc'; return arguments.length; } return f(1, 2); });
show('a let', () => { function f() { let arguments = 'abcd'; return arguments.length; } return f(1, 2); });
show('a let in a block', () => { function f() { { let arguments = 'abcd'; } return arguments.length; } return f(1, 2); });
show('a parameter', () => { function f(arguments) { return arguments.length; } return f('abcde'); });
show('a function by that name', () => { function f() { return arguments.length; function arguments(a, b, c) {} } return f(1); });
show('a catch', () => { function f() { try { throw 'abc'; } catch (arguments) { return arguments.length; } } return f(); });
show('a mapped object', () => { function f(a) { arguments[0] = 5; return [arguments.length, a]; } return [f(), f(1)]; });
show('a prototype length', () => { function f() { return [arguments.length, arguments.hasOwnProperty('length')]; } return f(1); });
show('called', () => { function f() { return arguments.length(); } return f(1); });
show('made', () => { function f() { return new arguments.length(); } return f(1); });
show('a tag', () => { function f() { return arguments.length`x`; } return f(1); });
show('a property of it', () => { function f() { return [arguments.length.toFixed(1), arguments.length.a, arguments.length?.b, arguments?.length]; } return f(1); });
show('a method of it', () => { function f() { return arguments.length.nope(); } return f(1); });
show('spread', () => { function f() { return [...arguments.length]; } return f(1); });
show('taken apart', () => { function f() { const [a] = arguments.length; } return f(1); });
show('called when there', () => { function f() { return arguments.length?.(); } return f(1); });
show('in it', () => { function f() { return 'a' in arguments.length; } return f(1); });
show('typeof', () => { function f() { return [typeof arguments.length, void arguments.length, -arguments.length]; } return f(1); });
show('arrows', () => { function f() { const g = (...a) => [arguments.length, a.length]; return [g(), g(1, 2, 3), (() => () => arguments.length)()()]; } return f(1, 2); });
show('an arrow later', () => { function f(n) { return () => arguments.length + n; } const g = f(10, 1, 1), h = f(20); return [g(), h(), g()]; });
show('functions inside', () => { function f() { function g() { return arguments.length; } return [arguments.length, g(1, 2, 3), arguments.length]; } return f(1); });
show('accessors inside', () => { function f() { const o = { get a() { return arguments.length; }, set b(v) { this.c = arguments.length; }, m() { return arguments.length; } }; o.b = 1; return [o.a, o.c, o.m(1, 2, 3), arguments.length]; } return f(1, 2); });
show('a class inside', () => { function f() { class C { constructor() { this.n = arguments.length; } static s() { return arguments.length; } get g() { return arguments.length; } [arguments.length]() { return 'key'; } } const c = new C(1, 2, 3); return [c.n, C.s(1), c.g, c[2]()]; } return f(1, 2); });
show('eval', () => { function f(a) { return [eval('arguments.length'), arguments.length]; } return f(1, 2); });
show('eval that assigns', () => { function f(a) { eval('arguments.length = 9'); return arguments.length; } return f(1, 2); });
show('eval that declares', () => { function f(a) { eval('var arguments = "abc"'); return arguments.length; } return f(1, 2); });
show('eval in an arrow', () => { function f() { return (() => eval('arguments.length'))(); } return f(1, 2, 3); });
show('with', () => { function f(o) { with (o) { return arguments.length; } } return [f({}), f({ arguments: 'four' }, 2)]; });
show('Function', () => new Function('a', 'return arguments.length + a')(1, 2, 3));
show('a constructor', () => { class A { constructor(a, b) { this.n = arguments.length; this.a = a; } } class B extends A { constructor(a) { super(...[a, a, a]); this.m = arguments.length; } } class C extends A {} return [new A(), new A(1, 2, 3), new B(1), new C(1, 2)]; });
show('a constructor with a field and a default', () => { class A { x = 1; constructor(a = arguments.length) { this.n = [a, arguments.length]; } } return [new A(), new A(5, 6)]; });
show('new of a function', () => { function F(a) { this.n = arguments.length; this.t = new.target === F; } return [new F(), new F(1, 2), new F]; });
show('new, only stores', () => { function F(a) { this.n = arguments.length; this.a = a; } const made = []; for (let i = 0; i < 40; i++) made.push(new F(i, i)); return [made[39], made.every((m) => m.n === 2)]; });
show('callbacks', () => { function f(a) { return arguments.length; } return [[1].map(f), [1, 2].reduce(f), [2, 1].sort(function (a, b) { return a - b + arguments.length - 2; }), 'a'.replace('a', f), Array.from([1], f), JSON.stringify({ a: 1 }, function (k, v) { return k === '' ? v : arguments.length; })]; });
show('callbacks of many', () => { const n = Array.from({ length: 50 }, (_, i) => i); return [n.filter(function (x) { return x + arguments.length > 50; }), n.some(function () { return arguments.length !== 3; }), n.reduce(function (sum) { return sum + arguments.length; }, 0)]; });
show('call, apply, bind', () => [none.call(), none.call(null, 1, 2), none.apply(null, [1, 2, 3]), none.apply(null, { length: 4 }), none.bind(null, 1)(2, 3), none(...[1, 2], ...'ab')]);
show('Reflect', () => { function F() { this.n = arguments.length; } return [Reflect.apply(none, null, [1, 2]), Reflect.construct(F, [1, 2, 3]), new Proxy(none, {})(1, 2)]; });
show('passed on', () => { function f(a) { return arguments.length > 1 ? two.apply(this, arguments) : two.call(this, a); } return [f(1), f(1, 2, 3)]; });
show('getters and setters', () => { let n; const o = { get a() { return arguments.length; }, set a(v) { n = arguments.length; } }; o.a = 1; return [o.a, n]; });
show('a generator', () => { function* f(a) { yield arguments.length; a = 5; yield [arguments.length, a]; } return [[...f()], [...f(1, 2, 3)]]; });
show('its own calls', () => { function f(n) { return n === 0 ? arguments.length : f(n - 1, n, n) + arguments.length; } return f(5); });
show('many', () => none.apply(null, new Array(5000)));
show('loops', () => { function f(a, b) { let sum = 0; for (let i = 0; i < arguments.length; i++) sum += i; return sum; } let all = 0; for (let i = 0; i < 1000; i++) all += f(1, 2, 3) + f(1); return all; });
show('called again and again', () => {
  function f(a, b) { return arguments.length * 100 + (a || 0) * 10 + (b || 0); }
  const bound = f.bind(null, 1), full = f.bind(null, 1, 2, 3), object = { f }, given = [1, 2, 3], one = [4], ways = {
    plain: () => [f(), f(1), f(1, 2), f(1, 2, 3)],
    method: () => [object.f(), object.f(1, 2, 3)],
    spread: () => [f(...given), f(5, ...one), f(5, 6, ...given), f(...[])],
    bound: () => [bound(), bound(5), bound(5, 6), full(), full(7)],
    call: () => [f.call(), f.call(null), f.call(null, 5), f.call(null, 5, 6, 7)],
    apply: () => [f.apply(), f.apply(null, []), f.apply(null, one), f.apply(null, given)],
    passed: () => [(function () { return f.apply(null, arguments); })(1, 2, 3), (function () { return f(...arguments); })(4)],
    closure: () => { let sum = 0; const g = function (a) { sum += arguments.length; return a; }; g(); g(1); g(1, 2); return sum; },
  };
  const out = [];
  for (const way in ways) { let last, same = true; for (let i = 0; i < 50; i++) { const now = ways[way]().toString(); same &&= last === undefined || last === now; last = now; } out.push(way, last, same); }
  return out;
});
show('callbacks, each many times', () => {
  const list = Array.from({ length: 20 }, (_, i) => i), seen = {};
  const count = (name) => function () { (seen[name] ??= new Set()).add(arguments.length); return arguments.length > 9; };
  const second = (name) => function (a, b) { (seen[name] ??= new Set()).add(arguments.length + ':' + typeof b); return 0; };
  for (const name of ['map', 'forEach', 'filter', 'some', 'find', 'findIndex', 'findLast', 'findLastIndex', 'reduce', 'reduceRight', 'flatMap', 'sort', 'toSorted']) { list.slice()[name](count(name)); list.slice()[name](second(name + ' of two')); }
  list.every(function () { (seen.every ??= new Set()).add(arguments.length); return true; });
  new Map(list.map((n) => [n, n])).forEach(count('Map')); new Set(list).forEach(count('Set'));
  Array.from(list, count('from')); Array.from({ length: 5 }, count('from a length')); Object.groupBy(list, count('groupBy')); Map.groupBy(list, count('Map.groupBy'));
  'aaaaaaaa'.replace(/a/g, count('replace')); 'abababab'.replace(/(a)(b)/g, count('replace of groups')); 'aaaa'.replaceAll('a', count('replaceAll'));
  new Uint8Array(9).map(count('typed map')); new Uint8Array(9).forEach(count('typed forEach')); new Uint8Array(9).reduce(count('typed reduce')); new Uint8Array(9).sort(count('typed sort'));
  list.values().map(count('iterator map')).toArray(); list.values().forEach(count('iterator forEach')); list.values().reduce(count('iterator reduce'));
  JSON.parse('[1,2,3]', count('reviver')); JSON.stringify(list, count('replacer'));
  return Object.entries(seen).map(([name, counts]) => name + ' ' + [...counts]).join('\n');
});
show('hoisted calls', () => { function f(a, b) { return a === undefined ? arguments.length : b; } let all = 0; for (let i = 0; i < 100; i++) all += f() + f(undefined, 1) + f(1, 2) + f(1, 2, 3); return all; });
show('the source', () => (function f(a) { return arguments.length; }).toString());
show('the place of an error', () => { function f(a) { return arguments.length.a.b; } try { f(1); } catch (error) { return error.message + error.stack.split('\n')[1].replace(/\(.*[\\/]/, '('); } });
(async function () {
  async function f(a) { const n = arguments.length; await null; return [n, arguments.length, a]; }
  async function* g(a) { yield arguments.length; }
  console.log('async', await f(), await f(1, 2), (await g(1, 2, 3).next()).value, await (async () => none(1))());
})();
