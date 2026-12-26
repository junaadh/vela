// `--expose-gc` set by the program: contexts made from then on have `gc`, as does none before.
const v8 = require('node:v8');
const vm = require('node:vm');

const early = vm.createContext({});
console.log(typeof globalThis.gc, vm.runInNewContext('typeof gc'));
v8.setFlagsFromString('--expose-gc');
console.log(typeof globalThis.gc, vm.runInThisContext('typeof gc'), vm.runInContext('typeof gc', early));
const context = vm.createContext({});
const gc = vm.runInContext('gc', context);
console.log(typeof gc, gc.name, gc.length, gc(), vm.runInContext('typeof globalThis.gc', context), 'gc' in context);
console.log(Object.keys(gc), 'prototype' in gc);
console.log(vm.runInNewContext('gc') === gc, vm.runInNewContext('typeof gc', { gc: 5 }));

let held = { big: new Array(1000) };
const ref = new WeakRef(held);
held = null;
setTimeout(async () => {
  gc();
  console.log(ref.deref());
  console.log(await gc({ execution: 'async' }));
  v8.setFlagsFromString('--no_expose_gc');
  console.log(vm.runInNewContext('typeof gc'), typeof gc, vm.runInContext('typeof gc', context));
}, 1);
