const { registerHooks } = require('module');
const h = registerHooks({
  resolve(specifier, context, next) {
    if (specifier === 'fs' || specifier === 'node:fs') return { url: 'mock:fs', format: 'commonjs', shortCircuit: true };
    if (specifier === 'left-pad') return { url: 'node:path', format: 'builtin', shortCircuit: true };
    return next(specifier, context);
  },
  load(url, context, next) {
    if (url === 'mock:fs') return { format: 'commonjs', source: 'exports.mocked = true; exports.id = module.id; exports.filename = __filename; exports.dirname = __dirname', shortCircuit: true };
    const r = next(url, context);
    if (url.endsWith('esm.js') || url.endsWith('dep.mjs')) return { ...r, format: 'module', source: "export const changed = import.meta.url.split('/').pop(); export default 1;" };
    return r;
  },
});
console.log(require('fs'), require('node:fs') === require('fs'));
console.log(require('left-pad') === require('path'));
console.log(require.resolve('fs'), require.resolve('node:os'), require.resolve('os'), require.resolve('left-pad'));
console.log(require('./dep.mjs'), require('./esm.js'));
console.log(require('./a.ts'));
console.log(require('./dep.json'));
console.log(process.getBuiltinModule('fs').mocked);
h.deregister();
console.log(require('fs').mocked, typeof require('node:fs').readFileSync, require('./dep.mjs').changed);
