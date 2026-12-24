// Every algorithm of crypto.subtle: its key formats, operations and refusals.
// The keys are throwaway ones made for this test.
'use strict';
const s = globalThis.crypto.subtle;
const KEYS = {"P-256":{"x":"HwsGCgJUmvrXcNSwqaFgE6Ag6LJHPOSLp9SUZ9xhCPk","y":"-zzur-J9HDaEYgCYfPxj2aRyijWUq_ZIjmQjUh9cjcg","d":"dmP9Ja7DzHXCTKMb6Bqddr7GN9ehl6bSGfQnR2ZNuxg"},"P-256b":{"x":"LU-kRvWPuau57M_c7MN56MoO3J11F5hc2nvKWLUbYDI","y":"i2OSQWNlaV_JIjoLTwRRmM7CP3Ii5dNl99caRZcb5F4","d":"ixm_ElzVvJBEagaEiGxxAN4wUIhAiuYTbEnUHYCceX4"},"P-384":{"x":"fHjnBT4mJCn29eNeopnM5X1-vQt8CEFIfcG7bnYPwOZZC8n7XcOyuMHy1-xWYewK","y":"UPxhzXMxVqZH9zEqATnSBnGMjZreBtfEwcxEY7N27UwUUylbiPgCDg_QvoTuCc-8","d":"VC_kLZ0Ev8mXTOCDCtf7VJxOrng-iDIY0IpbhgJ9_GdcbFB7AE4tuguhBCkonvCv"},"P-384b":{"x":"VnFFbxkLKn4_BJewzdV5_MDw3KERC4yPxoKZ75SSrGBkhiyRbrsOSIaf3TKA7hGc","y":"AZWeBdmG8bfIz0fjlxDG1UaHUnKLBqBQlDhCxWu2iJI38JaGDQSOuiS3pb5CJL_i","d":"lnFYTaAKnMJmHM0eEtV5kT1WuGMSf5Nbcm1TJtSmnf2FnlmpD2wKA__SKcjA6_xR"},"P-521":{"x":"AbYbM82IWmWwDPGMZ8yUD0ukDZPNx_RJbI6FybVBZpTglm0aQOs3O8-NNXlnAWo-9jk4SMGl6BH_v0fzQ7cMMhHO","y":"AQGJxp5D6B-epwZ1ghvvkk0E6cdg9jpdSletgjlPJNUULlGTbO6Mru5-yqp1YQYV11wGbRr1Q5ApBBpnNBaUfoP6","d":"AMRNHpA1nfFongF7SSUVWGIeaHI-wzaxYgVw-fPI-IC6Zz-tvLpLPGQVHPtOkYYsi-huzhs1OSy0wX97zOGQHSS4"},"P-521b":{"x":"AX9ikUW95AOrS1qiSs9YaLLG81ajlIFH3VIneHSYbMQ0E2kMgs_6SsuIa9QJ5E-OjMWGvgeBpi_-3D-7XlcpXBCX","y":"AMU7qM3zZsWuHxMWYdSi8uBa56EENBKTLN_qxVLWdNHzyrV1NNj_9Sog6gkMUzmrUo1jiOXxqgsLhR1CQqVcMCDv","d":"Aaisfxycu8xqSyl2kj7t1-2e4uGQSaCk3gWbG7pLitEYTkpj2Z6ddY6_A-eMRmWVFc2O759AuEp-7C0du2YUITby"},"Ed25519":{"x":"-ViCL8d-HuzwNfTHP93mS2PPkE09kN6UuiLgyYtY5sc","d":"QEhfE2cKvWPwNExP9m6eRIUv-6SzTx14DVINnN8x4gM"},"Ed25519b":{"x":"zm1K8-NEgKr_F0KY4c0KRVqrFKcQfGylxh2Swv8E6h4","d":"w5VPU5J6perAFaeR3cxKzvCX83vdWbr61o431FprISw"},"X25519":{"x":"XWQ-NNXUbTX1d6ab5QBlbsNcj3IJ0moQqDMQkzDOahY","d":"GLK5_ie9VNSNy0rIlISLv-Q-LE5rOy-Z35lt2e0Trnc"},"X25519b":{"x":"nh9kisxgLgTYrlvk1kqcc_umxGeH_l5FOrJLkqpiCH0","d":"2Kb3UQ6gII1ebC0xp31_-0ualG5gGGW5DY63HOyJGVo"}};
const hex = (b) => Buffer.from(b).toString('hex');
const short = (b) => `${b.byteLength}:${hex(b).slice(0, 64)}`;
const bytes = (n, from = 0) => new Uint8Array(n).map((_, i) => (i * 7 + from) & 255);
const data = bytes(100, 3);
const say = (label, value) => console.log(label, value);
async function run(label, work) {
  try {
    say(label, await work());
  } catch (e) {
    say(label, `${e.name}|${e.message}|${e.code ?? ''}`);
  }
}
const describe = (k) => JSON.stringify([k.type, k.extractable, k.algorithm, k.usages], (n, v) => (v instanceof Uint8Array ? hex(v) : v));
async function exports(label, key) {
  for (const format of ['raw', 'raw-public', 'raw-secret', 'raw-seed', 'raw-private', 'pkcs8', 'spki', 'jwk']) {
    await run(`${label} export ${format}`, async () => {
      const out = await s.exportKey(format, key);
      return format === 'jwk' ? JSON.stringify(out) : hex(out);
    });
  }
}

