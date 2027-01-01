const util = require('node:util');
class Point { #x = 1; y = 2; }
const value = { map: new Map([[1, new Set([2])]]), point: new Point(), date: new Date(0), big: 10n, error: new Error('no'), bytes: Buffer.from('hi') };
value.self = value;
console.log(util.inspect(value, { showHidden: true }));
console.log(util.format('%i %f %j', '3', '1.5', { a: 1 }), util.isDeepStrictEqual([1], [1]), util.types.isPromise(Promise.resolve()));
util.promisify((done) => done(null, 'ok'))().then(console.log);
util.deprecate(() => {}, 'old')();
console.log(util.styleText('red', 'r'), util.parseArgs({ args: ['--a', 'b'], options: { a: { type: 'string' } } }).values.a);
