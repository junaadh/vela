const { test, describe, it, before, mock } = require('node:test');
const assert = require('node:assert/strict');
test('one', async (t) => { await t.test('inner', () => assert.equal(1, 1)); });
describe('suite', () => {
  before(() => {});
  it('mocks', () => { const f = mock.fn(); f(1); assert.equal(f.mock.callCount(), 1); });
  it('fails', () => assert.deepEqual({ a: 1 }, { a: 2 }));
  it('skipped', { skip: true }, () => {});
});
