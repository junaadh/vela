// Writes to primitives: only an inherited setter, or a proxy above, can take one.
'use strict';
const out = [];
const show = (n, f) => { try { out.push(n + ' ' + f()); } catch (e) { out.push(n + ' ' + e.name + ' ' + e.message); } };
const log = [];
for (const C of [Number, String, Boolean, Symbol, BigInt, Object]) Object.defineProperty(C.prototype, 'v' + C.name, { set(x) { log.push(C.name + typeof this + String(this) + x); }, get() { return 7; }, configurable: true });
const vals = [5, 'str', true, Symbol('q'), 10n];
for (const o of vals) { for (const k of ['vNumber', 'vString', 'vBoolean', 'vSymbol', 'vBigInt', 'vObject', 'length', '0', 'none', 'toString']) show(typeof o + ' ' + k, () => { o[k] = 1; return 'ok'; }); show('named', () => { o.vObject = 2; return o.vObject; }); show('named none', () => { o.none = 2; }); show('named length', () => { o.length = 2; }); }
show('compound', () => { let n = 5; return n.vNumber += 1; });
show('log', () => log.join());
show('sloppy', () => Function('n', 'n.none = 1; n.vNumber = 2; n.length = 3; n[0] = 1; return "quiet"')('abc'));
show('Reflect', () => Reflect.set(Number.prototype, 'vNumber', 4, 5)); show('log', () => log.at(-1));
Object.setPrototypeOf(Boolean.prototype, new Proxy({}, { set(t, k, v, r) { log.push('proxy' + String(k) + typeof r); return k !== 'bad'; } }));
show('proxy', () => { true.zip = 1; return log.at(-1); });
Object.defineProperty(String.prototype, 'ro', { value: 1 }); show('read only', () => { 'a'.ro = 2; });
Object.defineProperty(String.prototype, 'go', { get() { return 1; } }); show('getter only', () => { 'a'.go = 2; });
module.exports = out.join('\n');
