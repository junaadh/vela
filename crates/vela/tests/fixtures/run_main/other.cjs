const { runMain } = require('node:module');
runMain(__dirname + '/again.mjs');
runMain('./dep.mjs');
for (const missing of ['./none.mjs', 1]) {
  try { runMain(missing); } catch (error) { console.log(error.code, error.message); }
}
console.log('end');
