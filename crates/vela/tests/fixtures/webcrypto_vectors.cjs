// Published vectors through crypto.subtle: what depends on a secret is checked against the
// standard, not only against Node.
'use strict';
const s = globalThis.crypto.subtle;
const b = (hex) => Buffer.from(hex.replace(/\s/g, ''), 'hex');
const url = (hex) => b(hex).toString('base64url');
const is = (label, out, hex) => console.log(label, Buffer.from(out).toString('hex') === b(hex).toString('hex'));

(async () => {
  // RFC 7748, section 6.1.
  const x = async (d, x, theirs) => s.deriveBits(
    { name: 'X25519', public: await s.importKey('raw', b(theirs), 'X25519', true, []) },
    await s.importKey('jwk', { kty: 'OKP', crv: 'X25519', d: url(d), x: url(x) }, 'X25519', false, ['deriveBits']), null);
  const aliceD = '77076d0a7318a57d3c16c17251b26645df4c2f87ebc0992ab177fba51db92c2a';
  const aliceX = '8520f0098930a754748b7ddcb43ef75a0dbf3a0d26381af4eba4a98eaa9b4e6a';
  const bobD = '5dab087e624a8a4b79e17f8b83800ee66f3bb1292618b6fd1c2f8b27ff88e0eb';
  const bobX = 'de9edb7d7b7dc1b4d35b61c2ece435373f8343c85b78674dadfc7e146f882b4f';
  const shared = '4a5d9d5ba4ce2de1728e3bf480350f25e07e21c947d19e3376f09b3c1e161742';
  is('x25519 alice', await x(aliceD, aliceX, bobX), shared);
  is('x25519 bob', await x(bobD, bobX, aliceX), shared);

  // RFC 8032, section 7.1, test 1.
  const seed = '9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60';
  const edPublic = 'd75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a';
  const ed = await s.importKey('jwk', { kty: 'OKP', crv: 'Ed25519', d: url(seed), x: url(edPublic) }, 'Ed25519', false, ['sign']);
  is('ed25519', await s.sign('Ed25519', ed, new Uint8Array(0)),
    'e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e065224901555fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b');

  // RFC 6979, appendix A.2.5: signatures of "sample" by a P-256 key.
  const point = '04 60fed4ba255a9d31c961eb74c6356d68c049b8923b61fa6ce669622e60f29fb6 7903fe1008b8bc99a41ae9e95628bc64f2f1b20c2d7e9f5177a3c294d4462299';
  const ecdsa = await s.importKey('raw', b(point), { name: 'ECDSA', namedCurve: 'P-256' }, true, ['verify']);
  const signatures = {
    'SHA-1': '61340c88c3aaebeb4f6d667f672ca9759a6ccaa9fa8811313039ee4a35471d32 6d7f147dac089441bb2e2fe8f7a3fa264b9c475098fdcf6e00d7c996e1b8b7eb',
    'SHA-256': 'efd48b2aacb6a8fd1140dd9cd45e81d69d2c877b56aaf991c34d0ea84eaf3716 f7cb1c942d657c41d436c7a1b6e29f65f3e900dbb9aff4064dc4ab2f843acda8',
    'SHA-512': '8496a60b5e9b47c825488827e0495b0e3fa109ec4568fd3f8d1097678eb97f00 2362ab1adbe2b8adf9cb9edab740ea6049c028114f2460f96554f61fae3302fe',
  };
  for (const [hash, signature] of Object.entries(signatures)) {
    console.log(`ecdsa ${hash}`, await s.verify({ name: 'ECDSA', hash }, ecdsa, b(signature), Buffer.from('sample')));
  }

  // RFC 9106, section 5.
  const tags = {
    Argon2d: '512b391b6f1162975371d30919734294f868e3be3984f3c1a13a4db9fabe4acb',
    Argon2i: 'c814d9d1dc7f37aa13f0d77f2494bda1c8de6b016dd388d29952a4c4672b6ce8',
    Argon2id: '0d640df58d78766c08c037a34a8b53c9d01ef0452d75b65eb52520e96b01e659',
  };
  for (const [name, tag] of Object.entries(tags)) {
    const key = await s.importKey('raw-secret', Buffer.alloc(32, 1), name, false, ['deriveBits']);
    is(name, await s.deriveBits({ name, nonce: Buffer.alloc(16, 2), secretValue: Buffer.alloc(8, 3),
      associatedData: Buffer.alloc(12, 4), memory: 32, passes: 3, parallelism: 4 }, key, 256), tag);
  }

  // RFC 3394, section 4.1.
  const kek = await s.importKey('raw', b('000102030405060708090a0b0c0d0e0f'), 'AES-KW', false, ['wrapKey']);
  const inner = await s.importKey('raw', b('00112233445566778899aabbccddeeff'), { name: 'HMAC', hash: 'SHA-256' }, true, ['sign']);
  is('aes-kw', await s.wrapKey('raw', inner, kek, 'AES-KW'), '1fa68b0a8112b447aef34bd8fb5a7b829d3e862371d2cfe5');

  // RFC 7253, appendix A.
  const ocb = await s.importKey('raw-secret', b('000102030405060708090a0b0c0d0e0f'), 'AES-OCB', false, ['encrypt']);
  is('aes-ocb', await s.encrypt({ name: 'AES-OCB', iv: b('bbaa99887766554433221101'), additionalData: b('0001020304050607') }, ocb, b('0001020304050607')),
    '6820b3657b6f615a5725bda0d3b4eb3a257c9af1f8f03009');

  // RFC 5869, appendix A.1.
  const ikm = await s.importKey('raw', Buffer.alloc(22, 0x0b), 'HKDF', false, ['deriveBits']);
  is('hkdf', await s.deriveBits({ name: 'HKDF', hash: 'SHA-256', salt: b('000102030405060708090a0b0c'), info: b('f0f1f2f3f4f5f6f7f8f9') }, ikm, 336),
    '3cb25f25faacd57a90434f64d0362f2a2d2d0a90cf1a5a4c5db02d56ecc4c5bf34007208d5b887185865');

  // NIST SP 800-185, KMAC sample 1.
  const kmac = await s.importKey('raw-secret', b('404142434445464748494a4b4c4d4e4f505152535455565758595a5b5c5d5e5f'), 'KMAC128', false, ['sign']);
  is('kmac128', await s.sign({ name: 'KMAC128', outputLength: 256 }, kmac, b('00010203')),
    'e5780b0d3ea6f7d3a429c5706aa43a00fadbd7d49628839e3187243f456ee14e');

  // RFC 9861, section 5: the empty message.
  is('turboshake128', await s.digest({ name: 'TurboSHAKE128', outputLength: 256 }, new Uint8Array(0)),
    '1e415f1c5983aff2169217277d17bb538cd945a397ddec541f1ce41af2c1b74c');
  is('kt128', await s.digest({ name: 'KT128', outputLength: 256 }, new Uint8Array(0)),
    '1ac2d450fc3b4205d19da7bfca1b37513c0803577ac7167f06fe2ce1f0ef39e5');
})();
