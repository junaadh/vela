// What the members of a class made by napi_define_class look like, and values returned out of
// handle scopes that are closed. classes.txt is what Node 26 prints.
'use strict';
const addon = require('./classes.node');

const show = (title, object) => {
  console.log(title);
  for (const key of Reflect.ownKeys(object)) {
    const found = Object.getOwnPropertyDescriptor(object, key);
    const flags = ['writable', 'enumerable', 'configurable'].filter((flag) => found[flag]).join(' ');
    const parts = ['value', 'get', 'set'].filter((part) => typeof found[part] === 'function')
      .map((part) => `${part} ${typeof found[part].name} ${JSON.stringify(String(found[part].name))} ${found[part].length} ${Reflect.ownKeys(found[part]).map(String)}`);
    console.log(' ', String(key), flags, parts.join('; '));
  }
};
const { Thing, Nameless, Own } = addon;
show('prototype', Thing.prototype);
show('class', Thing);
show('exports', addon);
show('nameless', Nameless.prototype);
show('own constructor', Own.prototype);
const thing = new Thing();
console.log(thing.first(), thing.both, thing.read, thing.value, thing[5](), Thing.make(), Thing.count);
console.log(thing, Object.keys(thing), Object.keys(Thing.prototype));
for (const run of [() => thing.fail(), () => Thing.prototype.first.call({}), () => Thing.prototype.read, () => { thing.read = 1; }]) {
  try { console.log(run()); } catch (error) { console.log(error.name, error.message.replace(/#<\w+>/, 'it')); }
}
console.log(addon.closed(), addon.closedTwice());
let right = 0;
for (let i = 0; i < 200000; i++) if (addon.closed().text === 'still there' && addon.closedTwice() === 'from the outer') right++;
console.log(right);
