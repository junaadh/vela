'use strict';
// `createMac` and `getMacs`: published vectors, every MAC over several lengths, and the errors.
const crypto = require('crypto');

function outcome(fn) {
  try {
    return fn();
  } catch (error) {
    return `${error.name} ${error.code} ${error.message}`;
  }
}
const hex = (s) => Buffer.from(s, 'hex');
const mac = (name, key, options, data) => outcome(() => crypto.createMac(name, key, options).update(data).final('hex'));
const sixteen = hex('000102030405060708090a0b0c0d0e0f');
const thirtyTwo = Buffer.alloc(32, 7);

// SP 800-38B and RFC 8439 2.5.2, and SipHash's own.
const aes = hex('2b7e151628aed2a6abf7158809cf4f3c');
const block = hex('6bc1bee22e409f96e93d7e117393172aae2d8a571e03ac9c9eb76fac45af8e5130c81c46a35ce411');
for (const length of [0, 16, 40]) console.log(mac('cmac', aes, { cipher: 'aes-128-cbc' }, block.subarray(0, length)));
console.log(mac('poly1305', hex('85d6be7857556d337f4452fe42d506a80103808afb0db2fd4abff6af4149f51b'), undefined,
  Buffer.from('Cryptographic Forum Research Group')));
console.log(mac('siphash', sixteen, { outputLength: 8 }, Buffer.alloc(0)));
console.log(mac('siphash', sixteen, { outputLength: 16 }, Buffer.alloc(0)));

// RFC 7693, appendices A and B, are unkeyed hashes.
for (const name of ['blake2b512', 'BLAKE2s256', 'blake2b-512']) {
  console.log(name, crypto.createHash(name).update('abc').digest('hex'),
    crypto.createHmac(name, thirtyTwo).update('abc').digest('hex'), crypto.getHashes().includes(name.toLowerCase()));
}

const options = {
  blake2bmac: [thirtyTwo, undefined],
  blake2smac: [thirtyTwo, { salt: Buffer.alloc(8, 2), customization: Buffer.from('vela'), outputLength: 20 }],
  BLAKE2BMAC: [Buffer.alloc(64, 3), { salt: Buffer.alloc(1, 2), customization: Buffer.alloc(16, 4), outputLength: 1 }],
  hmac: [thirtyTwo, { digest: 'sha256' }],
  cmac: [thirtyTwo, { cipher: 'AES-256-CBC' }],
  gmac: [thirtyTwo, { cipher: 'aes-256-gcm', iv: thirtyTwo }],
  'kmac-128': [thirtyTwo, { outputLength: 16 }],
  KMAC256: [thirtyTwo, { customization: Buffer.from('x') }],
  poly1305: [thirtyTwo, undefined],
  siphash: [sixteen, undefined],
};
for (const [name, [key, opts]] of Object.entries(options)) {
  for (const length of [0, 1, 7, 8, 15, 16, 17, 64, 100]) {
    console.log(name, length, mac(name, key, opts, Buffer.alloc(length, length)));
  }
}
const parts = crypto.createMac('cmac', crypto.createSecretKey(thirtyTwo), { cipher: 'aes-256-cbc' });
console.log(parts.update('61', 'hex').update('bc').update(new DataView(thirtyTwo.buffer, 0, 3)).final('base64'));
console.log(outcome(() => parts.final()));
console.log(outcome(() => parts.update('a')));
const stream = crypto.createMac('hmac', sixteen, { digest: 'sha1' });
stream.on('data', (tag) => console.log(tag.toString('hex')));
stream.write('ve');
stream.end(Buffer.from('la'));

console.log(crypto.getMacs(), crypto.Mac);
for (const name of ['blake2bmac', 'blake2smac']) {
  const limit = name === 'blake2bmac' ? 64 : 32;
  for (const [key, opts] of [[Buffer.alloc(0)], [Buffer.alloc(limit + 1)], [sixteen, { outputLength: 0 }],
    [sixteen, { outputLength: limit + 1 }], [sixteen, { salt: Buffer.alloc(limit / 4 + 1) }],
    [sixteen, { customization: Buffer.alloc(limit / 4 + 1) }], [sixteen, { digest: 'x' }]]) {
    console.log(outcome(() => crypto.createMac(name, key, opts).final('hex')));
  }
}
for (const [name, key, opts] of [
  [1, sixteen], ['', sixteen], ['nope', sixteen], ['hmac', 'key', { digest: 'sha256' }], ['hmac', sixteen],
  ['hmac', sixteen, { digest: 'nope' }], ['hmac', sixteen, { digest: 'shake128' }],
  ['hmac', sixteen, { digest: 'sha256', cipher: 'aes-128-cbc' }], ['cmac', sixteen], ['cmac', sixteen, { cipher: 'nope' }],
  ['cmac', thirtyTwo, { cipher: 'aes-128-cbc' }], ['cmac', thirtyTwo, { cipher: 'aes-256-gcm' }],
  ['gmac', thirtyTwo, { cipher: 'aes-256-gcm' }], ['gmac', thirtyTwo, { iv: sixteen }],
  ['gmac', sixteen, { cipher: 'aes-256-gcm', iv: sixteen }], ['gmac', thirtyTwo, { cipher: 'aes-256-cbc', iv: sixteen }],
  ['kmac128', Buffer.alloc(3)], ['kmac128', Buffer.alloc(513)],
  ['kmac128', sixteen, { customization: Buffer.alloc(513) }], ['KMAC-128', sixteen, { iv: sixteen }],
  ['kmac128', sixteen, { outputLength: 0x7fffffff }], ['poly1305', sixteen], ['poly1305', thirtyTwo, { outputLength: 16 }],
  ['siphash', thirtyTwo], ['siphash', sixteen, { outputLength: 9 }],
]) {
  console.log(outcome(() => crypto.createMac(name, key, opts).final('hex')));
}
