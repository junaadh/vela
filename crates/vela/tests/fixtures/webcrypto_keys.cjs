// Node 26 SubtleCrypto: AES-KW, RSA, ECDSA, Ed25519, getPublicKey, supports.
'use strict';

const { subtle, SubtleCrypto, CryptoKey } = globalThis.crypto
  ? { subtle: crypto.subtle, SubtleCrypto: globalThis.SubtleCrypto, CryptoKey: globalThis.CryptoKey }
  : require('crypto').webcrypto;

const lines = [];
function hex(buf) {
  return Buffer.from(buf).toString('hex');
}
function show(value) {
  if (value instanceof ArrayBuffer) return 'ab:' + hex(value);
  if (value instanceof CryptoKey) {
    const alg = value.algorithm;
    const extra = alg.namedCurve || (alg.hash && alg.hash.name) || alg.length || '';
    return 'key:' + [value.type, value.extractable, alg.name, extra, value.usages.join('|')].join(',');
  }
  if (value && typeof value === 'object' && value.publicKey && value.privateKey) {
    return 'pair:' + show(value.publicKey) + '/' + show(value.privateKey);
  }
  try {
    return JSON.stringify(value);
  } catch {
    return String(value);
  }
}
function fail(err) {
  return '!' + err.name + ':' + err.message;
}
async function grab(label, fn) {
  try {
    lines.push(label + ' ' + show(await fn()));
  } catch (err) {
    lines.push(label + ' ' + fail(err));
  }
}
function grabSync(label, fn) {
  try {
    lines.push(label + ' ' + show(fn()));
  } catch (err) {
    lines.push(label + ' ' + fail(err));
  }
}

// RFC 3394 section 4.1.
const KW_KEK = Buffer.from('000102030405060708090a0b0c0d0e0f', 'hex');
const KW_KEY = Buffer.from('00112233445566778899aabbccddeeff', 'hex');
const KW_OUT = '1fa68b0a8112b447aef34bd8fb5a7b829d3e862371d2cfe5';

// RFC 8032 Ed25519 test 1.
const ED_SEED = Buffer.from('9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60', 'hex');
const ED_PUB = Buffer.from('d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a', 'hex');
const ED_SIG = 'e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e065224901555fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b';
const ED_PKCS8 = Buffer.concat([Buffer.from('302e020100300506032b657004220420', 'hex'), ED_SEED]);
const ED_SPKI = Buffer.concat([Buffer.from('302a300506032b6570032100', 'hex'), ED_PUB]);

