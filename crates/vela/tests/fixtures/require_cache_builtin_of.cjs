const fs = require('fs');
const fake = {};
require.cache.fs = { exports: fake };
const name = ['f', 's'].join('');
console.log(require('fs') === fake, require(name) === fake, require('node:fs') === fs);
delete require.cache.fs;
console.log(require('fs') === fs, require(name) === fs);
