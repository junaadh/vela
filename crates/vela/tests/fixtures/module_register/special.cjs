const { createRequire } = require('node:module');
const { basename } = require('node:path');
exports.keys = Object.keys(require);
exports.resolved = [basename(require.resolve('./dep.cjs')), require.resolve('assert'), require.resolve('node:fs')];
exports.dep = require('./dep.cjs').dep;
const own = createRequire(__filename);
exports.own = [Object.keys(own), own('./plain.cjs').a, basename(own.resolve('./plain.cjs'))];
