// Web Crypto objects against wrong receivers, a changed Object.prototype and Array.prototype,
// and EC keys whose private and public halves do not belong together.
'use strict';
const crypto = require('node:crypto');
const { subtle } = crypto.webcrypto;

const report = async (label, run) => {
  try {
    console.log(label, await run());
  } catch (error) {
    console.log(label, error.name, error.code, error.message);
  }
};

(async () => {
  const getter = Object.getOwnPropertyDescriptor(Crypto.prototype, 'subtle').get;
  await report('subtle', () => getter.call(crypto.webcrypto) === subtle);
  await report('subtle of {}', () => getter.call({}));
  await report('subtle of the prototype', () => Crypto.prototype.subtle);

  const hmac = await subtle.generateKey({ name: 'HMAC', hash: 'SHA-256' }, true, ['sign', 'verify']);
  await report('clone', () => {
    const copy = structuredClone(hmac);
    return [copy !== hmac, copy instanceof CryptoKey, copy.algorithm.hash.name, copy.usages.join()].join(' ');
  });

  const reads = [];
  const algorithm = {
    get name() { reads.push('name'); return 'AES-GCM'; },
    get iv() { reads.push('iv'); return new Uint8Array(12); },
  };
  const aes = await subtle.generateKey({ name: 'AES-GCM', length: 128 }, true, ['encrypt']);
  await subtle.encrypt(algorithm, aes, new Uint8Array(1));
  console.log('reads', reads.join());

  // Neither name may reach a key's algorithm from the prototype.
  for (const name of ['hash', 'publicExponent']) {
    Object.defineProperty(Object.prototype, name, { value: 1, writable: false, configurable: true });
  }
  try {
    await report('algorithms', () => [Object.keys(hmac.algorithm), Object.keys(aes.algorithm)].join(' '));
  } finally {
    delete Object.prototype.hash;
    delete Object.prototype.publicExponent;
  }

  const { constructor } = Array.prototype;
  let asked = 0;
  const fresh = await subtle.generateKey({ name: 'HMAC', hash: 'SHA-256' }, true, ['sign']);
  Object.defineProperty(Array.prototype, 'constructor', { configurable: true, get() { asked++; return constructor; } });
  let usages;
  try {
    usages = fresh.usages;
  } finally {
    Object.defineProperty(Array.prototype, 'constructor', { value: constructor, writable: true, configurable: true });
  }
  console.log('usages', usages.length, asked);

  const pair = () => crypto.generateKeyPairSync('ec', { namedCurve: 'P-256' });
  const one = pair().privateKey.export({ type: 'pkcs8', format: 'der' });
  const other = pair().privateKey.export({ type: 'pkcs8', format: 'der' });
  const mixed = Buffer.concat([one.subarray(0, -64), other.subarray(-64)]);
  const order = Buffer.from(one);
  Buffer.from('ffffffff00000000ffffffffffffffffbce6faada7179e84f3b9cac2fc632551', 'hex').copy(order, 36);
  for (const [label, key] of [['its own', one], ['mixed', mixed], ['order', order]]) {
    await report(`pkcs8 ${label}`, async () =>
      (await subtle.importKey('pkcs8', key, { name: 'ECDSA', namedCurve: 'P-256' }, true, ['sign'])).type);
  }
})();
