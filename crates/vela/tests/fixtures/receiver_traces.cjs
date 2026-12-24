// Whose method a trace says a function is, when the call reached it through another. Node's output.
function at() { return new Error('x').stack.split('\n')[1].trim().replace(/\(.*[\\/]/, '('); }
const o = { at };
class Q {}
const q = new Q();
const bound = at.bind(o);
const p = new Proxy(at, {});
console.log(at(), o.at(), bound(), bound.bind(q)(), [bound][0]());
console.log(at.call(q), at.apply(q, []), Reflect.apply(at, q, []), at.call(1), at.bind(q).call(o), bound.apply(q));
console.log(p(), p.call(q), p.apply(q, []), Reflect.apply(p, q, []), p.bind(q)(), [1].map(at, q), [1].map(bound), [1].map(p, q));
console.log({ p }.p(), { bound }.bound(), new Proxy(bound, {})(), new Proxy(p, {}).call(q));
const h = { apply: at, get: at, construct() { return [at.call(this)]; } };
console.log(new Proxy(at, h)(), new Proxy({}, h).x, new (new Proxy(Q, h))());
const trapped = new Proxy(at, h);
console.log(Reflect.apply(trapped, q, []), [1].map(new Proxy(at, h)));
