'use strict';
// RSA with SHA-3, OAEP labels and the JWK of a KeyObject. The key is a throwaway made for this
// file, and `sealed` is what Node encrypted to it.
const crypto = require('node:crypto');
const { subtle } = crypto.webcrypto;

const pkcs8 = Buffer.from(
  'MIIEvQIBADANBgkqhkiG9w0BAQEFAASCBKcwggSjAgEAAoIBAQDOpGQXvKe+xbnkWP8h2JmJndzbpmIi9v1ReNLQ7XMobQIy' +
  'zPiWHbCoP8s/8N1wVECoFOQerEnj8e0i16dFSlEq3jB9vmwINRADbeVPrv98NnKzY8HeNTga6BLfZMkSMQ0wtvjcEENyqnN1' +
  'ZT0f20dOB4/tlkP63YfMz+RhTJShgdSOTNNvwoC1+gVAOHhN6tOdWhDJn5iWIk6dJ/fNqkd0NpiqF3fuf7LMXColAWzdE5i/' +
  'H7BtuKOUv+fjjUellbeO4xxILbS8oiqGStse6ZeuYNymmrI6WEVmoQTW1XndjhVRWSEKMwBgYCi9uzjpgs6OQtt0ehpdJ7II' +
  'bDW8PtUPAgMBAAECggEARsoUK/mJ8ZWk1/AQ/tRHzNgSmACIr/ey0h01AzPE9n1ZenOzWSG0qf6ory/hfCCwwaPefg+BhKAV' +
  'H5GHEPqjka7qJ7l7ItiisroMC18k0LWKV5/+AxRyMu17waGyLBQ3s4+K80BzCq4PvZC//tDMvZNjn/2RLjiD1AsH7rkgVa8Z' +
  'p4raW/Wew7vSaGrxU0G4m/mZQfDbKVmsaLXb9y+ZOl25TeJ92IxNpQ8/YFVKCpZz8CFTS33R0ca2CuUyinpxvdoFbn4AOPOE' +
  'vVlFZT98jFNZ/UfmvxtNYieUgZPhYY/yeP5loTLl94NPgX8NLk5umUNPXvD2Is5I9Mnx4wbB+QKBgQDt/smWr+lDDdTNjbBX' +
  'oc+p2KQpTTEHgzkNbrnd00gwXkGhF6NcS99iFNTSusyjeixn6kqAiOAJ1z9jORgUEiCcAAW7G+tUT5vi2U0g4TXFiDanrUaG' +
  'nvuc608vr3w2YdVgM4BTIjlDLP/RFgFrz8EqQJkCsQ8AcgVyXFC5NOYZNQKBgQDeRmSw2lk3Kimj4fOCSaq2TxzybSmaQCiZ' +
  'TsmiSMrgHTt5IgyHmyrPKARDdCRFe3tCUPs7lWz01DLVlVCMat1EmqV4J5oiaFo31ssADaRK+SjwCbcwtxTFPsuGcI942pZl' +
  'ideuBIWLaYYv/Nnv+iQyFj9xFoRM1XPfDqCGPnoBswKBgQCSq9QGttC1z19Xcru7tfAqB2ZcQcM2kwtlGNkZOS2jCWO+6Ld3' +
  'mRbI9neWiyK0mQWm4QAbKL+RsQLSnowVSnqoSWc+wd0M76btbegXnFOsMd8lBSeSrYX5VhdOFwMg7Lg4emTaVxwdJy1c6Qfl' +
  'LnsoE/l4bDAHoT10Fip1iYFJBQKBgE4lT4dB7PXRE/yzFsqqnaMk41dz+5lojx1/LrKohvMOM/edeew/KGjWd9FDRvFKvYYO' +
  'NJW5LipRZGHk8gG8HHjfKee5fJ42M+nH0Wz+XtGhEbx6nfY5l8rVDfcBId/qcc/XC4X5vv3Jpsy+R9zwA8O8QKfAs9jTfr5g' +
  'RR2NX5WzAoGALHweRGXycukDUIVgx+Fe+uFGf+ab+wM/ZRLOM9IBGed6kvwoDSQh+6OTl1iW5f/62LypshQTVgbodyH8lK2U' +
  'rrK6gx6V8DyJD+Y4gkvoRlrl1zDW3DfHf00skwD0piV6eIgEZK3QYl78UknMmUgg/ST491ju2M/PovzoR1s2tQ4=',
  'base64');
