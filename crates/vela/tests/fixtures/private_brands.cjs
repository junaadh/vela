const t = (n, f) => { try { console.log(n, f()); } catch (e) { console.log(n, e.name, e.message); } };
class A { #f = 1; #m() { return 1; } get #g() { return 2; } set #s(v) {} static #sm() { return 3; } static get #sg() { return 4; } static #sf = 5;
  static f(o) { return o.#f; } static m(o) { return o.#m(); } static mr(o) { return o.#m; } static g(o) { return o.#g; } static s(o) { o.#s = 1; } static mw(o) { o.#m = 1; } static gw(o) { o.#g = 1; } static sr(o) { return o.#s; }
  static sm(o) { return o.#sm(); } static sg(o) { return o.#sg; } static sf(o) { return o.#sf; } static fw(o) { o.#f = 1; } static swf(o) { o.#sf = 1; } static smw(o) { o.#sm = 1; } static fc(o) { return o.#f(); } static inc(o) { o.#g++; } }
for (const k of ['f', 'm', 'mr', 'g', 's', 'mw', 'gw', 'sr', 'sm', 'sg', 'sf', 'fw', 'swf', 'smw', 'inc']) for (const [n, o] of [['obj', {}], ['null', null], ['undef', undefined], ['num', 1], ['own', k[0] === 's' && k !== 's' && k !== 'sr' ? A : new A()]]) t(k + ' ' + n, () => A[k](o));
const B = class { static #s() {} static s(o) { o.#s(); } }; t('B', () => B.s({}));
const E = class { #m() {} static m(o) { o.#m(); } }; t('E', () => E.m({}));
const J = class K { #m() {} static m(o) { o.#m(); } }; t('J', () => J.m({}));
class D { static name = 'zz'; #m() {} static m(o) { o.#m(); } } t('D', () => D.m({}));
const o = { x: class { #m() {} static m(o) { o.#m(); } } }; t('o', () => o.x.m({}));
