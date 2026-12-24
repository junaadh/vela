'use strict';
const crypto = require('crypto');
const data = Buffer.from('vela');
const code = (run) => {
  try { run(); return 'no error'; } catch (error) { return `${error.name} ${error.code}`; }
};

// Secret keys.
for (const [type, length] of [['hmac', 12], ['hmac', 256], ['aes', 128], ['aes', 256]]) {
  console.log(type, length, crypto.generateKeySync(type, { length }).symmetricKeySize);
}
console.log(code(() => crypto.generateKeySync('aes', { length: 100 })));
crypto.generateKey('hmac', { length: 64 }, (error, key) => console.log(error, key.type, key.symmetricKeySize));

// Encrypted private keys, both structures and both encodings, read back.
for (const [kind, options, type] of [['rsa', { modulusLength: 2048 }, 'pkcs1'], ['rsa', { modulusLength: 2048 }, 'pkcs8'],
  ['ec', { namedCurve: 'P-256' }, 'sec1'], ['ec', { namedCurve: 'secp384r1' }, 'pkcs8'], ['ed25519', {}, 'pkcs8']]) {
  for (const format of type === 'pkcs8' ? ['pem', 'der'] : ['pem']) {
    const { publicKey, privateKey } = crypto.generateKeyPairSync(kind, {
      ...options,
      publicKeyEncoding: { type: 'spki', format: 'pem' },
      privateKeyEncoding: { type, format, cipher: 'aes-256-cbc', passphrase: 'secret' },
    });
    const key = crypto.createPrivateKey({ key: privateKey, format, type, passphrase: 'secret' });
    const algorithm = kind === 'ed25519' ? null : 'sha256';
    console.log(kind, type, format, String(privateKey).split('\n')[0].startsWith('-----') ? String(privateKey).split('\n')[0] : 'bytes',
      key.asymmetricKeyType, crypto.verify(algorithm, data, publicKey, crypto.sign(algorithm, data, key)),
      crypto.createPublicKey(key).export({ type: 'spki', format: 'pem' }) === publicKey,
      code(() => crypto.createPrivateKey({ key: privateKey, format, type })),
      // A wrong passphrase mostly gives bytes with bad padding; the rare good padding fails later, with another code.
      code(() => crypto.createPrivateKey({ key: privateKey, format, type, passphrase: 'wrong' })) !== 'no error');
  }
}

// JWK and raw forms go there and back.
for (const [kind, options] of [['ec', { namedCurve: 'P-521' }], ['ec', { namedCurve: 'secp256k1' }], ['ed25519', {}], ['x25519', {}]]) {
  const { publicKey, privateKey } = crypto.generateKeyPairSync(kind, options);
  const raw = { asymmetricKeyType: kind, ...options };
  console.log(kind, publicKey.asymmetricKeyDetails.namedCurve,
    crypto.createPrivateKey({ key: privateKey.export({ format: 'jwk' }), format: 'jwk' }).equals(privateKey),
    crypto.createPublicKey({ key: publicKey.export({ format: 'raw-public' }), format: 'raw-public', ...raw }).equals(publicKey),
    crypto.createPrivateKey({ key: privateKey.export({ format: 'raw-private' }), format: 'raw-private', ...raw }).equals(privateKey));
}

// Version 1 of PKCS#8 for an Edwards key, and version 2 read as the same key.
{
  const { publicKey, privateKey } = crypto.generateKeyPairSync('ed25519');
  const der = privateKey.export({ type: 'pkcs8', format: 'der' });
  const two = Buffer.concat([Buffer.from('3051020101300506032b657004220420', 'hex'), der.subarray(16),
    Buffer.from('812100', 'hex'), publicKey.export({ type: 'spki', format: 'der' }).subarray(12)]);
  const key = crypto.createPrivateKey({ key: two, format: 'der', type: 'pkcs8' });
  console.log(der.length, key.equals(privateKey), key.export({ type: 'pkcs8', format: 'der' }).length,
    crypto.verify(null, data, publicKey, crypto.sign(null, data, key)));
}

