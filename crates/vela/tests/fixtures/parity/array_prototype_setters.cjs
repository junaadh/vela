// Writes to an index or a name an array lacks ask its prototypes first: a setter on
// `Array.prototype` runs (and keeps the value off the array), as do reads past the end.
let log = '';
Object.defineProperty(Array.prototype, 'named', { set(v) { log += 'named set ' + v + '\n'; }, get() { return 'proto'; }, configurable: true });
Object.defineProperty(Array.prototype, '3', { set(v) { log += 'index set ' + v + '\n'; }, get() { return 'p3'; }, configurable: true });
const a = [];
a.named = 1;
a[3] = 2;
const b = [0, 1, 2];
b[3] = 'x';
const c = [0, 1, 2];
c.push('pushed');
const result = [a.named, a[3], a.length, Object.keys(a), b.length, b[3], Object.keys(b), c.length, Object.keys(c)];
// Built-ins create their elements: no setter runs.
const m = /(a)(b)?/.exec('ab');
const d = [m.length, m[1], m[2]];
delete Array.prototype[3];
delete Array.prototype.named;
const own = [1, 2];
own[3] = 'own';
module.exports = log + JSON.stringify(result) + '\n' + JSON.stringify(d) + '\n' + JSON.stringify(own);
