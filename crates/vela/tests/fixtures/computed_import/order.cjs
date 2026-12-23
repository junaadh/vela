// Runs before late.mjs has its turn.
const { late } = require(['./late', 'mjs'].join('.'));
console.log('order', typeof late);
