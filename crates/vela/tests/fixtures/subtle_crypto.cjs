// Node 26 SubtleCrypto: supports, wrapKey, unwrapKey, getPublicKey,
// encapsulateBits, encapsulateKey, decapsulateBits, decapsulateKey.
'use strict';

const { subtle, SubtleCrypto, CryptoKey } = globalThis.crypto
  ? { subtle: crypto.subtle, SubtleCrypto: globalThis.SubtleCrypto, CryptoKey: globalThis.CryptoKey }
  : require('crypto').webcrypto;

const lines = [];
function show(value) {
  if (value instanceof ArrayBuffer) return 'ab:' + Buffer.from(value).toString('hex');
  if (value instanceof CryptoKey) {
    return 'key:' + [value.type, value.extractable, value.algorithm.name, value.usages.join('|')].join(',');
  }
  if (value && typeof value === 'object' && value.ciphertext && value.sharedKey) {
    const shared = value.sharedKey instanceof CryptoKey
      ? show(value.sharedKey)
      : show(value.sharedKey);
    return 'encap:' + shared + ':' + show(value.ciphertext);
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
function shape(label, owner) {
  const d = Object.getOwnPropertyDescriptor(owner, label);
  if (!d) {
    lines.push('shape ' + label + ' missing');
    return;
  }
  lines.push('shape ' + label + ' ' + [
    d.value.name,
    d.value.length,
    Object.hasOwn(d.value, 'prototype'),
    d.writable ? 1 : 0,
    d.enumerable ? 1 : 0,
    d.configurable ? 1 : 0,
  ].join(' '));
}

async function main() {
  for (const name of [
    'wrapKey', 'unwrapKey', 'getPublicKey',
    'encapsulateBits', 'encapsulateKey', 'decapsulateBits', 'decapsulateKey',
  ]) shape(name, SubtleCrypto.prototype);
  shape('supports', SubtleCrypto);

  grabSync('supports none', () => SubtleCrypto.supports());
  grabSync('supports one', () => SubtleCrypto.supports('digest'));
  grabSync('supports digest sha256', () => SubtleCrypto.supports('digest', 'SHA-256'));
  grabSync('supports digest sha-256 lower', () => SubtleCrypto.supports('digest', 'sha-256'));
  grabSync('supports digest object', () => SubtleCrypto.supports('digest', { name: 'SHA-384' }));
  grabSync('supports digest unknown', () => SubtleCrypto.supports('digest', 'SHA-3'));
  grabSync('supports encrypt aes-gcm', () => SubtleCrypto.supports('encrypt', 'AES-GCM'));
  grabSync('supports encrypt aes-kw', () => SubtleCrypto.supports('encrypt', 'AES-KW'));
  grabSync('supports wrap aes-gcm', () => SubtleCrypto.supports('wrapKey', 'AES-GCM'));
  grabSync('supports wrap aes-cbc', () => SubtleCrypto.supports('wrapKey', 'AES-CBC'));
  grabSync('supports wrap aes-ctr', () => SubtleCrypto.supports('wrapKey', 'AES-CTR'));
  grabSync('supports wrap rsa-oaep', () => SubtleCrypto.supports('wrapKey', 'RSA-OAEP'));
  grabSync('supports getPublicKey rsa-oaep', () => SubtleCrypto.supports('getPublicKey', 'RSA-OAEP'));
  grabSync('supports getPublicKey aes', () => SubtleCrypto.supports('getPublicKey', 'AES-GCM'));
  grabSync('supports unknown op', () => SubtleCrypto.supports('frobnicate', 'AES-GCM'));
  grabSync('supports bad algorithm', () => SubtleCrypto.supports('digest', null));
  grabSync('supports deriveBits length', () => SubtleCrypto.supports('deriveBits', { name: 'HKDF', hash: 'SHA-256' }, 256));
  grabSync('supports deriveBits bad length', () => SubtleCrypto.supports('deriveBits', { name: 'HKDF', hash: 'SHA-256' }, 7));
  grabSync('supports length nan', () => SubtleCrypto.supports('deriveBits', 'HKDF', Number.NaN));
  grabSync('supports importKey rsa', () => SubtleCrypto.supports('importKey', 'RSA-OAEP'));
  grabSync('supports exportKey aes', () => SubtleCrypto.supports('exportKey', 'AES-GCM'));
  grabSync('supports encrypt aes-gcm iv', () => SubtleCrypto.supports('encrypt', { name: 'AES-GCM', iv: new Uint8Array(12) }));
  grabSync('supports deriveKey', () => SubtleCrypto.supports('deriveKey', { name: 'HKDF', hash: 'SHA-256', salt: new Uint8Array(1), info: new Uint8Array(1) }, { name: 'AES-GCM', length: 256 }));
  grabSync('supports sign hmac', () => SubtleCrypto.supports('sign', { name: 'HMAC', hash: 'SHA-256' }));

  const wrapping = await subtle.importKey('raw', new Uint8Array(32).fill(7), 'AES-GCM', true, ['wrapKey', 'unwrapKey', 'encrypt', 'decrypt']);
  const toWrap = await subtle.importKey('raw', new Uint8Array(16).fill(9), 'AES-CBC', true, ['encrypt', 'decrypt']);
  const ctr = await subtle.importKey('raw', new Uint8Array(16).fill(3), 'AES-CTR', true, ['wrapKey', 'unwrapKey']);
  await grab('wrap unwrap aes-ctr', async () => {
    const alg = { name: 'AES-CTR', counter: new Uint8Array(16), length: 64 };
    const blob = await subtle.wrapKey('raw', toWrap, ctr, alg);
    const key = await subtle.unwrapKey('raw', blob, ctr, alg, 'AES-CBC', true, ['encrypt']);
    return [blob.byteLength, key.algorithm.name];
  });
  const iv = new Uint8Array(12);
  const wrapped = await subtle.wrapKey('raw', toWrap, wrapping, { name: 'AES-GCM', iv });
  await grab('wrap raw aes-gcm', async () => wrapped);
  await grab('unwrap raw aes-gcm', async () => {
    const key = await subtle.unwrapKey(
      'raw', wrapped, wrapping, { name: 'AES-GCM', iv },
      { name: 'AES-CBC' }, true, ['encrypt', 'decrypt'],
    );
    const raw = await subtle.exportKey('raw', key);
    const orig = await subtle.exportKey('raw', toWrap);
    return Buffer.from(raw).equals(Buffer.from(orig));
  });
  await grab('wrap jwk', async () => {
    const jwkWrapped = await subtle.wrapKey('jwk', toWrap, wrapping, { name: 'AES-GCM', iv });
    const key = await subtle.unwrapKey(
      'jwk', jwkWrapped, wrapping, { name: 'AES-GCM', iv },
      { name: 'AES-CBC' }, true, ['encrypt'],
    );
    return [key.algorithm.name, key.extractable, key.usages.join('|')];
  });

  const cbcWrap = await subtle.generateKey({ name: 'AES-CBC', length: 256 }, true, ['wrapKey', 'unwrapKey']);
  const cbcIv = new Uint8Array(16);
  await grab('wrap unwrap aes-cbc', async () => {
    const blob = await subtle.wrapKey('raw', toWrap, cbcWrap, { name: 'AES-CBC', iv: cbcIv });
    const key = await subtle.unwrapKey(
      'raw', blob, cbcWrap, { name: 'AES-CBC', iv: cbcIv },
      { name: 'AES-CBC' }, true, ['encrypt'],
    );
    return key.algorithm.name;
  });

  const noExtract = await subtle.generateKey({ name: 'AES-CBC', length: 128 }, false, ['encrypt']);
  await grab('wrap not extractable', () => subtle.wrapKey('raw', noExtract, wrapping, { name: 'AES-GCM', iv }));
  await grab('wrap bad format', () => subtle.wrapKey('hex', toWrap, wrapping, { name: 'AES-GCM', iv }));
  await grab('wrap not key', () => subtle.wrapKey('raw', {}, wrapping, { name: 'AES-GCM', iv }));
  await grab('wrap missing usage', async () => {
    const key = await subtle.generateKey({ name: 'AES-GCM', length: 256 }, true, ['encrypt']);
    return subtle.wrapKey('raw', toWrap, key, { name: 'AES-GCM', iv });
  });
  await grab('wrap algorithm mismatch', () => subtle.wrapKey('raw', toWrap, wrapping, { name: 'AES-CBC', iv: cbcIv }));
  await grab('wrap aes-kw', () => subtle.wrapKey('raw', toWrap, wrapping, 'AES-KW'));
  await grab('wrap aes-ctr', () => subtle.wrapKey('raw', toWrap, wrapping, { name: 'AES-CTR', counter: new Uint8Array(16), length: 64 }));
  await grab('unwrap bad usages', () => subtle.unwrapKey(
    'raw', wrapped, wrapping, { name: 'AES-GCM', iv }, { name: 'AES-CBC' }, true, 'encrypt',
  ));
  await grab('unwrap missing usage', async () => {
    const key = await subtle.generateKey({ name: 'AES-GCM', length: 256 }, true, ['decrypt']);
    return subtle.unwrapKey('raw', wrapped, key, { name: 'AES-GCM', iv }, { name: 'AES-CBC' }, true, ['encrypt']);
  });
  await grab('unwrap bad cipher', () => subtle.unwrapKey(
    'raw', new Uint8Array(8), wrapping, { name: 'AES-GCM', iv }, { name: 'AES-CBC' }, true, ['encrypt'],
  ));

  // A test key pair made for this file.
  const spkiDer = Buffer.from('MIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8AMIIBCgKCAQEAu+/pK7pWBNpM5HKTauqoiRwMjEUgJqATF/O+ZnuxH4V0Vs/0KAPRIUGly4U7nmfH5SZrJ6HYn1LnwFmAAeHHF4wxwoi8w7YXYnXqBhQA6EFx7iEaDCv/qqw8WUtUjWjAzQZx0fG/6XXrEerhJ+5CWzninYWCfrbjQl0NLEC6K5JHUREgcwEASLN7ttfFIbmr0Z15JmTBl2/wCG6hskx5rLEff/ck3g/Lh8ZwNXZe+pO85migLquskUO1SDWve6XGDBdtGQplQS5KejJMIVydkh7wIPkbIZNXGqNDmZyQgWY4YyOWEQHv4+cUjh+nhemZfROghOd0mrzKT/qqTZwZrQIDAQAB', 'base64');
  const pkcs8Der = Buffer.from('MIIEvQIBADANBgkqhkiG9w0BAQEFAASCBKcwggSjAgEAAoIBAQC77+krulYE2kzkcpNq6qiJHAyMRSAmoBMX875me7EfhXRWz/QoA9EhQaXLhTueZ8flJmsnodifUufAWYAB4ccXjDHCiLzDthdideoGFADoQXHuIRoMK/+qrDxZS1SNaMDNBnHR8b/pdesR6uEn7kJbOeKdhYJ+tuNCXQ0sQLorkkdRESBzAQBIs3u218UhuavRnXkmZMGXb/AIbqGyTHmssR9/9yTeD8uHxnA1dl76k7zmaKAuq6yRQ7VINa97pcYMF20ZCmVBLkp6MkwhXJ2SHvAg+Rshk1cao0OZnJCBZjhjI5YRAe/j5xSOH6eF6Zl9E6CE53SavMpP+qpNnBmtAgMBAAECggEAAo0uh3kzZ0P2dMiIb1RpvtjKY9IhblzQfYwB2v7VaAXmDzKqECwDGBY9075Gka87g8UqgcJ9ACa+PjqI1h20WAG/gDJei7KqbRwINhZp771JuG+rHJyxTyYg+J5g8r2IFpB+lZjYX+lJrHfZoDLoJDhsNvLD04gUnEdKoT3suSAwkQK/OpVTkpa5obIGg3Mfzeoy2KCvRF12zp3Ti4Bk82jl2+lbXvqva9f0rVMo1S3x6Zep+SxAiQahXEm1LNHTNPfKE/gbBokCnRW9cjXNC6rIHqjY82fCY41HAYCT1RPCw+Do9nir1C8kvSmnmSajkufziPVy7AxaT0GQLVVAoQKBgQDlLf0o1pxQ1x6xssqdt1aJc95DdN2HESAtRabiXwBx5EbWE+4mkY6IqNIMfOuJDiFLI6EyNq5CiZkQm0HNL+C/rqQr6Rj9fTmawgkqVBMuFyCzW5a/1XED8i+atkbgqgtRtTj0u61HyfCz9JjYGwoAonXaUs2T0Q/CYKCJYGBSIQKBgQDR7lW27CXqz4Iq7ceb8yi5xK2n0y7I3EYSlJAG36aIToltXrzht7yh4fBtbDMJClyx6XSebL1oguhR+rCRXdL4wgKG0DkMqUJmd4mU5507jlH0I2gUTScPPPnddeeb8aefybQCQfFg3C6mI+EUYfUu9aelRwmVjKv+MWuy5zYuDQKBgF2pje1CyF/BiynUiDos05EZaZzoBiFNPnlCHhImAWiKgui6/HmGw1nWpQG1jA1XWQP8a8S51D4dPhErYpkZGCE+npnTigMPSpuU8Wn7MluD2Dl1FQcRlD6onAv+srjexgF+ruhWS1srjNP/AvhPFKdtvfycGqhuqKIoG3QJj1QBAoGBAJr0JwSMLjixzkzNkkbEJs1oJR35PVE5deeFDQJl1tBJ2BqIkTaynmOHGCZMdSc5JM6VmWTOssgPyFeqiOXjsTO4UJEd5N45mS91EHJ+u4oYNNnVwJ8ri6ctxOj4fGqY5reE9H+uGPL70tsDJMIcxBNTc9kFJEfku5c2913oWA+JAoGAJcfn6edrEXMY3ptwc3oUwH0OJ0PA5ywGpFIyCi/RqtqOYSq1jr4hmBMlFV0eea8CldBkFdMFmVmXiFBpGPYmeYN7QEKAVCdKbIUQRRAXI1v+Onv7cYTTL3UJdeVdDmmRW7qlp3l7d89z8Rm85rHYeT0MLOYtNLfjcdN4M2T9rxY=', 'base64');
  const rsaAlg = { name: 'RSA-OAEP', hash: 'SHA-256' };
  const rsa = {
    publicKey: await subtle.importKey('spki', spkiDer, rsaAlg, true, ['encrypt', 'wrapKey']),
    privateKey: await subtle.importKey('pkcs8', pkcs8Der, rsaAlg, true, ['decrypt', 'unwrapKey']),
  };
  await grab('getPublicKey', async () => subtle.getPublicKey(rsa.privateKey, ['encrypt', 'wrapKey']));
  await grab('getPublicKey public', () => subtle.getPublicKey(rsa.publicKey, ['encrypt']));
  await grab('getPublicKey secret', () => subtle.getPublicKey(toWrap, ['encrypt']));
  await grab('getPublicKey empty usages', () => subtle.getPublicKey(rsa.privateKey, []));
  await grab('getPublicKey bad usage', () => subtle.getPublicKey(rsa.privateKey, ['decrypt']));
  await grab('getPublicKey not array', () => subtle.getPublicKey(rsa.privateKey, 'encrypt'));
  await grab('wrap rsa-oaep', async () => {
    const blob = await subtle.wrapKey('raw', toWrap, rsa.publicKey, { name: 'RSA-OAEP' });
    const key = await subtle.unwrapKey(
      'raw', blob, rsa.privateKey, { name: 'RSA-OAEP' },
      { name: 'AES-CBC' }, true, ['encrypt'],
    );
    const raw = await subtle.exportKey('raw', key);
    const orig = await subtle.exportKey('raw', toWrap);
    return Buffer.from(raw).equals(Buffer.from(orig));
  });
  await grab('wrap spki', async () => {
    const blob = await subtle.wrapKey('spki', rsa.publicKey, wrapping, { name: 'AES-GCM', iv });
    const key = await subtle.unwrapKey(
      'spki', blob, wrapping, { name: 'AES-GCM', iv },
      { name: 'RSA-OAEP', hash: 'SHA-256' }, true, ['encrypt'],
    );
    return [key.type, key.algorithm.name];
  });

  await grab('encapsulateBits no key', () => subtle.encapsulateBits('ML-KEM-768', null));
  await grab('encapsulateBits bad alg', () => subtle.encapsulateBits(null, toWrap));
  await grab('encapsulateBits aes', () => subtle.encapsulateBits('AES-GCM', toWrap));
  await grab('encapsulateKey bad usages', () => subtle.encapsulateKey('ML-KEM-768', toWrap, 'AES-GCM', true, 'encrypt'));
  await grab('decapsulateBits bad cipher', () => subtle.decapsulateBits('ML-KEM-768', toWrap, null));
  await grab('decapsulateKey aes', () => subtle.decapsulateKey('AES-GCM', toWrap, new Uint8Array(4), 'AES-GCM', true, ['encrypt']));

  await grab('wrapKey wrong this', () => SubtleCrypto.prototype.wrapKey.call({}, 'raw', toWrap, wrapping, { name: 'AES-GCM', iv }));
  await grab('getPublicKey wrong this', () => subtle.getPublicKey.call({}, rsa.privateKey, ['encrypt']));

  process.stdout.write(lines.join('\n') + '\n');
}

main().catch((err) => {
  console.error(fail(err));
  process.exitCode = 1;
});
