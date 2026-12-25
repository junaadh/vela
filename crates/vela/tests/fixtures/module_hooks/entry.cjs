console.log('hello WORLD', require('./who.cjs'), require.main === module, module.id === __filename);
import('./who.mjs').then(console.log);