// Fixed RSA-2048 pair used only as import material.
const RSA_SPKI = Buffer.from('MIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8AMIIBCgKCAQEAu+/pK7pWBNpM5HKTauqoiRwMjEUgJqATF/O+ZnuxH4V0Vs/0KAPRIUGly4U7nmfH5SZrJ6HYn1LnwFmAAeHHF4wxwoi8w7YXYnXqBhQA6EFx7iEaDCv/qqw8WUtUjWjAzQZx0fG/6XXrEerhJ+5CWzninYWCfrbjQl0NLEC6K5JHUREgcwEASLN7ttfFIbmr0Z15JmTBl2/wCG6hskx5rLEff/ck3g/Lh8ZwNXZe+pO85migLquskUO1SDWve6XGDBdtGQplQS5KejJMIVydkh7wIPkbIZNXGqNDmZyQgWY4YyOWEQHv4+cUjh+nhemZfROghOd0mrzKT/qqTZwZrQIDAQAB', 'base64');
const RSA_PKCS8 = Buffer.from('MIIEvQIBADANBgkqhkiG9w0BAQEFAASCBKcwggSjAgEAAoIBAQC77+krulYE2kzkcpNq6qiJHAyMRSAmoBMX875me7EfhXRWz/QoA9EhQaXLhTueZ8flJmsnodifUufAWYAB4ccXjDHCiLzDthdideoGFADoQXHuIRoMK/+qrDxZS1SNaMDNBnHR8b/pdesR6uEn7kJbOeKdhYJ+tuNCXQ0sQLorkkdRESBzAQBIs3u218UhuavRnXkmZMGXb/AIbqGyTHmssR9/9yTeD8uHxnA1dl76k7zmaKAuq6yRQ7VINa97pcYMF20ZCmVBLkp6MkwhXJ2SHvAg+Rshk1cao0OZnJCBZjhjI5YRAe/j5xSOH6eF6Zl9E6CE53SavMpP+qpNnBmtAgMBAAECggEAAo0uh3kzZ0P2dMiIb1RpvtjKY9IhblzQfYwB2v7VaAXmDzKqECwDGBY9075Gka87g8UqgcJ9ACa+PjqI1h20WAG/gDJei7KqbRwINhZp771JuG+rHJyxTyYg+J5g8r2IFpB+lZjYX+lJrHfZoDLoJDhsNvLD04gUnEdKoT3suSAwkQK/OpVTkpa5obIGg3Mfzeoy2KCvRF12zp3Ti4Bk82jl2+lbXvqva9f0rVMo1S3x6Zep+SxAiQahXEm1LNHTNPfKE/gbBokCnRW9cjXNC6rIHqjY82fCY41HAYCT1RPCw+Do9nir1C8kvSmnmSajkufziPVy7AxaT0GQLVVAoQKBgQDlLf0o1pxQ1x6xssqdt1aJc95DdN2HESAtRabiXwBx5EbWE+4mkY6IqNIMfOuJDiFLI6EyNq5CiZkQm0HNL+C/rqQr6Rj9fTmawgkqVBMuFyCzW5a/1XED8i+atkbgqgtRtTj0u61HyfCz9JjYGwoAonXaUs2T0Q/CYKCJYGBSIQKBgQDR7lW27CXqz4Iq7ceb8yi5xK2n0y7I3EYSlJAG36aIToltXrzht7yh4fBtbDMJClyx6XSebL1oguhR+rCRXdL4wgKG0DkMqUJmd4mU5507jlH0I2gUTScPPPnddeeb8aefybQCQfFg3C6mI+EUYfUu9aelRwmVjKv+MWuy5zYuDQKBgF2pje1CyF/BiynUiDos05EZaZzoBiFNPnlCHhImAWiKgui6/HmGw1nWpQG1jA1XWQP8a8S51D4dPhErYpkZGCE+npnTigMPSpuU8Wn7MluD2Dl1FQcRlD6onAv+srjexgF+ruhWS1srjNP/AvhPFKdtvfycGqhuqKIoG3QJj1QBAoGBAJr0JwSMLjixzkzNkkbEJs1oJR35PVE5deeFDQJl1tBJ2BqIkTaynmOHGCZMdSc5JM6VmWTOssgPyFeqiOXjsTO4UJEd5N45mS91EHJ+u4oYNNnVwJ8ri6ctxOj4fGqY5reE9H+uGPL70tsDJMIcxBNTc9kFJEfku5c2913oWA+JAoGAJcfn6edrEXMY3ptwc3oUwH0OJ0PA5ywGpFIyCi/RqtqOYSq1jr4hmBMlFV0eea8CldBkFdMFmVmXiFBpGPYmeYN7QEKAVCdKbIUQRRAXI1v+Onv7cYTTL3UJdeVdDmmRW7qlp3l7d89z8Rm85rHYeT0MLOYtNLfjcdN4M2T9rxY=', 'base64');

const MSG = Buffer.from('vela-webcrypto-2');
const RSA_EXP = new Uint8Array([1, 0, 1]);

function jwkShape(jwk) {
  return [jwk.kty, jwk.crv || '', jwk.n ? jwk.n.length : 0, jwk.d ? 1 : 0, jwk.x ? jwk.x.length : 0].join(',');
}

