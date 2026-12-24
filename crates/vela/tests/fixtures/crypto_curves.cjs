// node:crypto's elliptic curves: createECDH, diffieHellman, signatures with every hash and
// both encodings, and the key pairs. The keys are made here; the vectors are published ones.
'use strict';
const c = require('node:crypto');
const b = (hex) => Buffer.from(hex.replace(/\s/g, ''), 'hex');
const data = Buffer.from('data to sign');
function t(label, work) {
  try {
    const out = work();
    console.log(label, Buffer.isBuffer(out) ? `${out.length}:${out.toString('hex')}` : out);
  } catch (e) {
    console.log(label, `${e.name}|${e.message}|${e.code ?? ''}`);
  }
}
const curves = ['prime256v1', 'secp256k1', 'secp384r1', 'secp521r1'];
console.log(c.getCurves().filter((name) => curves.includes(name)).join());

// RFC 5903, section 8.1: the 256-bit random ECP group.
const i = 'c88f01f510d9ac3f70a292daa2316de544e9aab8afe84049c62a9c57862d1433';
const r = 'c6ef9c5d78ae012a011164acb397ce2088685d8f06bf9be0b283ab46476bee53';
const alice = c.createECDH('prime256v1');
alice.setPrivateKey(i, 'hex');
const bob = c.createECDH('prime256v1');
bob.setPrivateKey(b(r));
t('alice public', () => alice.getPublicKey());
t('bob public compressed', () => bob.getPublicKey(null, 'compressed'));
t('bob public hybrid', () => bob.getPublicKey(undefined, 'hybrid'));
t('shared', () => alice.computeSecret(bob.getPublicKey()));
t('shared, compressed', () => bob.computeSecret(alice.getPublicKey('base64', 'compressed'), 'base64'));
t('shared, hybrid', () => bob.computeSecret(alice.getPublicKey(null, 'hybrid')));
t('private', () => alice.getPrivateKey());
t('convert', () => c.ECDH.convertKey(alice.getPublicKey(), 'prime256v1', null, 'hex', 'compressed'));
t('convert empty', () => c.ECDH.convertKey(Buffer.alloc(0), 'prime256v1'));

for (const curve of curves) {
  const a = c.createECDH(curve);
  const other = new c.ECDH(curve);
  t(`${curve} generate`, () => [a.generateKeys().length, other.generateKeys('hex', 'compressed').length].join());
  t(`${curve} agree`, () => a.computeSecret(other.getPublicKey()).equals(other.computeSecret(a.getPublicKey())));
  a.setPrivateKey('05', 'hex');
  t(`${curve} five`, () => `${a.getPrivateKey('hex')} ${a.getPublicKey('hex', 'compressed')}`);
}

const e = c.createECDH('secp256k1');
t('no curve', () => c.createECDH());
t('bad curve', () => c.createECDH('nope'));
t('web name', () => c.createECDH('P-256'));
t('public before', () => e.getPublicKey());
t('private before', () => e.getPrivateKey());
t('compute before', () => e.computeSecret(Buffer.alloc(65, 4)));
t('compute no key', () => e.computeSecret(alice.getPublicKey()));
e.generateKeys();
t('format', () => e.getPublicKey('hex', 'x'));
t('off curve', () => e.computeSecret(Buffer.alloc(65, 4)));
t('short point', () => e.computeSecret(Buffer.alloc(3)));
t('no point', () => e.computeSecret());
t('zero scalar', () => e.setPrivateKey(Buffer.alloc(32)));
t('large scalar', () => e.setPrivateKey(Buffer.alloc(32, 255)));
t('long scalar', () => e.setPrivateKey(Buffer.alloc(33, 1)));
t('bad public', () => e.setPublicKey(Buffer.alloc(5)));
t('convert bad', () => c.ECDH.convertKey(Buffer.alloc(33), 'secp256k1'));
t('convert curve', () => c.ECDH.convertKey(Buffer.alloc(33), 'x'));
t('convert type', () => c.ECDH.convertKey(5, 'secp256k1'));
t('convert format', () => c.ECDH.convertKey(e.getPublicKey(), 'secp256k1', null, null, 'zz'));
const f = c.createECDH('secp256k1');
f.generateKeys();
e.setPublicKey(f.getPublicKey());
t('mismatched pair', () => e.computeSecret(f.getPublicKey()));
const g = c.createECDH('secp256k1');
g.setPublicKey(f.getPublicKey());
t('public only', () => g.computeSecret(f.getPublicKey()));

