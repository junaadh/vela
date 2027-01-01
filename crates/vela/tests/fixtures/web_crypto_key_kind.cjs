// What tells a key from other values knows one that only Web Crypto made, before anything asked
// node:crypto for it.
const { isCryptoKey, isKeyObject } = require('node:util/types');
const { deepStrictEqual } = require('node:assert');

(async () => {
  const usages = ['sign', 'verify'];
  const key = await globalThis.crypto.subtle.generateKey({ name: 'HMAC', hash: 'SHA-256' }, true, usages);
  console.log(isCryptoKey(key), isKeyObject(key), isCryptoKey({}), isCryptoKey(structuredClone(key)));
  deepStrictEqual(key, structuredClone(key));
  const other = await globalThis.crypto.subtle.generateKey({ name: 'HMAC', hash: 'SHA-256' }, true, usages);
  try {
    deepStrictEqual(key, other);
    console.log('equal');
  } catch (error) {
    console.log(error.code);
  }
})();
