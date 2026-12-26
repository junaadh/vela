function f(a, b = a + 1, { c = b + 1 } = {}) { return [a,b,c].join(); }
console.log(f.length, f(1), f(1, undefined, {c: 9}), f(3, 4, {}, 5));
const order = [];
const g = ({x}, y = order.push(x), [z] = [y]) => [x,y,z].join();
console.log(g.length, g({get x(){order.push('x'); return 4;}}), order.join());
function h(a = () => b, {b} = {b: 7}) { return a(); }
console.log(h());
try { (({a = b}, b = 2) => a)({}); } catch (e) { console.log(e.name); }
function args({x}, y = arguments[0].x, ...more) { return x + y + more.length; }
console.log(args({x: 2}, undefined, 8));
const original = Array.prototype[Symbol.iterator];
let calls = 0;
Array.prototype[Symbol.iterator] = function () { calls++; return original.call(this); };
const result = f(4);
Array.prototype[Symbol.iterator] = original;
console.log(result, calls);
