'use strict';
// DSA keys, signatures and their errors, and RSA without padding. Only what does not depend on
// chance is printed.
const crypto = require('crypto');

function outcome(fn) {
  try {
    return String(fn());
  } catch (error) {
    return `${error.name} ${error.code} ${error.message}`;
  }
}

const data = Buffer.from('vela');
for (const options of [{ modulusLength: 1024 }, { modulusLength: 961, divisorLength: 160 },
  { modulusLength: 2048, divisorLength: 256 }, { modulusLength: 1025, divisorLength: 0 }]) {
  const { publicKey, privateKey } = crypto.generateKeyPairSync('dsa', options);
  console.log(privateKey.asymmetricKeyType, publicKey.asymmetricKeyDetails);
  const pem = privateKey.export({ type: 'pkcs8', format: 'pem' });
  const spki = publicKey.export({ type: 'spki', format: 'der' });
  const read = crypto.createPublicKey({ key: spki, format: 'der', type: 'spki' });
  console.log(crypto.createPrivateKey(pem).equals(privateKey), read.equals(publicKey),
    crypto.createPublicKey(pem).equals(publicKey));
  for (const hash of [null, 'sha1', 'RSA-SHA256', 'sha3-256', 'DSS1']) {
    const signature = crypto.sign(hash, data, privateKey);
    const short = crypto.sign(hash, data, { key: pem, dsaEncoding: 'ieee-p1363' });
    console.log(signature[0], short.length, crypto.verify(hash, data, publicKey, signature),
      crypto.verify(hash, data, { key: publicKey, dsaEncoding: 'ieee-p1363' }, short),
      crypto.verify(hash, Buffer.from('other'), publicKey, signature),
      crypto.verify(hash, data, publicKey, Buffer.concat([signature, Buffer.from([0])])));
  }
  console.log(crypto.createSign('SHA256').update(data).sign(privateKey, 'base64').length > 0,
    crypto.verify('sha256', data, publicKey, Buffer.from('zz')));
}

const { publicKey, privateKey } = crypto.generateKeyPairSync('dsa', { modulusLength: 1024 });
console.log(outcome(() => crypto.sign('md5', data, privateKey)));
console.log(outcome(() => crypto.sign('shake128', data, privateKey)));
console.log(outcome(() => crypto.sign('DSA-SHA1', data, privateKey)));
console.log(outcome(() => publicKey.export({ format: 'jwk' })));
console.log(outcome(() => crypto.publicEncrypt(publicKey, data)));
for (const options of [{ modulusLength: 512 }, { modulusLength: 100 }, { modulusLength: 1024, divisorLength: 161 },
  { modulusLength: 1024, divisorLength: -1 }, { modulusLength: 1024, divisorLength: 'a' }, {}]) {
  console.log(outcome(() => crypto.generateKeyPairSync('dsa', options)));
}
crypto.generateKeyPair('dsa', { modulusLength: 768 }, (error) => console.log(error.code));

// RSA on a number of its own length.
const rsa = crypto.generateKeyPairSync('rsa', { modulusLength: 1024 });
const padding = crypto.constants.RSA_NO_PADDING;
const block = Buffer.alloc(128, 1);
const encrypted = crypto.publicEncrypt({ key: rsa.publicKey, padding }, block);
console.log(encrypted.length, crypto.privateDecrypt({ key: rsa.privateKey, padding }, encrypted).equals(block));
for (const size of [0, 127, 129]) {
  console.log(outcome(() => crypto.publicEncrypt({ key: rsa.publicKey, padding }, Buffer.alloc(size, 1))));
}
console.log(outcome(() => crypto.publicEncrypt({ key: rsa.publicKey, padding }, Buffer.alloc(128, 0xff))));
console.log(crypto.privateDecrypt(rsa.privateKey,
  crypto.publicEncrypt({ key: rsa.publicKey, encoding: 'hex' }, '76656c61')).toString(),
crypto.publicDecrypt(rsa.publicKey, crypto.privateEncrypt(rsa.privateKey, data)).toString());
