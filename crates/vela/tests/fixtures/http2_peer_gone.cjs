// A session whose peer is gone closes: what it writes fails at once, and it does not wait for that.
'use strict';
const http2 = require('http2');
const net = require('net');
const tls = require('tls');
const { once } = require('events');
const { certs, keys } = require('./tls_chains.json');

async function run(secure) {
  const server = secure ? http2.createSecureServer({ key: keys.leaf, cert: certs.leaf + certs.int }) : http2.createServer();
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  const raw = net.connect(server.address().port, '127.0.0.1');
  const createConnection = () => secure ? tls.connect({ socket: raw, ca: certs.root, checkServerIdentity() {}, ALPNProtocols: ['h2'] }) : raw;
  const client = http2.connect('http://leaf.example', { createConnection });
  client.on('error', () => {});
  const session = await new Promise((resolve) => server.on('session', (session) => {
    session.on('error', () => {});
    // After what the two tell each other first.
    session.on('remoteSettings', () => setImmediate(resolve, session));
  }));
  raw.resetAndDestroy();
  Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 50);
  const ended = new Promise((resolve) => session.on('close', resolve));
  server.close();
  await ended;
  console.log(secure ? 'tls' : 'plain', 'session closed', session.destroyed);
  if (server.listening) await once(server, 'close');
  console.log('server closed');
}

(async () => {
  await run(false);
  // Which of the writes is the first to fail differs.
  for (let i = 0; i < 12; i++) await run(true);
  console.log('done');
})();
