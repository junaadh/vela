// A key is made only with usages it can have, and is used only for what it
// was made for: the algorithm, the usages and `extractable` are all held to.
'use strict';

const { subtle } = globalThis.crypto;

async function show(label, run) {
  try {
    const value = await run();
    let text = 'ok';
    if (value && value.publicKey) text = value.publicKey.usages.join('|') + ' / ' + value.privateKey.usages.join('|');
    else if (value && value.usages) text = value.type + ' ' + value.usages.join('|');
    console.log(label, text);
  } catch (error) {
    console.log(label, error.name, error.code, error.message);
  }
}

const bytes = new Uint8Array(32).fill(7);
const iv = new Uint8Array(16);
const rsa = { modulusLength: 2048, publicExponent: new Uint8Array([1, 0, 1]), hash: 'SHA-256' };

async function main() {
  const families = [
    ['AES-GCM', { name: 'AES-GCM', length: 256 }],
    ['AES-CBC', { name: 'AES-CBC', length: 128 }],
    ['AES-CTR', { name: 'AES-CTR', length: 192 }],
    ['AES-KW', { name: 'AES-KW', length: 256 }],
    ['HMAC', { name: 'HMAC', hash: 'SHA-256' }],
    ['RSA-OAEP', { name: 'RSA-OAEP', ...rsa }],
    ['RSA-PSS', { name: 'RSA-PSS', ...rsa }],
    ['RSASSA-PKCS1-v1_5', { name: 'RSASSA-PKCS1-v1_5', ...rsa }],
    ['ECDSA', { name: 'ECDSA', namedCurve: 'P-256' }],
    ['Ed25519', { name: 'Ed25519' }],
  ];
  const all = ['encrypt', 'decrypt', 'sign', 'verify', 'deriveKey', 'deriveBits', 'wrapKey', 'unwrapKey'];
  for (const [name, algorithm] of families) {
    await show(name + ' generate none', () => subtle.generateKey(algorithm, true, []));
    for (const usage of all) {
      await show(name + ' generate ' + usage, () => subtle.generateKey(algorithm, true, [usage]));
    }
  }

  for (const name of ['AES-GCM', 'AES-CBC', 'AES-CTR', 'AES-KW', 'HMAC', 'HKDF', 'PBKDF2']) {
    const algorithm = name === 'HMAC' ? { name, hash: 'SHA-256' } : name;
    const extractable = name !== 'HKDF' && name !== 'PBKDF2';
    await show(name + ' import none', () => subtle.importKey('raw', bytes, algorithm, extractable, []));
    for (const usage of all) {
      await show(name + ' import ' + usage, () => subtle.importKey('raw', bytes, algorithm, extractable, [usage]));
    }
  }

  await show('not a list', () => subtle.importKey('raw', bytes, 'AES-GCM', true, 'encrypt'));
  await show('no such usage', () => subtle.importKey('raw', bytes, 'AES-GCM', true, ['encrypt', 'all']));
  await show('no such usage generate', () => subtle.generateKey({ name: 'AES-GCM', length: 128 }, true, ['all']));
  await show('no such usage unwrap', () => subtle.unwrapKey('raw', bytes, null, 'AES-KW', 'AES-GCM', true, ['all']));
  await show('order and repeats', () => subtle.importKey('raw', bytes, 'AES-GCM', true, ['wrapKey', 'encrypt', 'encrypt']));
  await show('derivation extractable', () => subtle.importKey('raw', bytes, 'HKDF', true, ['deriveBits']));

  for (const name of ['RSA-OAEP', 'ECDSA', 'Ed25519']) {
    const algorithm = name === 'RSA-OAEP' ? { name, ...rsa } : { name, namedCurve: 'P-256' };
    const usages = name === 'RSA-OAEP' ? ['encrypt', 'decrypt'] : ['sign', 'verify'];
    const pair = await subtle.generateKey(algorithm, true, usages);
    const spki = await subtle.exportKey('spki', pair.publicKey);
    const pkcs8 = await subtle.exportKey('pkcs8', pair.privateKey);
    const privateJwk = await subtle.exportKey('jwk', pair.privateKey);
    const publicJwk = await subtle.exportKey('jwk', pair.publicKey);
    await show(name + ' spki none', () => subtle.importKey('spki', spki, algorithm, true, []));
    await show(name + ' spki private usage', () => subtle.importKey('spki', spki, algorithm, true, [usages[name === 'RSA-OAEP' ? 1 : 0]]));
    await show(name + ' pkcs8 none', () => subtle.importKey('pkcs8', pkcs8, algorithm, true, []));
    await show(name + ' pkcs8 public usage', () => subtle.importKey('pkcs8', pkcs8, algorithm, true, [usages[name === 'RSA-OAEP' ? 0 : 1]]));
    await show(name + ' jwk private none', () => subtle.importKey('jwk', privateJwk, algorithm, true, []));
    await show(name + ' jwk public none', () => subtle.importKey('jwk', publicJwk, algorithm, true, []));
    await show(name + ' getPublicKey private usage', () => subtle.getPublicKey(pair.privateKey, [usages[name === 'RSA-OAEP' ? 1 : 0]]));
    const locked = await subtle.generateKey(algorithm, false, usages);
    await show(name + ' locked pkcs8', () => subtle.exportKey('pkcs8', locked.privateKey));
    await show(name + ' locked jwk', () => subtle.exportKey('jwk', locked.privateKey));
    await show(name + ' locked public', async () => void await subtle.exportKey('spki', locked.publicKey));
  }

  const jwk = { kty: 'oct', k: Buffer.from(bytes).toString('base64url') };
  const changes = {
    'key_ops': { key_ops: ['decrypt'] },
    'key_ops repeated': { key_ops: ['encrypt', 'encrypt'] },
    'key_ops enough': { key_ops: ['encrypt', 'decrypt'] },
    'use': { use: 'sig' },
    'ext': { ext: false },
    'kty': { kty: 'RSA' },
    'no k': { k: undefined },
  };
  for (const [label, change] of Object.entries(changes)) {
    await show('jwk ' + label, () => subtle.importKey('jwk', { ...jwk, ...change }, 'AES-GCM', true, ['encrypt']));
  }

  // One key of each kind, then every operation with each of them.
  const keys = {
    gcm: await subtle.importKey('raw', bytes, 'AES-GCM', false, ['encrypt', 'decrypt', 'wrapKey', 'unwrapKey']),
    'gcm encrypt only': await subtle.importKey('raw', bytes, 'AES-GCM', false, ['encrypt']),
    cbc: await subtle.importKey('raw', bytes, 'AES-CBC', true, ['encrypt', 'decrypt']),
    kw: await subtle.importKey('raw', bytes, 'AES-KW', true, ['wrapKey']),
    hmac: await subtle.importKey('raw', bytes, { name: 'HMAC', hash: 'SHA-256' }, false, ['sign']),
    hkdf: await subtle.importKey('raw', bytes, 'HKDF', false, ['deriveBits']),
    pbkdf2: await subtle.importKey('raw', bytes, 'PBKDF2', false, ['deriveKey']),
  };
  const hkdf = { name: 'HKDF', hash: 'SHA-256', salt: bytes, info: bytes };
  const pbkdf2 = { name: 'PBKDF2', hash: 'SHA-256', salt: bytes, iterations: 1 };
  const gcm = { name: 'AES-GCM', iv: iv.subarray(0, 12) };
  const operations = {
    'encrypt gcm': (key) => subtle.encrypt(gcm, key, bytes),
    'encrypt cbc': (key) => subtle.encrypt({ name: 'AES-CBC', iv }, key, bytes),
    'decrypt cbc': (key) => subtle.decrypt({ name: 'AES-CBC', iv }, key, new Uint8Array(16)),
    'encrypt kw': (key) => subtle.encrypt({ name: 'AES-KW' }, key, bytes),
    'sign hmac': (key) => subtle.sign('HMAC', key, bytes),
    'verify hmac': (key) => subtle.verify('HMAC', key, bytes, bytes),
    'sign ed25519': (key) => subtle.sign('Ed25519', key, bytes),
    'bits hkdf': (key) => subtle.deriveBits(hkdf, key, 128),
    'bits pbkdf2': (key) => subtle.deriveBits(pbkdf2, key, 128),
    'key hkdf': (key) => subtle.deriveKey(hkdf, key, { name: 'AES-GCM', length: 128 }, true, ['encrypt']),
    'key pbkdf2': (key) => subtle.deriveKey(pbkdf2, key, { name: 'AES-GCM', length: 128 }, true, ['encrypt']),
    'key pbkdf2 none': (key) => subtle.deriveKey(pbkdf2, key, { name: 'AES-GCM', length: 128 }, true, []),
    'key pbkdf2 sign': (key) => subtle.deriveKey(pbkdf2, key, { name: 'AES-GCM', length: 128 }, true, ['sign']),
    'wrap with': (key) => subtle.wrapKey('raw', keys.cbc, key, gcm),
    'wrap locked': (key) => subtle.wrapKey('raw', key, keys.gcm, gcm),
    'export': (key) => subtle.exportKey('raw', key),
  };
  for (const [operation, run] of Object.entries(operations)) {
    for (const [name, key] of Object.entries(keys)) {
      await show(operation + ' with ' + name, async () => void await run(key));
    }
  }

  // The properties of a key can be written over; what it may do stays.
  const key = keys['gcm encrypt only'];
  console.log('same object', key.usages === key.usages, key.algorithm === key.algorithm);
  key.usages.push('decrypt');
  key.algorithm.name = 'AES-CBC';
  Object.defineProperty(key, 'extractable', { value: true });
  await show('written usages', () => subtle.decrypt(gcm, key, bytes));
  await show('written algorithm', () => subtle.encrypt({ name: 'AES-CBC', iv }, key, bytes));
  await show('written extractable', () => subtle.exportKey('raw', key));
  const copy = structuredClone(key);
  console.log('clone', copy.usages.join('|'), copy.algorithm.name, copy.extractable);
}

main();
