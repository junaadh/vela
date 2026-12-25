'use strict';
// Reads of `object[symbol]` and `object.name` where the symbol or the object is a module's own
// name: what it finds, whatever was found there before.
const kState = Symbol('kState');
const kOther = Symbol('kOther');
const table = { a: 1, b: 2 };
let key = kState;
let holder = { a: 'first' };

const read = (object) => object[kState];
const readKey = (object) => object[key];
const readTable = () => table.a;
const readHolder = () => holder.a;
const show = (name, f) => {
  let result;
  try { result = f(); } catch (error) { result = `${error.name}: ${error.message}`; }
  console.log(name, result);
};
const warm = (f, ...args) => { for (let i = 0; i < 200; i++) f(...args); };

class Own { constructor(value) { this[kState] = value; } }
class Inherits {}
Inherits.prototype[kState] = 'inherited';
class Getter { get [kState]() { return 'getter ' + (this === getter); } }
const getter = new Getter();
const own = new Own(1);
warm(read, own);
show('own', () => read(own));
own[kState] = 2;
show('changed', () => read(own));
show('another structure', () => read({ x: 1, [kState]: 3 }));
show('inherited', () => { warm(read, new Inherits()); return read(new Inherits()); });
Inherits.prototype[kState] = 'inherited, changed';
show('inherited, changed', () => read(new Inherits()));
show('getter', () => { warm(read, getter); return read(getter); });
show('absent', () => { warm(read, {}); return read({}); });
show('array', () => read(Object.assign([1], { [kState]: 'on an array' })));
show('function', () => read(Object.assign(() => {}, { [kState]: 'on a function' })));
show('string', () => read('text'));
show('undefined', () => read(undefined));
show('null', () => read(null));
show('proxy', () => read(new Proxy(own, { get: (target, name) => String(name) })));
show('proxy of nothing', () => read(new Proxy(own, {})));
delete own[kState];
show('deleted', () => read(own));
own[kState] = 'again';
show('again', () => read(own));

const both = { [kState]: 'state', [kOther]: 'other', 1: 'one', name: 'by name' };
warm(readKey, both);
show('key', () => readKey(both));
key = kOther;
show('another symbol', () => readKey(both));
key = 1;
show('a number', () => readKey(both));
show('a number, of an array', () => readKey(['zero', 'one']));
key = 'name';
show('a string', () => readKey(both));
key = { toString() { return 'name'; } };
show('an object', () => readKey(both));

warm(readTable);
show('table', readTable);
table.a = 'changed';
show('table, changed', readTable);
delete table.a;
show('table, deleted', readTable);
Object.defineProperty(table, 'a', { get: () => 'accessor', configurable: true });
show('table, accessor', readTable);
warm(readHolder);
holder = { b: 0, a: 'second' };
show('another holder', readHolder);
holder = 'text';
show('a string', readHolder);
holder = undefined;
show('no holder', readHolder);

const early = () => late.a;
const earlyKey = () => both[kLate];
show('object before its declaration', early);
show('key before its declaration', earlyKey);
const late = { a: 'late' };
const kLate = kOther;
show('object after it', early);
show('key after it', earlyKey);
