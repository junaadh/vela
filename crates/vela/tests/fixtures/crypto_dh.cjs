'use strict';
// Diffie-Hellman objects, DH keys and their errors. Only what does not depend on chance is printed.
const crypto = require('crypto');

function outcome(fn) {
  try {
    return String(fn());
  } catch (error) {
    return `${error.name} ${error.code} ${error.message}`;
  }
}

const modp14 = crypto.getDiffieHellman('MODP14');
const prime = modp14.getPrime();
const P = BigInt(`0x${prime.toString('hex')}`);
const bytes = (n) => Buffer.from(n.toString(16).padStart(n.toString(16).length + n.toString(16).length % 2, '0'), 'hex');

for (const name of ['modp1', 'modp2', 'modp5', 'modp14', 'modp15', 'modp16', 'modp17', 'modp18']) {
  const group = crypto.createDiffieHellmanGroup(name);
  const key = group.getPrime('hex');
  console.log(name, group.getGenerator('hex'), group.verifyError, key.length, key.slice(-40),
    crypto.createHash('sha256').update(key).digest('hex').slice(0, 16));
}
for (const name of ['modp1', 'modp5', 'modp14']) {
  const [a, b] = [crypto.getDiffieHellman(name), crypto.getDiffieHellman(name)];
  a.generateKeys();
  b.generateKeys();
  console.log(a.getPrivateKey().length, a.computeSecret(b.getPublicKey()).equals(b.computeSecret(a.getPublicKey())));
}

// Fixed private keys.
const a = crypto.createDiffieHellman(prime);
const b = crypto.createDiffieHellman(prime.toString('base64'), 'base64');
a.setPrivateKey(Buffer.from('00000102030405060708090a0b0c0d0e0f', 'hex'));
b.setPrivateKey('112233445566778899aabbccddeeff', 'hex');
console.log(a.getPrivateKey('hex'), outcome(() => a.getPublicKey()));
console.log(a.generateKeys('hex').slice(0, 48), b.generateKeys('base64').slice(0, 48));
console.log(a.getPrivateKey('hex'), a.computeSecret(b.getPublicKey()).toString('hex').slice(0, 48));
console.log(b.computeSecret(a.getPublicKey(), null, 'base64').slice(0, 48));
a.setPublicKey('0102', 'hex');
console.log(a.getPublicKey('hex'), a.generateKeys('hex').length);
a.setPrivateKey(Buffer.from([3]));
const short = a.computeSecret(Buffer.from([4]));
console.log(short.length, short.toString('hex').slice(-8), a.verifyError, Object.keys(a));

const odd = bytes(P - 2n);
const vectors = [
  [23n, 2n], [2n, 2n], [4n, 2n], [100n, 2n], [7n, 6n], [7n, 7n], [23n, 100n], [P, P - 1n], [P, P - 2n], [P, 5n],
  [BigInt(`0x${'d2d6d13e1c1e0bbb63c742199dee010411f089ac74f0f7213348388280700fd60ef9c1e7b096a4257dcbce61c544a5d1' +
    'd23db4c49c63ce302f63be5cf5804327'}`), 2n],
];
console.log(vectors.map(([p, g]) => crypto.createDiffieHellman(bytes(p), bytes(g)).verifyError).join(' '),
  odd.length, crypto.createDiffieHellman(Buffer.alloc(0), 2).verifyError,
  crypto.createDiffieHellman('abcdef', 'hex', 0).verifyError);

for (const generator of [2, 5]) {
  const made = crypto.createDiffieHellman(512, generator);
  console.log(made.getPrime().length, made.getGenerator('hex'), made.verifyError, made.generateKeys().length <= 64,
    made.getPrivateKey().length);
}

console.log(outcome(() => crypto.createDiffieHellman(512, 1)));
console.log(outcome(() => crypto.createDiffieHellman(1)));
console.log(outcome(() => crypto.createDiffieHellman(512, '5')));
console.log(outcome(() => crypto.createDiffieHellman(prime, prime)));
console.log(outcome(() => crypto.createDiffieHellman(prime, Buffer.from([1]))));
console.log(outcome(() => crypto.createDiffieHellman({})));
console.log(outcome(() => crypto.getDiffieHellman('modp3')));
console.log(outcome(() => crypto.getDiffieHellman()));
const fresh = crypto.createDiffieHellman(prime);
console.log(outcome(() => fresh.getPublicKey()));
console.log(outcome(() => fresh.getPrivateKey()));
console.log(outcome(() => fresh.computeSecret(Buffer.from([1]))));
console.log(outcome(() => fresh.computeSecret(prime)));
console.log(outcome(() => fresh.computeSecret(Buffer.from([2]))));
console.log(outcome(() => fresh.computeSecret(3)));
console.log(outcome(() => crypto.createDiffieHellman(bytes(23n)).generateKeys()));
console.log(Object.getOwnPropertyNames(crypto.DiffieHellman.prototype).join(),
  Object.getOwnPropertyNames(crypto.DiffieHellmanGroup.prototype).join());

// DH key objects.
const hex = (key) => key.export({ type: key.type === 'public' ? 'spki' : 'pkcs8', format: 'der' }).toString('hex');
for (const options of [{ group: 'modp14' }, { prime }, { prime, generator: 5 }, { primeLength: 512 }]) {
  const { publicKey, privateKey } = crypto.generateKeyPairSync('dh', options);
  const pem = privateKey.export({ type: 'pkcs8', format: 'pem' });
  const read = crypto.createPrivateKey(pem);
  console.log(privateKey.asymmetricKeyType, publicKey.asymmetricKeyType, privateKey.asymmetricKeyDetails,
    read.equals(privateKey), crypto.createPublicKey(read).equals(publicKey), hex(publicKey).replace(/^.*?(?=06092a864886f70d010301)/, '').slice(0, 24),
    outcome(() => publicKey.export({ format: 'jwk' })));
}
const alice = crypto.generateKeyPairSync('dh', { group: 'modp5' });
const bob = crypto.generateKeyPairSync('dh', { prime: crypto.getDiffieHellman('modp5').getPrime() });
const secret = crypto.diffieHellman({ privateKey: alice.privateKey, publicKey: bob.publicKey });
console.log(secret.length,
  secret.equals(crypto.diffieHellman({ privateKey: bob.privateKey, publicKey: alice.publicKey })));
const other = crypto.generateKeyPairSync('dh', { group: 'modp14' });
try {
  crypto.diffieHellman({ privateKey: alice.privateKey, publicKey: other.publicKey });
} catch (error) {
  console.log(error.name, error.code);
}

console.log(outcome(() => crypto.generateKeyPairSync('dh', {})));
console.log(outcome(() => crypto.generateKeyPairSync('dh', { group: 'modp0' })));
console.log(outcome(() => crypto.generateKeyPairSync('dh', { group: 'modp5', prime })));
console.log(outcome(() => crypto.generateKeyPairSync('dh', { primeLength: -1 })));
console.log(outcome(() => crypto.generateKeyPairSync('dh', { primeLength: 2 })));
console.log(outcome(() => crypto.generateKeyPairSync('dh', { primeLength: 512, generator: 1 })));
console.log(outcome(() => crypto.createDiffieHellman(511)));
crypto.generateKeyPair('dh', { group: 'modp1' }, (error, publicKey) => console.log(error, publicKey.asymmetricKeyType));