(async () => {
  for (const name of ['SHA-1', 'sha-256', 'SHA-384', 'SHA-512', 'SHA3-256', 'SHA3-384', 'SHA3-512']) {
    await run(`digest ${name}`, async () => hex(await s.digest(name, data)));
  }
  for (const name of ['cSHAKE128', 'cSHAKE256', 'TurboSHAKE128', 'TurboSHAKE256', 'KT128', 'KT256']) {
    for (const length of [0, 1, 200, 9000, 30000]) {
      await run(`digest ${name} ${length}`, async () => short(await s.digest({ name, outputLength: 512 }, bytes(length))));
    }
    await run(`digest ${name} long`, async () => short(await s.digest({ name, outputLength: 4096, customization: bytes(20) }, data)));
    await run(`digest ${name} none`, async () => s.digest(name, data));
  }
  await run('cshake kmac name', async () => hex(await s.digest({ name: 'cSHAKE128', outputLength: 128, functionName: Buffer.from('KMAC') }, data)));
  await run('cshake bad name', async () => s.digest({ name: 'cSHAKE128', outputLength: 128, functionName: Buffer.from('x') }, data));
  await run('turbo domain', async () => hex(await s.digest({ name: 'TurboSHAKE128', outputLength: 128, domainSeparation: 7 }, data)));
  await run('turbo bad domain', async () => s.digest({ name: 'TurboSHAKE128', outputLength: 128, domainSeparation: 128 }, data));

  // ECDSA with every hash, and ECDH.
  for (const curve of ['P-256', 'P-384', 'P-521']) {
    const jwk = { kty: 'EC', crv: curve, ...KEYS[curve] };
    const { d, ...pub } = jwk;
    const priv = await s.importKey('jwk', jwk, { name: 'ECDSA', namedCurve: curve }, true, ['sign']);
    const pubKey = await s.importKey('jwk', pub, { name: 'ECDSA', namedCurve: curve }, true, ['verify']);
    say(curve, describe(priv) + describe(pubKey));
    await exports(curve, priv);
    await exports(curve, pubKey);
    for (const [format, key, usage] of [['pkcs8', priv, 'sign'], ['spki', pubKey, 'verify'], ['raw', pubKey, 'verify'], ['raw-public', pubKey, 'verify']]) {
      await run(`${curve} reimport ${format}`, async () => {
        const out = await s.exportKey(format, key);
        const again = await s.importKey(format, out, { name: 'ECDSA', namedCurve: curve }, true, [usage]);
        return describe(again) + hex(await s.exportKey(format, again)).slice(-40);
      });
    }
    for (const hash of ['SHA-1', 'SHA-256', 'SHA-384', 'SHA-512', 'SHA3-256', 'SHA3-512']) {
      await run(`${curve} sign ${hash}`, async () => {
        const sig = await s.sign({ name: 'ECDSA', hash }, priv, data);
        return [sig.byteLength, await s.verify({ name: 'ECDSA', hash }, pubKey, sig, data),
          await s.verify({ name: 'ECDSA', hash }, pubKey, sig, bytes(3)),
          await s.verify({ name: 'ECDSA', hash }, pubKey, bytes(sig.byteLength), data),
          await s.verify({ name: 'ECDSA', hash }, pubKey, bytes(7), data)].join();
      });
    }
    const a = await s.importKey('jwk', jwk, { name: 'ECDH', namedCurve: curve }, true, ['deriveBits', 'deriveKey']);
    const { d: _, ...theirs } = { kty: 'EC', crv: curve, ...KEYS[curve + 'b'] };
    const b = await s.importKey('jwk', theirs, { name: 'ECDH', namedCurve: curve }, true, []);
    for (const length of [null, 0, 128, 129, 256, 528, 529, 1000]) {
      await run(`${curve} derive ${length}`, async () => hex(await s.deriveBits({ name: 'ECDH', public: b }, a, length)));
    }
    await run(`${curve} deriveKey`, async () => {
      const k = await s.deriveKey({ name: 'ECDH', public: b }, a, { name: 'AES-GCM', length: 256 }, true, ['encrypt']);
      return describe(k) + hex(await s.exportKey('raw', k));
    });
    await run(`${curve} compressed`, async () => {
      const point = Buffer.from(await s.exportKey('raw', pubKey));
      const size = (point.length - 1) / 2;
      const small = Buffer.concat([Buffer.from([2 + (point[point.length - 1] & 1)]), point.subarray(1, 1 + size)]);
      return hex(await s.exportKey('raw', await s.importKey('raw', small, { name: 'ECDSA', namedCurve: curve }, true, ['verify'])));
    });
    await run(`${curve} off the curve`, () => s.importKey('raw', Buffer.alloc((curve === 'P-521' ? 66 : curve === 'P-384' ? 48 : 32) * 2 + 1, 4), { name: 'ECDSA', namedCurve: curve }, true, ['verify']));
    await run(`${curve} wrong d`, () => s.importKey('jwk', { ...jwk, d: KEYS[curve + 'b'].d }, { name: 'ECDSA', namedCurve: curve }, true, ['sign']));
  }
  await run('curve mismatch', async () => {
    const spki = await s.exportKey('spki', await s.importKey('jwk', { kty: 'EC', crv: 'P-256', x: KEYS['P-256'].x, y: KEYS['P-256'].y }, { name: 'ECDSA', namedCurve: 'P-256' }, true, ['verify']));
    return s.importKey('spki', spki, { name: 'ECDSA', namedCurve: 'P-384' }, true, ['verify']);
  });
  await run('bad curve', () => s.generateKey({ name: 'ECDSA', namedCurve: 'K-256' }, true, ['sign']));
  await run('bad spki', () => s.importKey('spki', bytes(40), { name: 'ECDSA', namedCurve: 'P-256' }, true, ['verify']));

  // Ed25519 and X25519.
  for (const [name, use] of [['Ed25519', ['sign']], ['X25519', ['deriveBits']]]) {
    const jwk = { kty: 'OKP', crv: name, ...KEYS[name] };
    const { d, ...pub } = jwk;
    const priv = await s.importKey('jwk', jwk, name, true, use);
    const pubKey = await s.importKey('jwk', pub, name, true, name === 'Ed25519' ? ['verify'] : []);
    say(name, describe(priv) + describe(pubKey));
    await exports(name, priv);
    await exports(name, pubKey);
    for (const [format, key] of [['pkcs8', priv], ['spki', pubKey], ['raw', pubKey]]) {
      await run(`${name} reimport ${format}`, async () => describe(await s.importKey(format, await s.exportKey(format, key), name, true, format === 'pkcs8' ? use : name === 'Ed25519' ? ['verify'] : [])));
    }
    await run(`${name} short raw`, () => s.importKey('raw', bytes(31), name, true, []));
    if (name === 'Ed25519') {
      await run('ed sign', async () => {
        const sig = await s.sign(name, priv, data);
        return [hex(sig), await s.verify(name, pubKey, sig, data), await s.verify(name, pubKey, bytes(64), data)].join();
      });
    } else {
      const { d: _, ...theirs } = { kty: 'OKP', crv: name, ...KEYS[name + 'b'] };
      const b = await s.importKey('jwk', theirs, name, true, []);
      for (const length of [null, 128, 130, 256, 257]) {
        await run(`x25519 derive ${length}`, async () => hex(await s.deriveBits({ name, public: b }, priv, length)));
      }
    }
  }

  // AES and ChaCha20-Poly1305.
  for (const name of ['AES-CBC', 'AES-CTR', 'AES-GCM', 'AES-OCB', 'ChaCha20-Poly1305']) {
    for (const size of name === 'ChaCha20-Poly1305' ? [32] : [16, 24, 32]) {
      const format = name === 'AES-OCB' || name === 'ChaCha20-Poly1305' ? 'raw-secret' : 'raw';
      const key = await s.importKey(format, bytes(size, 9), name, true, ['encrypt', 'decrypt', 'wrapKey', 'unwrapKey']);
      say(`${name} ${size}`, describe(key));
      if (size === 16 || size === 32) await exports(`${name} ${size}`, key);
      const params = name === 'AES-CBC' ? { name, iv: bytes(16) }
        : name === 'AES-CTR' ? { name, counter: bytes(16), length: 64 }
          : { name, iv: bytes(12), additionalData: bytes(21) };
      for (const length of [0, 1, 16, 33, 100]) {
        await run(`${name} ${size} crypt ${length}`, async () => {
          const sealed = await s.encrypt(params, key, bytes(length));
          return `${hex(sealed)} ${hex(await s.decrypt(params, key, sealed)) === hex(bytes(length))}`;
        });
      }
      await run(`${name} ${size} wrap`, async () => {
        const wrapped = await s.wrapKey('jwk', key, key, params);
        const back = await s.unwrapKey('jwk', wrapped, key, params, name, true, ['encrypt']);
        return describe(back);
      });
      await run(`${name} ${size} bad`, () => s.decrypt(params, key, bytes(32)));
    }
  }
  const ctr = await s.importKey('raw', bytes(16), 'AES-CTR', false, ['encrypt']);
  const edge = new Uint8Array(16).fill(255);
  for (const length of [1, 4, 8, 64, 128]) {
    await run(`ctr wrap ${length}`, async () => hex(await s.encrypt({ name: 'AES-CTR', counter: edge, length }, ctr, bytes(48))));
  }
  for (const tagLength of [32, 64, 96, 128, 40]) {
    for (const name of ['AES-GCM', 'AES-OCB']) {
      await run(`${name} tag ${tagLength}`, async () => {
        const key = await s.importKey('raw-secret', bytes(16), name, false, ['encrypt']);
        return hex(await s.encrypt({ name, iv: bytes(12), tagLength }, key, data.subarray(0, 40)));
      });
    }
  }
  const kw = await s.importKey('raw', bytes(32), 'AES-KW', true, ['wrapKey', 'unwrapKey']);
  await exports('AES-KW', kw);
  for (const format of ['raw', 'jwk']) {
    await run(`kw ${format}`, async () => {
      const wrapped = await s.wrapKey(format, kw, kw, 'AES-KW');
      return `${hex(wrapped)} ${describe(await s.unwrapKey(format, wrapped, kw, 'AES-KW', 'AES-KW', true, ['wrapKey']))}`;
    });
  }
  await run('kw bad', () => s.unwrapKey('raw', bytes(40), kw, 'AES-KW', 'AES-KW', true, ['wrapKey']));

  // HMAC and KMAC.
  for (const hash of ['SHA-1', 'SHA-256', 'SHA-384', 'SHA-512', 'SHA3-256', 'SHA3-512']) {
    await run(`hmac ${hash}`, async () => {
      const key = await s.importKey('raw', bytes(40), { name: 'HMAC', hash }, true, ['sign', 'verify']);
      const mac = await s.sign('HMAC', key, data);
      return `${describe(key)} ${hex(mac)} ${await s.verify('HMAC', key, mac, data)} ${JSON.stringify(await s.exportKey('jwk', key))}`;
    });
    await run(`hmac ${hash} generate`, async () => describe(await s.generateKey({ name: 'HMAC', hash }, true, ['sign'])));
    await run(`hmac ${hash} 13 bits`, async () => {
      const key = await s.importKey('raw', bytes(2, 255), { name: 'HMAC', hash, length: 13 }, true, ['sign']);
      return describe(key) + hex(await s.exportKey('raw', key));
    });
  }
  for (const name of ['KMAC128', 'KMAC256']) {
    const key = await s.importKey('raw-secret', bytes(32), name, true, ['sign', 'verify']);
    say(name, describe(key));
    await exports(name, key);
    for (const outputLength of [0, 128, 256, 1024]) {
      await run(`${name} ${outputLength}`, async () => {
        const params = { name, outputLength, customization: bytes(outputLength % 7) };
        const mac = await s.sign(params, key, data);
        return `${hex(mac)} ${await s.verify(params, key, mac, data)}`;
      });
    }
    await run(`${name} generate`, async () => describe(await s.generateKey(name, true, ['sign'])));
    await run(`${name} short`, () => s.importKey('raw-secret', bytes(3), name, true, ['sign']));
    await run(`${name} raw`, () => s.importKey('raw', bytes(32), name, true, ['sign']));
  }

  // Derivation.
  const derivations = [
    ['HKDF', (hash) => ({ name: 'HKDF', hash, salt: bytes(8), info: bytes(5) })],
    ['PBKDF2', (hash) => ({ name: 'PBKDF2', hash, salt: bytes(8), iterations: 3 })],
  ];
  for (const [name, params] of derivations) {
    const base = await s.importKey('raw', bytes(20), name, false, ['deriveBits', 'deriveKey']);
    for (const hash of ['SHA-1', 'SHA-256', 'SHA-512', 'SHA3-256']) {
      await run(`${name} ${hash}`, async () => hex(await s.deriveBits(params(hash), base, 256)));
    }
    for (const length of [null, 0, 7, 8]) {
      await run(`${name} length ${length}`, async () => hex(await s.deriveBits(params('SHA-256'), base, length)));
    }
    await run(`${name} deriveKey hmac`, async () => describe(await s.deriveKey(params('SHA-256'), base, { name: 'HMAC', hash: 'SHA-384' }, true, ['sign'])));
    await run(`${name} deriveKey hkdf`, async () => s.deriveKey(params('SHA-256'), base, 'HKDF', false, ['deriveBits']));
    await exports(name, base);
  }
  for (const name of ['Argon2d', 'Argon2i', 'Argon2id']) {
    const base = await s.importKey('raw-secret', bytes(20), name, false, ['deriveBits']);
    const params = { name, nonce: bytes(16), parallelism: 2, memory: 32, passes: 2 };
    await run(name, async () => hex(await s.deriveBits(params, base, 256)));
    await run(`${name} keyed`, async () => hex(await s.deriveBits({ ...params, secretValue: bytes(8), associatedData: bytes(12) }, base, 512)));
    await run(`${name} small memory`, () => s.deriveBits({ ...params, memory: 8 }, base, 256));
    await run(`${name} short`, () => s.deriveBits(params, base, 24));
    await run(`${name} raw`, () => s.importKey('raw', bytes(20), name, false, ['deriveBits']));
  }

  // RSA.
  for (const [name, uses] of [['RSA-OAEP', ['encrypt', 'decrypt']], ['RSA-PSS', ['sign', 'verify']], ['RSASSA-PKCS1-v1_5', ['sign', 'verify']]]) {
    for (const hash of ['SHA-1', 'SHA-256', 'SHA-384', 'SHA-512']) {
      await run(`${name} ${hash}`, async () => {
        const pair = await s.generateKey({ name, modulusLength: 2048, publicExponent: new Uint8Array([1, 0, 1]), hash }, true, uses);
        const jwk = await s.exportKey('jwk', pair.privateKey);
        const pub = await s.exportKey('jwk', pair.publicKey);
        const again = await s.importKey('jwk', jwk, { name, hash }, true, [uses[name === 'RSA-OAEP' ? 1 : 0]]);
        await s.importKey('pkcs8', await s.exportKey('pkcs8', again), { name, hash }, true, [uses[name === 'RSA-OAEP' ? 1 : 0]]);
        await s.importKey('spki', await s.exportKey('spki', pair.publicKey), { name, hash }, true, [uses[name === 'RSA-OAEP' ? 0 : 1]]);
        let works;
        if (name === 'RSA-OAEP') {
          const params = { name, label: Buffer.from('label') };
          works = hex(await s.decrypt(params, again, await s.encrypt(params, pair.publicKey, data.subarray(0, 40)))) === hex(data.subarray(0, 40));
        } else {
          const params = { name, saltLength: 16 };
          works = await s.verify(params, pair.publicKey, await s.sign(params, again, data), data);
        }
        return `${describe(pair.publicKey)} ${Object.keys(jwk)} ${jwk.alg} ${Object.keys(pub)} ${works}`;
      });
    }
  }

  // getPublicKey.
  for (const [alg, uses] of [[{ name: 'ECDSA', namedCurve: 'P-521' }, ['sign', 'verify']], [{ name: 'X25519' }, ['deriveBits']], [{ name: 'Ed25519' }, ['sign', 'verify']]]) {
    const pair = await s.generateKey(alg, false, uses);
    for (const usages of [[], ['verify'], ['sign']]) {
      await run(`public of ${alg.name} ${usages}`, async () => describe(await s.getPublicKey(pair.privateKey, usages)));
    }
    await run(`public of public ${alg.name}`, () => s.getPublicKey(pair.publicKey, []));
    await run(`unextractable ${alg.name}`, () => s.exportKey('pkcs8', pair.privateKey));
  }

  // supports().
  const algorithms = ['SHA-256', 'SHA3-256', 'cSHAKE128', { name: 'cSHAKE128', outputLength: 8 }, 'KT128', 'AES-GCM', { name: 'AES-GCM', length: 256 },
    { name: 'AES-GCM', iv: bytes(12) }, 'AES-KW', 'AES-OCB', 'ChaCha20-Poly1305', 'HMAC', { name: 'HMAC', hash: 'SHA-256' }, { name: 'HMAC', hash: 'SHA3-256' },
    'KMAC128', 'HKDF', { name: 'HKDF', hash: 'SHA-256', salt: bytes(1), info: bytes(1) }, 'PBKDF2', 'Argon2id', 'RSA-OAEP', { name: 'ECDSA', hash: 'SHA-256' },
    { name: 'ECDSA', namedCurve: 'P-521' }, 'ECDH', { name: 'ECDH', namedCurve: 'P-256' }, 'Ed25519', 'X25519', 'Ed448', 'X448', 'ML-KEM-768', 'ML-DSA-44', 'nothing'];
  const operations = ['encrypt', 'decrypt', 'sign', 'verify', 'digest', 'generateKey', 'deriveKey', 'deriveBits', 'importKey', 'exportKey', 'wrapKey', 'unwrapKey', 'getPublicKey', 'encapsulateKey', 'bogus'];
  const unsupported = new Set(['Ed448', 'X448', 'ML-KEM-768', 'ML-DSA-44']);
  for (const algorithm of algorithms) {
    if (unsupported.has(algorithm)) {
      say(`supports ${algorithm}`, 'here: nothing');
      continue;
    }
    say(`supports ${JSON.stringify(algorithm, (n, v) => (v instanceof Uint8Array ? v.length : v))}`, operations.filter((o) => SubtleCrypto.supports(o, algorithm)).join());
  }
  const ecdh = await s.generateKey({ name: 'ECDH', namedCurve: 'P-384' }, false, ['deriveBits']);
  for (const length of [null, 128, 384, 385]) say(`supports ecdh ${length}`, SubtleCrypto.supports('deriveBits', { name: 'ECDH', public: ecdh.publicKey }, length));
  say('supports derive hmac', SubtleCrypto.supports('deriveKey', { name: 'HKDF', hash: 'SHA-256', salt: bytes(1), info: bytes(1) }, { name: 'HMAC', hash: 'SHA-256' }));
  say('supports pbkdf2 aes', SubtleCrypto.supports('deriveKey', { name: 'PBKDF2', hash: 'SHA-256', salt: bytes(1), iterations: 1 }, { name: 'AES-CBC', length: 128 }));

  // The order of the checks, and how arguments are refused.
  const hmac = await s.generateKey({ name: 'HMAC', hash: 'SHA-256' }, false, ['sign']);
  const gcm = await s.generateKey({ name: 'AES-GCM', length: 128 }, false, ['encrypt']);
  const refusals = {
    'digest none': () => s.digest(),
    'digest data': () => s.digest('SHA-256', 'abc'),
    'digest name': () => s.digest({}, data),
    'digest unknown': () => s.digest('MD5', data),
    'encrypt key': () => s.encrypt({ name: 'AES-GCM', iv: bytes(12) }, {}, data),
    'encrypt mismatch': () => s.encrypt({ name: 'AES-CBC', iv: bytes(16) }, gcm, data),
    'encrypt iv': () => s.encrypt({ name: 'AES-GCM' }, gcm, data),
    'decrypt usage': () => s.decrypt({ name: 'AES-GCM', iv: bytes(12) }, gcm, data),
    'sign usage': () => s.verify('HMAC', hmac, data, data),
    'sign mismatch': () => s.sign('Ed25519', hmac, data),
    'export secret': () => s.exportKey('raw', hmac),
    'export format': () => s.exportKey('pem', hmac),
    'export key': () => s.exportKey('raw', null),
    'import format': () => s.importKey('pem', data, 'HKDF', false, []),
    'import usage name': () => s.importKey('raw', data, 'HKDF', false, ['x']),
    'import usages': () => s.importKey('raw', data, 'HKDF', false, 'x'),
    'import jwk bytes': () => s.importKey('jwk', data, 'HKDF', false, []),
    'import raw object': () => s.importKey('raw', {}, 'HKDF', false, []),
    'import algorithm first': () => s.importKey('jwk', data, 'nothing', false, []),
    'import empty usages': () => s.importKey('raw', data, 'HKDF', false, []),
    'import extractable': () => s.importKey('raw', data, 'PBKDF2', true, ['deriveBits']),
    'generate usages': () => s.generateKey({ name: 'AES-GCM', length: 100 }, true, ['sign']),
    'generate length': () => s.generateKey({ name: 'AES-GCM', length: 100 }, true, ['encrypt']),
    'generate none': () => s.generateKey({ name: 'AES-GCM', length: 128 }, true, []),
    'generate hmac 0': () => s.generateKey({ name: 'HMAC', hash: 'SHA-256', length: 0 }, true, ['sign']),
    'generate rsa': () => s.generateKey({ name: 'RSA-PSS', hash: 'SHA-256' }, true, ['sign']),
    'derive usage': () => s.deriveBits({ name: 'HKDF', hash: 'SHA-256', salt: data, info: data }, hmac, 8),
    'derive public': () => s.deriveBits({ name: 'ECDH' }, hmac, 8),
    'derive public type': () => s.deriveBits({ name: 'ECDH', public: ecdh.privateKey }, ecdh.privateKey, 8),
    'derive curves': async () => s.deriveBits({ name: 'ECDH', public: (await s.generateKey({ name: 'ECDH', namedCurve: 'P-256' }, false, ['deriveBits'])).publicKey }, ecdh.privateKey, 8),
    'wrap usage': () => s.wrapKey('raw', hmac, gcm, { name: 'AES-GCM', iv: bytes(12) }),
  };
  for (const [label, work] of Object.entries(refusals)) await run(label, work);
  say('names', [...Object.getOwnPropertyNames(SubtleCrypto.prototype)].join());
  say('lengths', Object.getOwnPropertyNames(SubtleCrypto.prototype).map((n) => (n === 'constructor' ? '' : SubtleCrypto.prototype[n]?.length)).join());
  say('supports length', SubtleCrypto.supports.length);
})();
