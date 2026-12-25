const { lazy } = require('./lib.cjs'); exports.who = [module.parent === undefined, require.main === undefined, __filename.slice(-7)]; exports.i = () => import('./sub-y.mjs');
