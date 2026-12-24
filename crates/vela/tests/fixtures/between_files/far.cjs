'use strict';
exports.throws = function throws(message) { throw new RangeError(message); };
exports.calls = function calls(f, ...rest) { return f(...rest); };
exports.guards = function guards(f, log) {
    try { return f(); } catch (error) { log.push('caught ' + error.message); return 'handled'; } finally { log.push('finally'); }
};
exports.passes = function passes(f, log) { try { return f(); } finally { log.push('passed'); } };
exports.count = function* count(to, f) { try { for (let i = 0; i < to; i++) yield f(i); } finally { f('end'); } };
exports.wait = async function wait(f) { const got = await f(); return f(got); };
exports.each = async function* each(items) { for await (const item of items) yield item * 2; };
exports.Base = class Base {
    constructor(n) { this.n = n; }
    get twice() { return this.over(2); }
    over(by) { return this.n * by; }
    static make(...args) { return new this(...args); }
};
exports.pick = function pick(word) {
    switch (word) { case 'far-one': return 1; case 'far-two': return 2; case 'shared text': return 3; default: return 0; }
};
exports.down = function down(f, n) { return f(n + 1); };
exports.stack = function stack() { return new Error('here').stack; };
exports.late = function late() { return function inner() { return function innermost() { return exports.stack(); }; }; };
exports.sloppy = Function('object', 'object.x = 1; return object.x');
