// Date.prototype changed and put back between operations.
const lines = [];
{
const console = { log: (...parts) => lines.push(parts.map(String).join(' ')) };
const out = []; const show = (n, f) => { try { out.push(n + ' ' + String(f())); } catch (e) { out.push(n + ' ' + e.name + ' ' + e.message); } };
const a = new Date(5), b = new Date(9); const all = (n) => { show(n, () => [b - a, a < b, a >= b, +a, -a, Number(b), a * 2, b % a, a ** 2, a | 0, ~a, a - '1'].join()); show(n + ' big', () => a - 1n); show(n + ' less', () => a < 7n); show(n + ' sym', () => a - Symbol('s')); };
all('plain');
const { valueOf } = Date.prototype, prim = Object.getOwnPropertyDescriptor(Date.prototype, Symbol.toPrimitive);
Date.prototype.format = function () { return 'f'; }; all('method added');
Date.prototype.getTime = () => 77; all('getTime patched');
Date.prototype.valueOf = function () { return 100; }; all('valueOf patched');
Date.prototype.valueOf = valueOf; all('valueOf back');
Object.defineProperty(Date.prototype, 'valueOf', { configurable: true, get() { return () => 3; } }); all('valueOf getter');
Object.defineProperty(Date.prototype, 'valueOf', { configurable: true, writable: true, enumerable: false, value: valueOf }); all('valueOf data again');
Object.defineProperty(Date.prototype, Symbol.toPrimitive, { configurable: true, value: (hint) => hint.length }); all('toPrimitive patched');
delete Date.prototype[Symbol.toPrimitive]; all('toPrimitive gone');
Object.prototype[Symbol.toPrimitive] = () => 8; all('inherited'); delete Object.prototype[Symbol.toPrimitive];
Object.defineProperty(Date.prototype, Symbol.toPrimitive, prim); all('toPrimitive back');
delete Date.prototype.valueOf; show('valueOf gone', () => +a); Date.prototype.valueOf = valueOf; all('end');
a.valueOf = () => 50; show('own', () => b - a); show('invalid', () => [new Date(NaN) - b, +new Date(NaN), new Date(NaN) < b].join()); show('sub', () => new (class extends Date { valueOf() { return 4; } })(9) - b); show('set', () => { b.setTime(12); return +b; });
let n = 0; for (let i = 0; i < 300; i++) { if (i === 200) Date.prototype.valueOf = () => 1; n += b - 1; } show('patched in a loop', () => n);
module.exports = out.join('\n');
}
module.exports = lines.join('\n').trimEnd();
