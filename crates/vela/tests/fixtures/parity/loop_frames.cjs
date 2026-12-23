// The method in a trace when its callback was compiled at run time, and the global object's tag.
const f = new Function('throw new RangeError("x")'); const line = (g) => { try { g(); } catch (e) { return e.stack.split('\n').map((l) => l.trim().split(' ')[1]).filter((n) => /^(Array|String)\./.test(n)).join(); } };
const tag = function () { return Object.prototype.toString.call(this); };
module.exports = [line(() => [1].map(f)), line(() => [1].forEach(f)), line(() => [1].filter(f)), line(() => 'a'.replace('a', f)), line(() => 'a'.replaceAll('a', f)), String(globalThis), tag(), [1].map(tag)[0], 'a'.replace('a', tag), JSON.stringify(Object.getOwnPropertyDescriptor(globalThis, Symbol.toStringTag))].join(' | ');
