// `f.apply(t, arguments)` in functions that do little else with their `arguments`, with every
// kind of `apply`: Function.prototype's takes the arguments as they came, one of the program's
// own must get an `arguments` object, the same each time.
const show = (name, ...values) => console.log(name, ...values);
const list = (...values) => values.length + ':' + values.map(String).join();
const tell = function () { return [this === undefined ? 'none' : typeof this, arguments.length, ...arguments].join(); };

function plain() { return list.apply(null, arguments); }
function strict() { 'use strict'; return tell.apply(this, arguments); }
function named(a, b) { return a + b + ' ' + list.apply(a, arguments); }
function counted(a) { return arguments.length > 1 ? list.apply(null, arguments) : 'few ' + arguments.length + a; }
function defaults(a, b = list.apply(null, arguments)) { return a + ' ' + b; }
function twice() { return list.apply(null, arguments) + ' ' + list.apply(null, arguments); }
show('plain', plain(), plain(1), plain(1, undefined, 'x'));
show('strict', strict(), strict(1, 2), strict.call({}, 3));
show('named', named(1), named(1, 2), named(1, 2, 3));
show('counted', counted(), counted(1), counted(1, 2));
show('defaults', defaults(1), defaults(1, undefined, 3), defaults(1, 2));
show('twice', twice(1, 2));
show('lengths', plain.length, named.length, defaults.length);

// Parameters that change: a sloppy function's arguments follow, a strict one's do not.
function follows(a) { a = 'new'; return list.apply(null, arguments) + arguments.length; }
function stays(a) { 'use strict'; a = 'new'; return list.apply(null, arguments) + arguments.length; }
function leads(a) { arguments[0] = 'set'; return a + list.apply(null, arguments); }
show('changes', follows('old'), stays('old'), leads('old'));

// An apply of one's own.
const seen = [];
const own = { apply(self, given) { seen.push(given); given.extra = (given.extra ?? 0) + 1; return [Object.prototype.toString.call(given), given.length, given.extra, typeof Object.getOwnPropertyDescriptor(given, 'callee').value, Array.isArray(given)].join(); } };
function mine(a) { return own.apply(null, arguments); }
function mineStrict(a) { 'use strict'; try { return own.apply(null, arguments); } catch (error) { return error.name; } }
function both(a) { const one = own.apply(null, arguments), two = list.apply(null, arguments), three = own.apply(null, arguments); return [one, two, three, seen.at(-1) === seen.at(-2)].join(' '); }
const grows = { apply(self, given) { given.length = 3; given[1] = 'put'; } };
function grown() { 'use strict'; grows.apply(null, arguments); return arguments.length + ' ' + list.apply(null, arguments); }
show('own', mine(1, 2), mine());
show('own strict', mineStrict(1, 2));
show('both', both(1, 2));
show('grown', grown('a', 'b'));
show('callee', seen[0].callee === mine);

// The order: what apply is, then the arguments; and a getter is asked once.
const order = [];
const asked = { get apply() { order.push('get'); return Function.prototype.apply; } };
const late = function (...values) { return 'late ' + values; };
function ordered() { try { return asked.apply(order.push('this'), arguments); } catch (error) { return error.name + ' ' + order; } }
show('order', ordered(1));
function swaps() { return late.apply((late.apply = () => 'swapped', null), arguments); }
show('swaps', swaps(1, 2), swaps(1, 2));
delete late.apply;

// Other targets.
const bound = list.bind(null, 'first');
const proxied = new Proxy(list, { apply(target, self, given) { given.push(Array.isArray(given)); return target(...given); } });
function toBound() { return bound.apply(null, arguments); }
function toProxy() { return proxied.apply(null, arguments) + ' ' + arguments.length; }
function toMax() { return Math.max.apply(Math, arguments); }
function toPush(...rest) { const all = ['z']; all.push.apply(all, arguments); return all.join(); }
function nested() { return list.apply(list.apply(null, arguments), arguments); }
function inArrow() { return (() => list.apply(null, arguments) + arguments.length)(); }
function optional(f) { return f?.apply(null, arguments); }
show('targets', toBound(1, 2), toProxy(1), toMax(3, 9, 4), toPush(1, 2), nested(1, 2), inArrow(1, 2), optional(undefined, 1), optional(tell, 1));
class Base { m() { return 'base ' + this.name + list.apply(null, arguments); } }
class Derived extends Base { name = 'd'; m() { return super.m.apply(this, arguments); } static make() { return Reflect.construct(this, arguments).m.apply({ name: 'o' }, arguments); } }
show('classes', new Derived().m(1, 2), Derived.make(5));
function* generates() { yield list.apply(null, arguments); yield arguments.length; }
show('generator', [...generates(1, 2)]);
(async function () { await null; show('async', list.apply(null, arguments)); })(1, 2);

// Errors, and where.
const where = (error) => error.name + ': ' + error.message + ' ' + error.stack.split('\n').filter((line) => line.includes('apply_arguments.cjs')).slice(0, 2).map((line) => line.replace(/\(?\/.*\//, '').trim()).join(' | ');
let missing;
function onMissing() { return missing.apply(null, arguments); }
function onNumber() { return (5).apply(null, arguments); }
function thrower() { throw new Error('inside ' + arguments.length); }
function through() { return thrower.apply(this, arguments); }
for (const f of [onMissing, onNumber, through]) try { f(1, 2); } catch (error) { show(f.name, where(error)); }

// Function.prototype.apply itself replaced.
const real = Function.prototype.apply;
Function.prototype.apply = function (self, given) { return 'patched ' + Object.prototype.toString.call(given) + given.length; };
const patched = plain(1, 2) + ' ' + named(1, 2);
Function.prototype.apply = real;
show('patched', patched, plain(1, 2));
