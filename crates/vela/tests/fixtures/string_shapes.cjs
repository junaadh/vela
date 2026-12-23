// The length, name and prototype of every String and String.prototype method.
const show = (label, owner) => {
  for (const key of Reflect.ownKeys(owner).map(String).sort()) {
    const d = Object.getOwnPropertyDescriptor(owner, key);
    if (!d || typeof d.value !== 'function') continue;
    console.log(label, key, d.value.name, d.value.length, Object.hasOwn(d.value, 'prototype'), +d.writable, +d.enumerable, +d.configurable);
  }
};
console.log('String', String.length, String.name);
show('static', String);
show('proto', String.prototype);
console.log([...'a1b2'.matchAll(/\d/g)].map((m) => m[0]).join(), 'aXa'.replace('X', '-'), 'aaa'.replaceAll('a', 'b'),
  'abc'.search('c'), 'a,b'.split(',').join('|'), 'ab'.match('b')[0], 'abc'.indexOf('c'), 'abc'.padStart(5, '-'));
for (const name of ['match', 'replace', 'split', 'matchAll', 'replaceAll', 'search']) {
  try { String.prototype[name].call(null, 'a'); } catch (e) { console.log(name, e.name); }
  try { new String.prototype[name]('a'); } catch (e) { console.log(name, 'new', e.name); }
}
