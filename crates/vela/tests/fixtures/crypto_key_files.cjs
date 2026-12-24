'use strict';
// Key files as they come: more than one block, a label that names the wrong structure, and BER.
const crypto = require('crypto');
const data = Buffer.from('vela');

const ec = crypto.generateKeyPairSync('ec', { namedCurve: 'prime256v1' });
const sec1 = ec.privateKey.export({ type: 'sec1', format: 'pem' });
const withParameters = `-----BEGIN EC PARAMETERS-----\nBggqhkjOPQMBBw==\n-----END EC PARAMETERS-----\n${sec1}`;
const read = crypto.createPrivateKey(withParameters);
console.log(read.asymmetricKeyType, read.equals(ec.privateKey),
  crypto.createPublicKey(withParameters).equals(ec.publicKey),
  crypto.verify('sha256', data, ec.publicKey, crypto.sign('sha256', data, withParameters)));

// The curve is named once in PKCS#8, though SEC1 names it inside the key too.
for (const type of ['sec1', 'pkcs8']) {
  for (const format of ['pem', 'der']) {
    const key = crypto.createPrivateKey({ key: ec.privateKey.export({ type, format }), format, type });
    console.log(type, format, key.equals(ec.privateKey), key.export({ type: 'pkcs8', format: 'der' }).length);
  }
}

const rsa = crypto.generateKeyPairSync('rsa', { modulusLength: 2048 });
const mislabelled = rsa.privateKey.export({ type: 'pkcs8', format: 'pem' }).replace(/PRIVATE KEY/g, 'RSA PRIVATE KEY');
console.log(crypto.createPrivateKey(mislabelled).equals(rsa.privateKey));

for (const hex of ['30800201110201030000', '300702810111020103', '30800201110201030000ffff']) {
  const key = crypto.createPublicKey({ key: Buffer.from(hex, 'hex'), format: 'der', type: 'pkcs1' });
  console.log(key.asymmetricKeyType, key.asymmetricKeyDetails);
}
