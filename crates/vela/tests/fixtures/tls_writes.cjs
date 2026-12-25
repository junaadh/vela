// What a TLS socket sends of strings in every encoding and of buffers, one at a time and corked,
// and what it says of them.
const crypto = require('crypto');
const tls = require('tls');
const { certs, keys } = require('./tls_chains.json');

const of = String.fromCodePoint;
const texts = [
  '', 'plain', 'caf' + of(0xe9) + of(0xff), 'snow ' + of(0x2603) + of(0x1f600), 'lone ' + of(0xd800) + ' end',
  'x'.repeat(40000), of(0xe9).repeat(20000),
];
const encodings = ['utf8', 'utf-8', 'latin1', 'binary', 'ascii', 'ucs2', 'utf16le', 'hex', 'base64', 'base64url'];

async function send(write) {
  const { promise, resolve, reject } = Promise.withResolvers();
  const hash = crypto.createHash('sha256');
  let length = 0;
  const server = tls.createServer({ key: keys.leaf, cert: certs.leaf + certs.int }, (socket) => {
    socket.on('data', (data) => { hash.update(data); length += data.length; });
    socket.on('end', () => { socket.end(); server.close(); });
  }).listen(0, () => {
    const socket = tls.connect({ port: server.address().port, ca: certs.root, checkServerIdentity() {} }, () => {
      write(socket);
      socket.end();
    });
    socket.on('error', reject).on('close', () => resolve([length, hash.digest('hex').slice(0, 16), socket.bytesWritten]));
    socket.resume();
  });
  return promise;
}

(async () => {
  for (const encoding of encodings) {
    console.log(encoding, ...await send((socket) => { for (const text of texts) socket.write(text, encoding); }));
    console.log(encoding, 'corked', ...await send((socket) => {
      socket.cork();
      for (const text of texts) socket.write(text, encoding);
      socket.write(Buffer.from([0, 1, 255]));
      socket.uncork();
    }));
  }
  console.log('buffers', ...await send((socket) => {
    socket.cork();
    for (const text of texts) socket.write(Buffer.from(text));
    socket.write(new Uint8Array([1, 2, 3]).subarray(1));
    socket.uncork();
  }));
  // The buffer is the program's again once the callback ran.
  console.log('reused', ...await send((socket) => {
    const data = Buffer.alloc(70000, 'a');
    socket.write(data, () => data.fill('b'));
  }));
  const order = [];
  await send((socket) => {
    for (const name of ['first', 'second', 'third']) socket.write(name, () => order.push(name));
    order.push('written');
  });
  console.log(order.join());
})();