async function main() {
  grabSync('supports generate aes-kw', () => SubtleCrypto.supports('generateKey', { name: 'AES-KW', length: 256 }));
  grabSync('supports wrap aes-kw', () => SubtleCrypto.supports('wrapKey', 'AES-KW'));
  grabSync('supports generate rsa-pss', () => SubtleCrypto.supports('generateKey', {
    name: 'RSA-PSS', modulusLength: 2048, publicExponent: RSA_EXP, hash: 'SHA-256',
  }));
  grabSync('supports generate ecdsa', () => SubtleCrypto.supports('generateKey', { name: 'ECDSA', namedCurve: 'P-256' }));
  grabSync('supports generate ed25519', () => SubtleCrypto.supports('generateKey', 'Ed25519'));
  grabSync('supports sign pss', () => SubtleCrypto.supports('sign', { name: 'RSA-PSS', saltLength: 32 }));
  grabSync('supports sign pkcs1', () => SubtleCrypto.supports('sign', 'RSASSA-PKCS1-v1_5'));
  grabSync('supports sign ecdsa sha256', () => SubtleCrypto.supports('sign', { name: 'ECDSA', hash: 'SHA-256' }));
  grabSync('supports sign ed25519', () => SubtleCrypto.supports('sign', 'Ed25519'));
  grabSync('supports getPublicKey ecdsa', () => SubtleCrypto.supports('getPublicKey', 'ECDSA'));
  grabSync('supports getPublicKey ed25519', () => SubtleCrypto.supports('getPublicKey', 'Ed25519'));
  grabSync('supports import ecdsa', () => SubtleCrypto.supports('importKey', { name: 'ECDSA', namedCurve: 'P-384' }));

  const kek = await subtle.importKey('raw', KW_KEK, 'AES-KW', true, ['wrapKey', 'unwrapKey']);
  const payload = await subtle.importKey('raw', KW_KEY, 'AES-CBC', true, ['encrypt']);
  await grab('aes-kw rfc3394', async () => {
    const wrapped = await subtle.wrapKey('raw', payload, kek, 'AES-KW');
    return hex(wrapped) === KW_OUT;
  });
  await grab('aes-kw unwrap', async () => {
    const wrapped = Buffer.from(KW_OUT, 'hex');
    const key = await subtle.unwrapKey('raw', wrapped, kek, 'AES-KW', 'AES-CBC', true, ['encrypt']);
    return hex(await subtle.exportKey('raw', key)) === hex(KW_KEY);
  });
  await grab('aes-kw generate', async () => {
    const key = await subtle.generateKey({ name: 'AES-KW', length: 128 }, true, ['wrapKey', 'unwrapKey']);
    const raw = await subtle.exportKey('raw', key);
    const jwk = await subtle.exportKey('jwk', key);
    return [key.algorithm.name, key.algorithm.length, raw.byteLength, jwk.kty, jwk.key_ops.join('|')];
  });
  await grab('aes-kw bad usage', () => subtle.generateKey({ name: 'AES-KW', length: 128 }, true, ['encrypt']));
  await grab('aes-kw empty usage', () => subtle.generateKey({ name: 'AES-KW', length: 128 }, true, []));
  await grab('aes-kw bad length', () => subtle.importKey('raw', new Uint8Array(10), 'AES-KW', true, ['wrapKey']));
  await grab('aes-kw wrap short', async () => {
    const short = await subtle.importKey('raw', new Uint8Array(8), { name: 'HMAC', hash: 'SHA-256' }, true, ['sign']);
    return subtle.wrapKey('raw', short, kek, 'AES-KW');
  });
  await grab('aes-kw unwrap bad', () => subtle.unwrapKey(
    'raw', Buffer.alloc(24, 1), kek, 'AES-KW', 'AES-CBC', true, ['encrypt'],
  ));
  await grab('aes-kw jwk wrap', async () => {
    const jwk = await subtle.exportKey('jwk', payload);
    const text = JSON.stringify(jwk);
    try {
      const wrapped = await subtle.wrapKey('jwk', payload, kek, 'AES-KW');
      const key = await subtle.unwrapKey('jwk', wrapped, kek, 'AES-KW', 'AES-CBC', true, ['encrypt']);
      return ['ok', text.length % 8, key.algorithm.name];
    } catch (err) {
      return ['err', text.length % 8, err.name];
    }
  });

  const rsaOaep = { name: 'RSA-OAEP', hash: 'SHA-256' };
  const rsaPub = await subtle.importKey('spki', RSA_SPKI, rsaOaep, true, ['encrypt', 'wrapKey']);
  const rsaPriv = await subtle.importKey('pkcs8', RSA_PKCS8, rsaOaep, true, ['decrypt', 'unwrapKey']);
  await grab('rsa import', async () => [
    rsaPub.type, rsaPub.algorithm.modulusLength, hex(rsaPub.algorithm.publicExponent),
    rsaPriv.type, rsaPriv.algorithm.hash.name,
  ]);
  await grab('rsa export spki', async () => (await subtle.exportKey('spki', rsaPub)).byteLength > 0);
  await grab('rsa export pkcs8', async () => (await subtle.exportKey('pkcs8', rsaPriv)).byteLength > 0);
  await grab('rsa jwk public', async () => jwkShape(await subtle.exportKey('jwk', rsaPub)));
  await grab('rsa jwk private', async () => jwkShape(await subtle.exportKey('jwk', rsaPriv)));
  await grab('rsa jwk roundtrip', async () => {
    const jwk = await subtle.exportKey('jwk', rsaPriv);
    const key = await subtle.importKey('jwk', jwk, rsaOaep, true, ['decrypt', 'unwrapKey']);
    const again = await subtle.exportKey('jwk', key);
    return again.n === jwk.n && again.d === jwk.d && again.p === jwk.p;
  });
  await grab('rsa jwk d only', async () => {
    const jwk = await subtle.exportKey('jwk', rsaPriv);
    const slim = { kty: 'RSA', n: jwk.n, e: jwk.e, d: jwk.d };
    const key = await subtle.importKey('jwk', slim, rsaOaep, true, ['decrypt']);
    return key.type;
  });
  await grab('rsa wrap jwk', async () => {
    const blob = await subtle.wrapKey('jwk', payload, rsaPub, { name: 'RSA-OAEP' });
    const key = await subtle.unwrapKey(
      'jwk', blob, rsaPriv, { name: 'RSA-OAEP' }, 'AES-CBC', true, ['encrypt'],
    );
    return hex(await subtle.exportKey('raw', key)) === hex(KW_KEY);
  });
  await grab('rsa generate', async () => {
    const pair = await subtle.generateKey({
      name: 'RSA-OAEP', modulusLength: 2048, publicExponent: RSA_EXP, hash: 'SHA-256',
    }, false, ['encrypt', 'decrypt', 'wrapKey', 'unwrapKey']);
    return [
      pair.publicKey.extractable, pair.privateKey.extractable,
      pair.publicKey.usages.join('|'), pair.privateKey.usages.join('|'),
      pair.publicKey.algorithm.modulusLength,
    ];
  });
  await grab('rsa generate bad usage', () => subtle.generateKey({
    name: 'RSA-OAEP', modulusLength: 2048, publicExponent: RSA_EXP, hash: 'SHA-256',
  }, true, ['sign']));
  await grab('getPublicKey rsa', async () => subtle.getPublicKey(rsaPriv, ['encrypt']));

  const pkcs1Priv = await subtle.importKey('pkcs8', RSA_PKCS8, { name: 'RSASSA-PKCS1-v1_5', hash: 'SHA-256' }, true, ['sign']);
  const pkcs1Pub = await subtle.getPublicKey(pkcs1Priv, ['verify']);
  await grab('rsassa sign verify', async () => {
    const sig = await subtle.sign('RSASSA-PKCS1-v1_5', pkcs1Priv, MSG);
    const ok = await subtle.verify('RSASSA-PKCS1-v1_5', pkcs1Pub, sig, MSG);
    const bad = await subtle.verify('RSASSA-PKCS1-v1_5', pkcs1Pub, sig, Buffer.from('other'));
    return [sig.byteLength, ok, bad, pkcs1Pub.algorithm.name];
  });
  await grab('rsassa public sign', () => subtle.sign('RSASSA-PKCS1-v1_5', pkcs1Pub, MSG));
  await grab('rsassa generate', async () => {
    const pair = await subtle.generateKey({
      name: 'RSASSA-PKCS1-v1_5', modulusLength: 2048, publicExponent: RSA_EXP, hash: 'SHA-256',
    }, true, ['sign', 'verify']);
    const sig = await subtle.sign('RSASSA-PKCS1-v1_5', pair.privateKey, MSG);
    return [pair.publicKey.usages.join('|'), pair.privateKey.usages.join('|'), sig.byteLength,
      await subtle.verify('RSASSA-PKCS1-v1_5', pair.publicKey, sig, MSG)];
  });

  const pssPriv = await subtle.importKey('pkcs8', RSA_PKCS8, { name: 'RSA-PSS', hash: 'SHA-256' }, true, ['sign']);
  const pssPub = await subtle.importKey('spki', RSA_SPKI, { name: 'RSA-PSS', hash: 'SHA-256' }, true, ['verify']);
  await grab('pss sign verify', async () => {
    const alg = { name: 'RSA-PSS', saltLength: 32 };
    const sig = await subtle.sign(alg, pssPriv, MSG);
    return [sig.byteLength, await subtle.verify(alg, pssPub, sig, MSG),
      await subtle.verify(alg, pssPub, sig, Buffer.from('other'))];
  });
  await grab('pss missing salt', () => subtle.sign({ name: 'RSA-PSS' }, pssPriv, MSG));
  await grab('pss generate', async () => {
    const pair = await subtle.generateKey({
      name: 'RSA-PSS', modulusLength: 2048, publicExponent: RSA_EXP, hash: 'SHA-256',
    }, true, ['sign', 'verify']);
    return [pair.publicKey.algorithm.name, pair.privateKey.algorithm.hash.name];
  });
  await grab('rsa import raw', () => subtle.importKey('raw', RSA_SPKI, rsaOaep, true, ['encrypt']));
  await grab('rsa bad hash', () => subtle.importKey('spki', RSA_SPKI, { name: 'RSA-OAEP', hash: 'SHA-3' }, true, ['encrypt']));
  await grab('rsa usage', () => subtle.importKey('spki', RSA_SPKI, rsaOaep, true, ['decrypt']));

  const ec = await subtle.generateKey({ name: 'ECDSA', namedCurve: 'P-256' }, true, ['sign', 'verify']);
  await grab('ecdsa generate', async () => [
    ec.publicKey.type, ec.privateKey.type, ec.publicKey.extractable,
    ec.publicKey.algorithm.namedCurve, ec.publicKey.usages.join('|'), ec.privateKey.usages.join('|'),
  ]);
  await grab('ecdsa export raw', async () => (await subtle.exportKey('raw', ec.publicKey)).byteLength);
  await grab('ecdsa export spki pkcs8', async () => [
    (await subtle.exportKey('spki', ec.publicKey)).byteLength > 0,
    (await subtle.exportKey('pkcs8', ec.privateKey)).byteLength > 0,
  ]);
  await grab('ecdsa jwk', async () => {
    const pub = await subtle.exportKey('jwk', ec.publicKey);
    const priv = await subtle.exportKey('jwk', ec.privateKey);
    return [jwkShape(pub), jwkShape(priv)];
  });
  await grab('ecdsa roundtrip', async () => {
    const raw = await subtle.exportKey('raw', ec.publicKey);
    const imported = await subtle.importKey('raw', raw, { name: 'ECDSA', namedCurve: 'P-256' }, true, ['verify']);
    const jwk = await subtle.exportKey('jwk', ec.privateKey);
    const priv = await subtle.importKey('jwk', jwk, { name: 'ECDSA', namedCurve: 'P-256' }, true, ['sign']);
    const alg = { name: 'ECDSA', hash: 'SHA-256' };
    const sig = await subtle.sign(alg, priv, MSG);
    return [sig.byteLength, await subtle.verify(alg, imported, sig, MSG),
      await subtle.verify(alg, imported, sig, Buffer.from('other')),
      await subtle.verify(alg, imported, new Uint8Array(10), MSG)];
  });
  await grab('ecdsa p256 sha384 verify', async () => {
    const sig = await subtle.sign({ name: 'ECDSA', hash: 'SHA-256' }, ec.privateKey, MSG);
    return subtle.verify({ name: 'ECDSA', hash: 'SHA-384' }, ec.publicKey, sig, MSG);
  });
  await grab('ecdsa p384', async () => {
    const pair = await subtle.generateKey({ name: 'ECDSA', namedCurve: 'P-384' }, true, ['sign', 'verify']);
    const alg = { name: 'ECDSA', hash: 'SHA-384' };
    const sig = await subtle.sign(alg, pair.privateKey, MSG);
    const raw = await subtle.exportKey('raw', pair.publicKey);
    return [sig.byteLength, raw.byteLength, await subtle.verify(alg, pair.publicKey, sig, MSG)];
  });
  await grab('ecdsa curve mismatch', async () => {
    const raw = await subtle.exportKey('raw', ec.publicKey);
    return subtle.importKey('raw', raw, { name: 'ECDSA', namedCurve: 'P-384' }, true, ['verify']);
  });
  await grab('getPublicKey ecdsa', async () => subtle.getPublicKey(ec.privateKey, ['verify']));
  await grab('getPublicKey ecdsa bad', () => subtle.getPublicKey(ec.privateKey, ['sign']));
  await grab('ecdsa wrap jwk', async () => {
    const wrap = await subtle.generateKey({ name: 'AES-GCM', length: 256 }, true, ['wrapKey', 'unwrapKey']);
    const iv = new Uint8Array(12);
    const blob = await subtle.wrapKey('jwk', ec.privateKey, wrap, { name: 'AES-GCM', iv });
    const key = await subtle.unwrapKey(
      'jwk', blob, wrap, { name: 'AES-GCM', iv },
      { name: 'ECDSA', namedCurve: 'P-256' }, true, ['sign'],
    );
    return key.type;
  });

  const edPriv = await subtle.importKey('pkcs8', ED_PKCS8, 'Ed25519', true, ['sign']);
  const edPub = await subtle.importKey('spki', ED_SPKI, 'Ed25519', true, ['verify']);
  await grab('ed25519 rfc8032', async () => {
    const sig = await subtle.sign('Ed25519', edPriv, new Uint8Array(0));
    return [hex(sig) === ED_SIG, await subtle.verify('Ed25519', edPub, Buffer.from(ED_SIG, 'hex'), new Uint8Array(0))];
  });
  await grab('ed25519 raw', async () => {
    const key = await subtle.importKey('raw', ED_PUB, 'Ed25519', true, ['verify']);
    return [hex(await subtle.exportKey('raw', key)) === hex(ED_PUB), key.algorithm.name];
  });
  await grab('ed25519 jwk', async () => {
    const jwk = await subtle.exportKey('jwk', edPriv);
    const key = await subtle.importKey('jwk', jwk, 'Ed25519', true, ['sign']);
    const sig = await subtle.sign('Ed25519', key, new Uint8Array(0));
    return [jwkShape(jwk), hex(sig) === ED_SIG];
  });
  await grab('ed25519 generate', async () => {
    const pair = await subtle.generateKey('Ed25519', true, ['sign', 'verify']);
    const sig = await subtle.sign('Ed25519', pair.privateKey, MSG);
    return [pair.publicKey.algorithm.name, sig.byteLength,
      await subtle.verify('Ed25519', pair.publicKey, sig, MSG),
      await subtle.verify('Ed25519', pair.publicKey, sig, Buffer.from('other'))];
  });
  await grab('getPublicKey ed25519', async () => {
    const pub = await subtle.getPublicKey(edPriv, ['verify']);
    return hex(await subtle.exportKey('raw', pub)) === hex(ED_PUB);
  });
  await grab('ed25519 bad usage', () => subtle.importKey('raw', ED_PUB, 'Ed25519', true, ['sign']));
  await grab('ed25519 bad raw', () => subtle.importKey('raw', new Uint8Array(16), 'Ed25519', true, ['verify']));
  await grab('export raw private', () => subtle.exportKey('raw', edPriv));
  await grab('export pkcs8 public', () => subtle.exportKey('pkcs8', edPub));
  await grab('copy hook', async () => typeof CryptoKey.prototype !== 'undefined');

  // A key's bytes, and nothing of the pool they lie in.
  for (const length of [16, 32]) {
    const jwk = { kty: 'oct', k: Buffer.alloc(length, 7).toString('base64url'), alg: 'A' + length * 8 + 'GCM' };
    await grab('raw of a jwk ' + length, async () => subtle.exportKey('raw', await subtle.importKey('jwk', jwk, 'AES-GCM', true, ['encrypt'])));
  }
  process.stdout.write(lines.join('\n') + '\n');
}

main().catch((err) => {
  process.stderr.write(String(err && err.stack || err) + '\n');
  process.exitCode = 1;
});
