// A built-in's name in `require.cache`, for literal `require`s of the main file.
const real = require('fs');
require.cache.fs = { exports: 'stand in' };
console.log(require('fs'), require('node:fs') === real);
delete require.cache.fs;
console.log(require('fs') === real);
const { createRequire } = require('module');
require.cache.path = { exports: 'another' };
console.log(require('path'), createRequire(__filename)('path'), typeof require('node:path').join);
