// Names nothing declares: properties of the global object, getters, vm contexts and script lexicals.
const lines = [];
{
const console = { log: (...parts) => lines.push(parts.map(String).join(' ')) };
const vm = require('vm'); const out = []; const show = (n, f) => { let r; for (let i = 0; i < 3; i++) { try { r = n + ' ' + String(f()); } catch (e) { r = n + ' ' + e.name + ' ' + e.message; } } out.push(r); };
globalThis.g1 = 1; show('read', () => g1); g1 = 2; show('written', () => [g1, globalThis.g1].join()); show('missing', () => nope); show('typeof missing', () => typeof nope); show('typeof', () => [typeof g1, typeof g1 === 'number', typeof undefined].join());
globalThis.nope = 5; show('now there', () => nope); delete globalThis.nope; show('gone again', () => nope); show('typeof gone', () => typeof nope);
imp = 3; show('implicit', () => [imp, Object.keys(globalThis).includes('imp'), delete globalThis.imp, typeof imp].join());
(function () { 'use strict'; show('strict write', () => { nothere = 1; }); show('strict own', () => { g1 = 9; return g1; }); })();
let calls = 0; Object.defineProperty(globalThis, 'acc', { configurable: true, get() { calls++; return this === globalThis ? calls : 'bad'; }, set(v) { calls = v * 10; } }); show('getter', () => acc); acc = 4; show('setter', () => acc); show('typeof getter', () => typeof acc); show('calls', () => calls);
Object.defineProperty(globalThis, 'half', { configurable: true, set(v) {} }); show('setter only', () => half); Object.defineProperty(globalThis, 'thr', { configurable: true, get() { throw new RangeError('t'); } }); show('getter throws', () => thr); show('typeof throws', () => typeof thr);
Object.defineProperty(globalThis, 'ro', { configurable: true, value: 7 }); ro = 8; show('read-only sloppy', () => ro); show('read-only strict', () => { 'use strict'; ro = 9; }); Object.defineProperty(globalThis, 'ro', { value: 7, writable: true }); ro = 10; show('writable now', () => ro);
Object.prototype.inh = 'i'; show('inherited', () => [inh, typeof inh].join()); inh = 'own'; show('own over inherited', () => [inh, Object.prototype.inh].join()); delete globalThis.inh; delete Object.prototype.inh; show('inherited gone', () => typeof inh);
show('not a function', () => g1()); show('nullish', () => { globalThis.nul = undefined; return nul.x; }); show('call', () => { globalThis.fn1 = function () { 'use strict'; return this; }; return fn1(); }); show('update', () => { g1 = 1; g1++; g1 += 5; ++g1; return g1; }); show('logical', () => { globalThis.lz = null; lz ??= 4; lz &&= 6; lz ||= 1; return lz; }); show('destructure', () => { [g1, globalThis.g2] = [11, 12]; ({ a: g1 = 3 } = {}); return [g1, g2].join(); }); show('for in', () => { for (g1 in { q: 1 }); return g1; }); show('undef compare', () => { globalThis.u = undefined; return u === undefined; });
show('order', () => { const l = []; Object.defineProperty(globalThis, 'ord', { configurable: true, set(v) { l.push('set' + v); } }); ord = (l.push('value'), 1); return l.join(); });
const ctx = vm.createContext({ g1: 'ctx', out }); show('context', () => vm.runInContext('g1', ctx)); show('context fn', () => vm.runInContext('(function () { return typeof acc + typeof g1 + g1; })', ctx)()); show('main after', () => g1); show('context write', () => { vm.runInContext('g1 = 5; made = 6', ctx); return [ctx.g1, ctx.made, typeof made].join(); }); ctx.back = () => g1; show('main function from a context', () => vm.runInContext('back()', ctx));
show('indirect eval', () => (0, eval)('g1 = 21; typeof g1 + g1')); show('Function', () => new Function('return g1')());
const r = () => [typeof lex, (() => { try { return lex; } catch (e) { return e.name; } })()].join(); show('before a script let', r); globalThis.lex = 'prop'; show('property', r); vm.runInThisContext('let lex = "lexical"; const con = 1; var va = 2;'); show('after a script let', r); show('script const', () => { con = 2; }); show('script var', () => { va = 3; return va + globalThis.va; }); lex = 'set'; show('lexical written', () => [lex, globalThis.lex].join()); show('others still', () => [g1, typeof nope, (g1 = 4, g1), globalThis.g1].join());
class X { static #p = 1; m() { return g1; } } show('method', () => new X().m()); show('stack', () => { try { missingOne; } catch (e) { return e.stack.split('\n')[1].replace(/.*[\\/(]/, ''); } });
(async () => { globalThis.as = 1; await null; as = 2; })(); function* gen() { yield g1; g1 = 'g'; yield g1; } show('generator', () => [...gen()].join());
module.exports = out.join('\n');
}
module.exports = lines.join('\n').trimEnd();
