'use strict';
// `internal/crypto/webidl`, which Node's own tests require: run with --expose-internals.
const { converters, requiredArguments, validators } = require('internal/crypto/webidl');

const opts = { prefix: 'p', context: 'c' };
function outcome(fn) {
  try {
    return fn();
  } catch (error) {
    return `${error.name} ${error.code ?? ''} ${error.message}`;
  }
}

console.log(outcome(() => requiredArguments(0, 2, opts)));
console.log(outcome(() => converters['unsigned long'](2 ** 32 + 1)));
console.log(outcome(() => converters.Algorithm({}, opts)));
console.log(outcome(() => converters.KeyFormat('foo', opts)));
console.log(outcome(() => converters.KeyUsage('sign', opts)));
console.log(outcome(() => converters.CryptoKey({}, opts)));
const rsa = { name: 'RSA-PSS', modulusLength: 2048, publicExponent: new Uint8Array([1, 0, 1]) };
console.log(outcome(() => Object.keys(converters.RsaKeyGenParams({ ...rsa, hash: 'x' }, opts))));
console.log(outcome(() => converters.RsaHashedKeyGenParams(rsa, opts)));
console.log(outcome(() => converters.AeadParams({ name: 'AES-GCM', iv: new Uint8Array(1), tagLength: -1 }, opts)));
console.log(outcome(() => Object.keys(converters.ContextParams({ name: 'Ed25519', context: new Uint8Array(1) }, opts))));
const resizable = new ArrayBuffer(8, { maxByteLength: 16 });
console.log(outcome(() => converters.BufferSource(resizable) === resizable));
console.log(outcome(() => converters.BufferSource(resizable, { ...opts, allowResizable: false })));
const argon2 = { name: 'Argon2id', nonce: new Uint8Array(8), parallelism: 1, memory: 8, passes: 0 };
console.log(outcome(() => validators.Argon2Params(converters.Argon2Params(argon2, opts))));
