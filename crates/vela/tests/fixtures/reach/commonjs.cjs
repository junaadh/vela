const path = require('node:path');
const Module = require('node:module');
const data = require('./data.json');
const required = require('./required.cjs');
const vm = require('node:vm');
const v8 = require('node:v8');
console.log(data.a, required.b, path.basename(module.filename), Module.builtinModules.length > 0);
console.log(vm.runInNewContext('x + 1', { x: 1 }), v8.deserialize(v8.serialize([1])), eval('1 + 1'), new Function('a', 'return a')(3));
console.log([3, 1, 2].sort((a, b) => a - b), [1, 2].map((x) => x * 2), JSON.stringify({ a: 1n }, (k, v) => (typeof v === 'bigint' ? String(v) : v)));
