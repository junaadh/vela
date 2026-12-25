// `process.moduleLoadList`: what is loaded of the library, in the order it was.
const { value, ...rest } = Object.getOwnPropertyDescriptor(process, 'moduleLoadList');
console.log(Array.isArray(value), rest);
const has = (id) => process.moduleLoadList.includes('NativeModule ' + id);
console.log(has('internal/errors'), has('zlib'), has('dgram'));
const before = process.moduleLoadList.length;
require('zlib');
console.log(has('zlib'), has('dgram'), process.moduleLoadList.length > before);
const after = process.moduleLoadList.length;
require('node:zlib');
console.log(process.moduleLoadList.length === after);
console.log(new Set(process.moduleLoadList).size === process.moduleLoadList.length);
console.log(process.moduleLoadList.every((entry) => /^(NativeModule|Internal Binding) \S+$/.test(entry)));
