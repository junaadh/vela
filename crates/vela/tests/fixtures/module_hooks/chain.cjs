const { registerHooks } = require('module');
const { basename } = require('path');
const make = (name) => registerHooks({
  resolve(specifier, context, next) { console.log(name, 'resolve', specifier); const r = next(specifier, { ...context, [name]: 1 }); console.log(name, 'resolved', basename(r.url), Object.keys(context).join()); return r; },
  load(url, context, next) { console.log(name, 'load', basename(url), context.format); const r = next(url, context); console.log(name, 'loaded', r.format); return { ...r, source: String(r.source) + '\n// ' + name }; },
});
const a = make('a'), b = make('b'), c = make('c');
console.log(require('./dep.cjs'));
b.deregister();
b.deregister();
console.log(require('./dep2.cjs'));
import('./dep.mjs').then((ns) => {
  console.log(ns);
  a.deregister(); c[Symbol.dispose]();
  console.log(require('./dep3.cjs'));
  const { dep } = require('./dep.cjs');
  console.log(dep, a, Object.isFrozen(a));
});
