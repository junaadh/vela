'use strict';
const { inspect } = require('node:util');
sessionStorage.b = '1';
sessionStorage.a = 'x';
sessionStorage.setItem('10', 3);
console.log(inspect(sessionStorage));
console.log(inspect({ x: { y: { z: sessionStorage } } }));
sessionStorage.clear();
console.log(sessionStorage);
