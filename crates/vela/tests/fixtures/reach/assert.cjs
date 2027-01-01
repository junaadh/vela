const assert = require('node:assert');
try { assert.deepStrictEqual({ a: [1, 2, 3] }, { a: [1, 2, 4] }); } catch (error) { console.log(error.code, error.message); }
try { assert.ok(1 > 2); } catch (error) { console.log(error.message); }
assert.rejects(Promise.reject(new TypeError('x')), TypeError).then(() => console.log('rejected'));
assert.strictEqual(1, 2, 'uncaught assert');
