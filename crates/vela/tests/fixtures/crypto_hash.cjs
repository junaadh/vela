const crypto = require('crypto');

const show = (label, f) => {
  try {
    const value = f();
    console.log(label, Buffer.isBuffer(value) ? value.toString('hex') : value);
  } catch (error) {
    console.log(label, error.name, error.code ?? '', error.message);
  }
};

show('update', () => crypto.createHash('sha256').update('abc').digest('hex'));
show('hex input', () => crypto.createHash('sha1').update('616263', 'hex').digest('base64'));
show('unknown encoding', () => crypto.createHash('sha1').digest('nope').length);
show('changed after update', () => {
  const data = Buffer.from('abc');
  const hash = crypto.createHash('sha1').update(data);
  data.fill(0);
  return hash.digest('hex');
});
show('copy', () => crypto.createHash('sha1').update('a').copy().update('bc').digest('hex'));
show('copy of shake', () => crypto.createHash('shake128', { outputLength: 5 }).copy().digest('hex'));
show('shake length', () => crypto.createHash('shake256', { outputLength: 5 }).digest('hex'));
show('not xof', () => crypto.createHash('sha224', { outputLength: 32 }));
show('one-shot not xof', () => crypto.hash('sha224', '', { outputLength: 0 }));
show('unknown', () => crypto.createHash('nope'));
show('one-shot unknown', () => crypto.hash('nope', ''));
show('one-shot encoding', () => crypto.hash('sha1', 'x', 'nope'));
show('one-shot buffer', () => crypto.hash('sha1', 'x', 'BUFFER'));
show('one-shot options', () => crypto.hash('sha1', 'x', null));
show('one-shot input', () => crypto.hash('sha1', 1));
show('bad data', () => crypto.createHash('sha1').update(1));
show('odd hex', () => crypto.createHash('sha1').update('a', 'hex'));
show('digested', () => {
  const hash = crypto.createHash('sha1');
  hash.digest();
  return hash.update('a');
});

show('hmac', () => crypto.createHmac('sha256', 'key').update('abc').digest('hex'));
show('hmac key object', () => crypto.createHmac('sha1', crypto.createSecretKey(Buffer.from('k'))).digest('hex'));
show('hmac key encoding', () => crypto.createHmac('sha1', '6b', { encoding: 'hex' }).digest('hex'));
show('hmac twice', () => {
  const hmac = crypto.createHmac('sha1', 'k');
  hmac.digest();
  return hmac.digest('hex').length;
});
show('hmac unknown', () => crypto.createHmac('nope', 'k'));
show('hmac key', () => crypto.createHmac('sha1', null));
show('hmac name', () => crypto.createHmac(null, 'k'));
show('cipher key', () => crypto.createCipheriv('aes-128-cbc', 1, Buffer.alloc(16)));

// The message in pieces, in the encodings and across a block boundary.
show('pieces', () => {
  const hash = crypto.createHash('sha256');
  const lone = String.fromCharCode(0xd800) + 'x';
  for (const [data, encoding] of [['a'.repeat(63)], ['bé€', 'utf8'], ['é', 'latin1'], ['€', 'binary'],
    ['ab', 'utf16le'], ['YWI=', 'base64'], ['ff00', 'hex'], [lone], [new Uint16Array([1, 2])]]) {
    hash.update(data, encoding);
  }
  return hash.digest('hex');
});
for (const algorithm of ['md5', 'sha1', 'sha224', 'sha384', 'sha512', 'sha512-224', 'sha512-256', 'sha3-256', 'blake2b512']) {
  show(algorithm, () => crypto.createHash(algorithm).update('x'.repeat(100)).update('y'.repeat(100)).digest('base64'));
  show(`hmac ${algorithm}`, () => crypto.createHmac(algorithm, 'k'.repeat(200)).update('abc').update('def').digest('base64'));
}
const rsa = crypto.generateKeyPairSync('rsa', { modulusLength: 2048 });
const ec = crypto.generateKeyPairSync('ec', { namedCurve: 'P-256' });
for (const [name, keys] of [['rsa', rsa], ['ec', ec]]) {
  show(`${name} in pieces`, () => {
    const sign = crypto.createSign('sha256').update('abc').update('6465', 'hex');
    const signature = sign.sign(keys.privateKey);
    return [
      crypto.verify('sha256', Buffer.from('abcde'), keys.publicKey, signature),
      crypto.createVerify('RSA-SHA256').update('ab').update('cde').verify(keys.publicKey, signature),
      crypto.createVerify('sha256').update('abcd').verify(keys.publicKey, signature),
    ].join();
  });
}
show('pss in pieces', () => {
  const pss = { padding: crypto.constants.RSA_PKCS1_PSS_PADDING };
  const signature = crypto.createSign('sha384').update('abc').sign({ key: rsa.privateKey, ...pss });
  return crypto.verify('sha384', Buffer.from('abc'), { key: rsa.publicKey, ...pss }, signature);
});
// Contexts that are never digested are freed with their objects.
for (let i = 0; i < 1000; i++) crypto.createHash('sha256').update('x');

// A hash stays usable after it has been a stream; an HMAC does not.
const hash = crypto.createHash('sha1');
hash.on('data', () => show('hash after flush', () => hash.digest('hex')));
hash.end('abc');
const hmac = crypto.createHmac('sha1', 'k');
hmac.on('data', () => show('hmac after flush', () => hmac.digest('hex').length));
hmac.end('abc');
