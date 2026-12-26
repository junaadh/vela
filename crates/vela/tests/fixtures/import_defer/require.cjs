const passes = require('./passes.mjs');
console.log('required', passes.uses[Symbol.toStringTag]);
console.log(passes.uses.x);
import('./passes.mjs').then(async (again) => console.log(again.uses === passes.uses, (await import('./uses.mjs')).x));
