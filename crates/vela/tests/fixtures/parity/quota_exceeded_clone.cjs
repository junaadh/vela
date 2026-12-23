// A QuotaExceededError keeps its class, quota and requested when it is cloned.
const show = (error) => [error.constructor.name, Object.prototype.toString.call(error), error.name, error.message, error.code,
  error.quota, error.requested, error instanceof QuotaExceededError, error instanceof DOMException, typeof error.stack];
const thrown = (run) => { try { run(); } catch (error) { return show(error); } };
module.exports = JSON.stringify([
  show(structuredClone(new QuotaExceededError('m', { quota: 1, requested: 2 }))),
  show(structuredClone(new QuotaExceededError('m', { quota: 1 }))),
  show(structuredClone(new QuotaExceededError())),
  show(structuredClone({ deep: [new QuotaExceededError('in')] }).deep[0]),
  show(structuredClone(new DOMException('a', 'AbortError'))),
  show(structuredClone(new DOMException('a', 'QuotaExceededError'))),
  thrown(() => crypto.getRandomValues(new Uint8Array(70000))),
], null, 1);