const x1 = c.generateKeyPairSync('x25519');
const x2 = c.generateKeyPairSync('x25519');
const pairs = Object.fromEntries(curves.map((namedCurve) => [namedCurve, c.generateKeyPairSync('ec', { namedCurve })]));
const ed = c.generateKeyPairSync('ed25519');
t('x25519', () => c.diffieHellman(x1).equals(c.diffieHellman({ privateKey: x2.privateKey, publicKey: x1.publicKey })));
t('x25519 private as public', () => c.diffieHellman({ privateKey: x1.privateKey, publicKey: x2.privateKey }).length);
for (const curve of curves) {
  const other = c.generateKeyPairSync('ec', { namedCurve: curve });
  t(`${curve} diffieHellman`, () => c.diffieHellman({ privateKey: pairs[curve].privateKey, publicKey: other.publicKey })
    .equals(c.diffieHellman({ privateKey: other.privateKey, publicKey: pairs[curve].publicKey })));
  t(`${curve} details`, () => pairs[curve].publicKey.asymmetricKeyDetails.namedCurve);
  for (const hash of ['sha1', 'sha224', 'SHA256', 'sha-384', 'sha512', 'sha512-256', 'RSA-SHA256', 'sha3-256', 'md5', null]) {
    t(`${curve} sign ${hash}`, () => {
      const der = c.sign(hash, data, pairs[curve].privateKey);
      const flat = c.sign(hash, data, { key: pairs[curve].privateKey, dsaEncoding: 'ieee-p1363' });
      const key = { key: pairs[curve].publicKey, dsaEncoding: 'ieee-p1363' };
      return [der[0], flat.length, c.verify(hash, data, pairs[curve].publicKey, der), c.verify(hash, data, key, flat),
        c.verify(hash, data, key, der), c.verify(hash, data, pairs[curve].publicKey, flat),
        c.verify(hash, Buffer.from('other'), pairs[curve].publicKey, der)].join();
    });
  }
  t(`${curve} createSign`, () => {
    const signature = c.createSign('sha384').update(data).sign({ key: pairs[curve].privateKey, dsaEncoding: 'ieee-p1363' });
    return c.createVerify('sha384').update(data).verify({ key: pairs[curve].publicKey, dsaEncoding: 'ieee-p1363' }, signature);
  });
}
const p = pairs.secp384r1;
for (const dsaEncoding of ['x', null, 5]) t(`encoding ${dsaEncoding}`, () => c.sign('sha256', data, { key: p.privateKey, dsaEncoding }));
t('digest', () => c.sign('nope', data, p.privateKey));
t('ed25519 hash', () => c.sign('sha256', data, ed.privateKey));
t('x25519 sign', () => c.sign(null, data, x1.privateKey));
t('web curve names', () => ['P-256', 'P-384', 'P-521'].map((namedCurve) => c.generateKeyPairSync('ec', { namedCurve }).publicKey.asymmetricKeyDetails.namedCurve).join());
t('curve', () => c.generateKeyPairSync('ec', { namedCurve: 'x' }));
t('no curve name', () => c.generateKeyPairSync('ec', {}));
t('no options', () => c.diffieHellman());
t('no private', () => c.diffieHellman({ publicKey: x1.publicKey }));
t('no public', () => c.diffieHellman({ privateKey: x1.privateKey }));
t('public as private', () => c.diffieHellman({ privateKey: x1.publicKey, publicKey: x2.publicKey }));
t('mixed', () => c.diffieHellman({ privateKey: x1.privateKey, publicKey: p.publicKey }));
t('two curves', () => c.diffieHellman({ privateKey: p.privateKey, publicKey: pairs.secp521r1.publicKey }));
t('ed25519 agree', () => c.diffieHellman(ed));
t('callback', () => c.diffieHellman(x1, 5));
c.diffieHellman(x1, (error, secret) => console.log('callback', error, secret.length));