// The numbers of a curve written out in place of its name.
for (const namedCurve of ['prime256v1', 'secp256k1', 'secp384r1', 'secp521r1']) {
  const { publicKey, privateKey } = crypto.generateKeyPairSync('ec', { namedCurve, paramEncoding: 'explicit' });
  const lengths = [publicKey.export({ type: 'spki', format: 'der' }).length];
  for (const type of ['pkcs8', 'sec1']) {
    const written = privateKey.export({ type, format: 'der' });
    const key = crypto.createPrivateKey({ key: written, format: 'der', type });
    lengths.push(written.length, key.export({ type, format: 'der' }).equals(written),
      crypto.verify('sha256', data, publicKey, crypto.sign('sha256', data, key)));
  }
  const pem = publicKey.export({ type: 'spki', format: 'pem' });
  console.log(namedCurve, ...lengths, crypto.createPublicKey(pem).export({ type: 'spki', format: 'pem' }) === pem,
    publicKey.asymmetricKeyDetails.namedCurve, publicKey.export({ format: 'jwk' }).crv);
}

// RSA-PSS keeps what it was made for.
const pss = crypto.generateKeyPairSync('rsa-pss', { modulusLength: 2048, hashAlgorithm: 'sha384', saltLength: 20 });
console.log(pss.publicKey.asymmetricKeyType, pss.publicKey.asymmetricKeyDetails);
console.log(code(() => crypto.sign('sha256', data, pss.privateKey)),
  crypto.verify('sha384', data, pss.publicKey, crypto.sign('sha384', data, pss.privateKey)),
  code(() => pss.publicKey.export({ format: 'jwk' })));

const rsa = crypto.generateKeyPairSync('rsa', { modulusLength: 2048 });
console.log(crypto.publicDecrypt(rsa.publicKey, crypto.privateEncrypt(rsa.privateKey, data)).toString());
const sealed = crypto.publicEncrypt({ key: rsa.publicKey, oaepHash: 'sha256', mgf1Hash: 'sha1' }, data);
console.log(crypto.privateDecrypt({ key: rsa.privateKey, oaepHash: 'sha256', mgf1Hash: 'sha1' }, sealed).toString(),
  code(() => crypto.privateDecrypt({ key: rsa.privateKey, oaepHash: 'sha256' }, sealed)),
  code(() => crypto.publicEncrypt({ key: rsa.publicKey, mgf1Hash: 'none' }, data)));

// Errors.
const ec = crypto.generateKeyPairSync('ec', { namedCurve: 'P-256' });
const jwk = ec.privateKey.export({ format: 'jwk' });
const other = crypto.generateKeyPairSync('ec', { namedCurve: 'P-256' }).privateKey.export({ format: 'jwk' });
console.log(code(() => crypto.createPrivateKey({ key: { ...jwk, d: other.d }, format: 'jwk' })));
console.log(code(() => rsa.publicKey.export({ format: 'raw-public' })));
console.log(code(() => crypto.createPublicKey({ key: data, format: 'raw-public', asymmetricKeyType: 'RSA' })));
console.log(code(() => crypto.createPublicKey({ key: data, format: 'der', type: 'pkcs1' })));
console.log(code(() => crypto.createVerify('sha256').verify({ key: rsa.publicKey, padding: null }, data)));

// Keys made from Web Crypto's side.
(async () => {
  const key = crypto.createSecretKey(Buffer.alloc(16, 1)).toCryptoKey('AES-GCM', true, ['encrypt']);
  console.log(key.type, key.algorithm.name, key.algorithm.length, key.usages);
  const signer = rsa.privateKey.toCryptoKey({ name: 'RSA-PSS', hash: 'SHA-256' }, false, ['sign']);
  console.log(signer.type, signer.extractable, signer.algorithm.modulusLength, crypto.KeyObject.from(signer).equals(rsa.privateKey));
  const copy = structuredClone(rsa.publicKey);
  console.log(copy.type, copy.equals(rsa.publicKey), require('util').types.isKeyObject(copy));
})();
