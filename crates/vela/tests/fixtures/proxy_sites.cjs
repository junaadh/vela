// Proxies at places that have met ordinary objects, plain ones first: every trap still runs.
const log = [];
const handler = {
  get(t, k, r) { log.push('get ' + String(k)); return Reflect.get(t, k, r); },
  set(t, k, v, r) { log.push('set ' + String(k)); return Reflect.set(t, k, v, r); },
  has(t, k) { log.push('has ' + String(k)); return Reflect.has(t, k); },
  deleteProperty(t, k) { log.push('delete ' + String(k)); return Reflect.deleteProperty(t, k); },
  defineProperty(t, k, d) { log.push('define ' + String(k)); return Reflect.defineProperty(t, k, d); },
  getPrototypeOf(t) { log.push('proto'); return Reflect.getPrototypeOf(t); },
  ownKeys(t) { log.push('keys'); return Reflect.ownKeys(t); },
};
const read = (o) => o.x;
const absent = (o) => o.nothing;
const inherited = (o) => o.toString;
const write = (o, v) => { o.x = v; return o; };
const add = (o) => { o.fresh = 1; return o; };
const method = (o) => o.hasOwnProperty('x');
const index = (o, k) => o[k];
const remove = (o) => delete o.x;
const has = (o) => 'x' in o;
const steps = [read, absent, (o) => inherited(o) === Object.prototype.toString, (o) => write(o, 2).x, (o) => add(o).fresh, method,
  (o) => index(o, 'x'), has, (o) => Object.keys(o).join(), (o) => o instanceof Object, remove, read];
for (const step of steps) {
  for (let i = 0; i < 50; i++) { step({}); step({ x: i }); }
  for (const target of [{}, { x: 1 }, Object.create(null), Object.create({ x: 'up' }), [1, 2]]) {
    log.length = 0;
    let result;
    try { result = step(new Proxy(target, handler)); } catch (error) { result = `${error.name}: ${error.message}`; }
    console.log(steps.indexOf(step), result, log.join('; '));
  }
}
// One in the chain, a callable one, one of a proxy, and a revoked one.
const below = Object.create(new Proxy({ x: 'proxied' }, handler));
log.length = 0;
console.log(read({ x: 1 }), read(below), absent(below), write(below, 5).x, log.join('; '));
function F() {}
F.x = 'function';
const called = new Proxy(F, handler);
log.length = 0;
console.log(read(F), read(called), typeof called, new called() instanceof F, log.join('; '));
log.length = 0;
console.log(read(new Proxy(new Proxy({ x: 'two' }, handler), handler)), log.join('; '));
const { proxy, revoke } = Proxy.revocable({ x: 1 }, {});
console.log(read(proxy), revoke());
for (const step of [read, (o) => write(o, 1), has, method]) {
  try { step(proxy); } catch (error) { console.log(error.name, error.message); }
}
class Private { #p = 1; static peek(o) { return o.#p; } }
Private.peek(new Private());
try { Private.peek(new Proxy(new Private(), {})); } catch (error) { console.log(error.name, error.message); }
console.log(JSON.stringify(new Proxy({ a: 1, b: [2] }, {})), { ...new Proxy({ a: 1 }, handler) });
