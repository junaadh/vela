// `instanceof` with a `Symbol.hasInstance` that a getter or a proxy gives.
const lines = [];
const t = (n, f) => { let r; try { r = f(); } catch (e) { r = '! ' + e.name; } lines.push([n, typeof r, String(r)].join(' ')); };
class P {} const X = new Proxy(P, {}); class Q extends P {} Object.setPrototypeOf(Q, X); class R extends X {}
t('instanceof chain', () => new Q() instanceof Q); t('extends proxy', () => new R() instanceof R); t('direct proxy', () => new P() instanceof X); t('if', () => { if ({} instanceof Q) return 'yes'; return 'no'; }); t('not', () => !(new Q() instanceof Q)); t('trap', () => { const log = []; const T = new Proxy(P, { get(t, k, r) { log.push(String(k)); return Reflect.get(t, k, r); } }); class S extends T {} log.length = 0; const r = new S() instanceof S; return r + ' ' + log.join(); });
t('getter', () => { class G { static get [Symbol.hasInstance]() { return (v) => v === 5; } } return [5 instanceof G, 6 instanceof G].join(); });
t('own', () => { const o = { __proto__: new Proxy({ [Symbol.hasInstance]: (v) => v }, {}) }; return [1 instanceof o, 0 instanceof o].join(); });
module.exports = lines.join('\n');
