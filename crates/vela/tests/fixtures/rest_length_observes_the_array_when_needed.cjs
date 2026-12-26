function count(...xs) { return xs.length + xs.length; }
console.log(count(), count(1), count(...[2,3]), count.call(null, 1, 2, 3));
console.log([1,2].map(count).join(), count.bind(null, 1)(2));
console.log(((x, ...xs) => xs.length)(), ((x, ...xs) => xs.length)(1, 2));
function mutate(...xs) { const n = xs.length; xs.length = 1; return n + xs.length; }
function replace(...xs) { const n = xs.length; xs = { get length() { return 9; } }; return n + xs.length; }
function capture(...xs) { const get = () => xs.push(4); get(); return xs.length; }
function escape(...xs) { return [xs.length, Array.isArray(xs), xs[0]]; }
console.log(mutate(1,2,3), replace(1), capture(1), escape(5,6).join());
function inspect(...xs) { eval('xs.push(2)'); return xs.length; }
console.log(inspect(1));
