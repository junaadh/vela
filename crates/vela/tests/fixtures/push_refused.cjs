'use strict';
// What `push` and `pop` say of arrays that refuse, called in every way.
const show = (n, f) => { try { console.log(n, f()); } catch (e) { console.log(n, e.message, e.stack.split('\n').slice(1, 4).filter((l) => !l.includes('node:')).map((l) => l.trim().replace(/\/.*\//, '')).join(' < ')); } };
show('push', () => Object.freeze([]).push(1));
show('pop', () => Object.freeze([1]).pop());
show('sealed pop', () => Object.seal([1]).pop());
show('push many', () => Object.freeze([]).push(...[1, 2]));
show('push call', () => Array.prototype.push.call(Object.freeze([]), 1));
show('push apply', () => Array.prototype.push.apply(Object.freeze([1]), [1]));
show('push spread sealed', () => Object.preventExtensions([1]).push(...[1, 2]));
show('pop call', () => Array.prototype.pop.call(Object.freeze([1])));
show('pop empty', () => Object.freeze([]).pop());
show('push none', () => Object.freeze([]).push());
show('push nothing', () => Object.freeze([1]).push());
show('sealed hole', () => { const a = Object.seal([1, , ]); return [a.pop(), a.length, 1 in a].join(); });
show('closed', () => { const a = Object.preventExtensions([1, 2]); a.pop(); return a.length + a.push(); });
show('unshift', () => Object.freeze([1]).unshift(1));
