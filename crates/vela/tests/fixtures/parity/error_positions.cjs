const out = []; const show = (...parts) => out.push(parts.join(" ")); const u = undefined, o = { a: undefined, f: 1, n: null };
const t = (n, f) => { try { f(); show(n, 'none'); } catch (e) { show(n, '|', e.message, '|', (e.stack.split('\n').find(l => l.includes('error_positions.cjs')) || '').replace(/.*error_positions\.cjs:/, '')); } };
t('member', () => o.a.name);
t('chain', () => o.a.b.c.d);
t('index', () => o.a['x']);
t('indexvar', () => { const k = 'q'; return o.n[k]; });
t('call undefined', () => o.a());
t('method missing', () => o.nope(1));
t('call number', () => o.f());
t('local call', () => u());
t('set', () => { o.a.z = 1; });
t('set index', () => { o.n['z'] = 1; });
t('new', () => new o.f());
t('new local', () => { new u(); });
t('destructure', () => { const { x } = o.a; });
t('destructure param', () => (({ x }) => x)(o.n));
t('iterate', () => { for (const q of o.f) ; });
t('spread', () => [...o.f]);
t('spread undef', () => [...o.a]);
t('array destructure', () => { const [z] = o.f; });

t('tdz', () => { q1; let q1 = 1; });
t('const assign', () => { u = 1; });
t('in', () => 'x' in o.f);
t('instanceof', () => o instanceof o.f);
t('symbol', () => `${Symbol('s')}`);
t('bigint mix', () => 1n + 1);
t('private', () => { class A { #p; static r(z) { return z.#p; } } A.r({}); });

t('frozen', () => { 'use strict'; Object.freeze(o.nn = { q: 1 }).q = 2; });
t('class call', () => { class K {} K(); });


t('optional', () => o.a?.b.c + o.a.b);
t('json', () => JSON.parse('{bad'));
t('toFixed', () => (1).toFixed(200));
t('arr len', () => new Array(-1));
t('reduce', () => [].reduce((a, b) => a));
t('getter', () => { const g = { get x() { return o.a.y; } }; g.x; });
class E1 extends Error { constructor(m) { super(m); this.k = 1; } } class E2 extends E1 {} class E3 extends E2 { constructor() { super('m'); } }
t('E1', () => { throw new E1('m'); }); t('E2', () => { throw new E2('m'); }); t('E3', () => { throw new E3(); });
function Old(m) { this.x = Error.call(this, m); throw this.x; } t('old', () => new Old('m'));
t('reflect', () => { throw Reflect.construct(Error, ['m'], E1); });
show("end");
module.exports = out.join("\n");
