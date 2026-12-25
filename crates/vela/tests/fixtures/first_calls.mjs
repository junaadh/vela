// Functions first called in every way there is: each is compiled only then.
import { strict as assert } from 'node:assert';

const places = error => error.stack.split('\n').slice(0, 4).map(line => line.replace(/\(?file:.*\//, '(').replace(/\)?$/, ')'));

function declared(a, b = 2, ...rest) { return a + b + rest.length; }
const show = (name, value) => console.log(name, value);

show('before', [declared.name, declared.length, String(declared), Object.keys(declared)]);
show('call', declared(1, 2, 3));
show('again', declared(1));

function recursive(n) { return n === 0 ? 0 : 1 + recursive(n - 1); }
show('recursive', recursive(50));
function even(n) { return n === 0 || odd(n - 1); }
function odd(n) { return n !== 0 && even(n - 1); }
show('mutual', [even(10), odd(10)]);

show('map', [3, 1, 2].map(function double(x) { return x * 2; }));
show('sort', [3, 1, 2].sort((a, b) => a - b));
show('replace', 'abc'.replace(/b/, match => match.toUpperCase()));
show('from', Array.from({ length: 2 }, (_, i) => i));
show('json', JSON.stringify({ toJSON() { return { a: 1 }; } }));
show('valueOf', { valueOf() { return 4; } } * 2);
show('toString', `${{ toString() { return 'text'; } }}`);
show('apply', Reflect.apply(function () { return this.x; }, { x: 5 }, []));
show('bind', (function (a, b) { return [this, a, b]; }).bind(1, 2)(3));

class Base { #secret = 7; constructor(x) { this.x = x; } get secret() { return this.#secret; } static make() { return new this(1); } }
class Derived extends Base { constructor() { super(8); } get secret() { return super.secret + 1; } set value(v) { this.v = v; } }
const made = new Derived();
made.value = 9;
show('class', [made.secret, made.x, made.v, Derived.make().x, made instanceof Base]);
class Quiet extends Base {}
show('default constructor', new Quiet(6).x);
show('new', new (function Made() { this.at = new.target.name; })());
show('proxy', new Proxy({}, { get(_, name) { return `got ${name}`; } }).any);

function* numbers() { try { yield 1; yield 2; } finally { show('closed', true); } }
for (const n of numbers()) { show('yielded', n); break; }
const iterable = { *[Symbol.iterator]() { yield* [1, 2]; } };
show('spread', [...iterable]);

function thrower() { throw new TypeError('thrown'); }
function outer() { thrower(); }
try { outer(); } catch (error) { show('places', places(error)); }
try { outer(); } catch (error) { show('places again', places(error)); }
try { [1].forEach(function each() { null.x; }); } catch (error) { show('in forEach', places(error)); }
try { Base(); } catch (error) { show('class call', error.message); }
function deep() { return deep() + 1; }
try { deep(); } catch (error) { show('deep', error instanceof RangeError); }

let counter = 0;
const count = () => ++counter;
for (let i = 0; i < 1000; i++) count();
show('counted', counter);
const closures = [1, 2, 3].map(n => () => n);
show('closures', closures.map(f => f()));
const maker = () => () => 1;
show('made anew', [maker() === maker(), maker === maker]);
show('eval', (0, eval)('(function inEval(f) { return f(20, 1); })')(declared));

async function later(x) { await null; return x; }
async function* parts() { yield later(1); yield 2; }
for await (const part of parts()) show('part', part);
show('all', await Promise.all([later(1), later(2)]));
await assert.rejects(async () => { await null; thrower(); }, error => { show('rejected', places(error).slice(0, 2)); return true; });
setTimeout(function timer() { show('timer', new Error('here').stack.split('\n')[1].replace(/\(.*\//, '(')); }, 1);
queueMicrotask(() => show('microtask', true));
process.on('exit', code => show('exit', code));
