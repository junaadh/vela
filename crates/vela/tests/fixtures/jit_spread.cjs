'use strict';
const out = [];
const run = (name, f, ...sets) => { for (let r = 0; r < 4000; r++) for (const a of sets) { let v; try { v = f(...a); } catch (e) { v = e.name + ': ' + e.message; } if (r === 0 || r === 3999) out.push(name + ' ' + String(v)); } };
const sum = (a, b, c) => a + b + c, rest = (...x) => x.length + ':' + x.join(), many = function () { return arguments.length + ':' + [].join.call(arguments); };
const long = Array.from({ length: 40 }, (_, i) => i), edge = long.slice(0, 32), under = long.slice(0, 31);
const sets = [[[]], [[1]], [[1, 2, 3]], [[1, 2, 3, 4]], [[1, , 3]], ['abc'], [new Set([1, 2])], [long], [edge], [under], [[undefined, null, 1.5]], [null], [5], [Object.assign([1, 2], { x: 1 })]];
run('sum', a => sum(...a), ...sets); run('rest', a => rest(...a), ...sets); run('lead', a => rest('z', 0, ...a), ...sets); // Of what is no iterable, in the middle, the message is not V8's yet.
const iterable = sets.filter(([a]) => a !== null && a !== 5);
run('many', a => many(...a, 'end'), ...iterable); run('two', a => rest(...a, ...a), ...iterable);
const o = { k: 10, m(a, b) { return this.k + ':' + a + b + arguments.length; } };
run('method', a => o.m(...a), ...sets); run('leadmethod', a => o.m(7, ...a), ...sets); run('builtin', a => Math.max(...a), ...sets); run('push', a => { const r = []; r.push(...a); return r.length + ':' + r.join(); }, ...sets);
run('call', a => many.call(...a), ...sets); run('bound', a => many.bind(null, 'b')(...a), ...sets);
run('literal', (a, b) => { const r = [0, ...a, ...b, 9]; return r.length + ':' + r.join() + ':' + (1 in r); }, [[1], [2]], [[], []], [[1, , 3], 'xy'], [long, new Set([1])], [[1], null]);
run('self', () => { const a = [1, 2]; return [...a, ...a].join(); }, []);
run('notfn', a => { const f = 3; return f(...a); }, [[1]]); run('missing', a => o.none(...a), [[1]]);
class A { constructor(...a) { this.n = a.length; } who(...a) { return 'A' + a.length; } } class B extends A { constructor(...a) { super(...a, 1); } who(...a) { return 'B' + super.who(...a); } }
run('class', a => { const b = new B(...a); return b.n + b.who(...a); }, [[]], [[1, 2]], [long]); run('needsnew', a => A(...a), [[1]]);
run('change', () => { const a = [1, 2]; const f = (x, y, z) => { a.push(3); return x + y + (z ?? 0); }; return f(...a) + f(...a); }, []);
run('throws', a => { const f = (x) => { throw new RangeError('r' + x); }; return f(...a); }, [[1]], [[]]);
run('where', a => { const f = () => new Error('e').stack.split('\n').slice(1, 3).map(l => l.trim().replace(/(\(|at )[^ ]*[\\/]/, '$1')).join('|'); return f(...a); }, [[1]]);
console.log(out.join('\n'));