const sealed = Buffer.from(
  'cvDOyma9Y2OE/koHZvcYQsHTM2SNaN8U+ER+BZx7H/sgfmqXq1C/VF39P8U8DtlbFqY8pdKYdvSHLk1P2hp0Lk3e+QwDHykO' +
  'K9Opzoiix05VDCmmHZMoC6YcHeJbOysd26MgcN9t8X76rsa4axNME/Z//A8yoLvE86PewG/0zzc0/OlBOT/5wyTmYxZ4fDPQ' +
  'DDXmaqxQBtKTf/jphSzpCBP+rFEF4Tjb9frwYGVMdz0jwoAFxWz6xskoTgwyPG4XEM+VosyfmbBO8DaBgydyd+FED3rGC0dH' +
  'E1GwZCO0+FugkA3zCYQqMe8E83FjgGdg0MgNbnjZgj3CQhbvSTJFeg==',
  'base64');

const privateKey = crypto.createPrivateKey({ key: pkcs8, format: 'der', type: 'pkcs8' });
const publicKey = crypto.createPublicKey(privateKey);
const data = Buffer.from('vela');
const code = (operation) => {
  try {
    operation();
    return 'no error';
  } catch (error) {
    return error.code ?? error.name;
  }
};
const failure = (operation) => {
  try {
    operation();
    return 'no error';
  } catch {
    return 'refused';
  }
};

for (const hash of ['sha256', 'sha3-224', 'sha3-256', 'sha3-384', 'sha3-512', 'RSA-SHA3-256']) {
  const signature = crypto.sign(hash, data, privateKey);
  const pss = { key: privateKey, padding: crypto.constants.RSA_PKCS1_PSS_PADDING, saltLength: 16 };
  console.log(hash, crypto.createHash('sha256').update(signature).digest('hex'),
    crypto.verify(hash, data, publicKey, signature),
    crypto.verify(hash, data, { ...pss, key: publicKey }, crypto.sign(hash, data, pss)));
}

const open = (options) => crypto.privateDecrypt({ key: privateKey, ...options }, sealed).toString();
console.log(open({ oaepHash: 'sha3-256', oaepLabel: Buffer.from('a label') }));
console.log(open({ oaepHash: 'sha3-256', oaepLabel: 'a label' }));
console.log(failure(() => open({ oaepHash: 'sha3-256' })));
console.log(failure(() => open({ oaepHash: 'sha3-256', oaepLabel: 'another' })));
console.log(code(() => open({ oaepHash: 'sha3-256', oaepLabel: 1 })));

const jwk = publicKey.export({ format: 'jwk' });
console.log(JSON.stringify(jwk));
console.log(crypto.createHash('sha256').update(JSON.stringify(privateKey.export({ format: 'jwk' }))).digest('hex'));

for (const [type, options] of [
  ['ec', { namedCurve: 'P-256' }], ['ec', { namedCurve: 'secp384r1' }], ['ec', { namedCurve: 'P-521' }],
  ['ec', { namedCurve: 'secp256k1' }], ['ed25519', {}], ['x25519', {}],
]) {
  const pair = crypto.generateKeyPairSync(type, options);
  for (const key of [pair.publicKey, pair.privateKey]) {
    const members = key.export({ format: 'jwk' });
    console.log(Object.keys(members).join(), members.crv,
      ['x', 'y', 'd'].map((name) => members[name] && Buffer.from(members[name], 'base64url').length).join());
  }
}

(async () => {
  for (const name of ['RSA-PSS', 'RSASSA-PKCS1-v1_5', 'RSA-OAEP']) {
    const [ours, others] = name === 'RSA-OAEP' ? ['decrypt', 'encrypt'] : ['sign', 'verify'];
    const algorithm = { name, hash: 'SHA3-384' };
    const keys = await subtle.importKey('pkcs8', pkcs8, algorithm, true, [ours]);
    const theirs = await subtle.importKey('spki', publicKey.export({ type: 'spki', format: 'der' }),
      algorithm, true, [others]);
    const of = crypto.KeyObject.from(keys);
    console.log(name, of.type, of.asymmetricKeyType, of.asymmetricKeyDetails.modulusLength,
      of.export({ format: 'jwk' }).n === jwk.n, crypto.createPublicKey(of).export({ format: 'jwk' }).n === jwk.n);
    if (name === 'RSA-OAEP') {
      const label = Buffer.from('label');
      const box = await subtle.encrypt({ name, label }, theirs, data);
      console.log(Buffer.from(await subtle.decrypt({ name, label }, keys, box)).toString());
    } else {
      const params = { name, saltLength: 16 };
      console.log(await subtle.verify(params, theirs, await subtle.sign(params, keys, data), data),
        SubtleCrypto.supports('sign', params));
    }
  }
})();
