// What the two ends of a TLS connection tell each other and the program: sessions, tickets,
// protocols, certificates chosen by name, and data around the end. The certificates are those of
// tls_chains.cjs.
'use strict';
const tls = require('tls');
const crypto = require('crypto');
const { once } = require('events');
const { certs, keys } = require('./tls_chains.json');

const byRaw = new Map(Object.keys(certs).map((name) => [new crypto.X509Certificate(certs[name]).fingerprint256, name]));
const chain = (name) => ({ key: keys[name], cert: certs[name] + certs.int });
const versions = ['TLSv1.2', 'TLSv1.3'];

async function serve(options, onsecure) {
  const server = tls.createServer({ ...chain('leaf'), ...options }, onsecure);
  server.errors = [];
  server.on('tlsClientError', (error) => server.errors.push(error));
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  return server;
}

/** Connects, reads up to the end, and tells how it went. */
async function visit(server, options = {}, say) {
  const socket = tls.connect({
    port: server.address().port, host: '127.0.0.1', ca: certs.root, checkServerIdentity() {}, ...options,
  });
  const told = { socket, sessions: [], text: '' };
  socket.on('session', (session) => told.sessions.push(session));
  socket.on('error', (error) => told.error = error);
  socket.on('secureConnect', () => {
    told.version = socket.getProtocol();
    told.reused = socket.isSessionReused();
    told.alpn = socket.alpnProtocol;
    told.subject = byRaw.get(socket.getPeerCertificate().fingerprint256);
    told.own = byRaw.get(socket.getCertificate()?.fingerprint256);
    if (say !== undefined) socket.end(say);
  });
  socket.setEncoding('latin1').on('data', (text) => told.text += text);
  await closed(socket);
  return told;
}

const closed = (socket) => new Promise((done) => socket.once('close', done));
const close = (server) => new Promise((done) => server.close(done));

async function sessions() {
  for (const maxVersion of versions) {
    let reusedThere;
    const server = await serve({ maxVersion }, (socket) => {
      reusedThere = socket.isSessionReused();
      socket.end('hello');
    });
    const first = await visit(server);
    console.log(maxVersion, 'first', first.text, first.version, first.reused, first.sessions.length > 0);
    const second = await visit(server, { session: first.sessions[0] });
    console.log(maxVersion, 'second', second.text, second.version, second.reused, reusedThere, second.subject);
    const junk = await visit(server, { session: undefined });
    console.log(maxVersion, 'without', junk.text, junk.reused);

    // Other keys do not open the ticket, the old ones do again.
    const third = await visit(server);
    const old = server.getTicketKeys();
    server.setTicketKeys(crypto.randomBytes(48));
    console.log(maxVersion, 'other keys', (await visit(server, { session: third.sessions[0] })).reused);
    const fourth = await visit(server);
    console.log(maxVersion, 'same keys', (await visit(server, { session: fourth.sessions[0] })).reused, old.length);
    await close(server);
  }
}

/** The sessions the program keeps, without tickets. */
async function kept() {
  for (const maxVersion of versions) {
    const store = new Map();
    const server = await serve({ maxVersion, secureOptions: crypto.constants.SSL_OP_NO_TICKET }, (socket) => socket.end('x'));
    server.on('newSession', (id, session, done) => {
      store.set(id.toString('hex'), session);
      setImmediate(done);
    });
    server.on('resumeSession', (id, done) => setImmediate(done, null, store.get(id.toString('hex')) ?? null));
    const first = await visit(server);
    console.log(maxVersion, 'kept', store.size > 0, Buffer.isBuffer([...store.values()][0]), first.reused);
    console.log(maxVersion, 'kept', (await visit(server, { session: first.sessions[0] })).reused);
    const other = await visit(server);
    store.clear();
    console.log(maxVersion, 'forgotten', (await visit(server, { session: other.sessions[0] })).reused);
    await close(server);
  }
}

/** With tickets a server of TLS 1.3 tells of its sessions too, after the connection. */
async function told() {
  const order = [];
  const server = await serve({}, (socket) => {
    order.push('secureConnection');
    socket.end('x');
  });
  server.on('newSession', (id, session, done) => {
    order.push(`newSession ${id.length}`);
    done();
  });
  await visit(server);
  console.log('order', order.join());
  await close(server);
}

async function protocols() {
  const server = await serve({ ALPNProtocols: ['h2', 'http/1.1'] }, (socket) => socket.end(String(socket.alpnProtocol)));
  for (const ALPNProtocols of [['http/1.1', 'h2'], ['http/1.1'], undefined, ['none']]) {
    const { text, alpn, error } = await visit(server, { ALPNProtocols });
    console.log('alpn', String(ALPNProtocols), text, alpn, error === undefined ? '' : 'refused');
  }
  console.log('alpn', server.errors.map((error) => error.code).join());
  await close(server);

  const asked = [];
  const answers = ['b', undefined, 'c'];
  const choosing = await serve({
    ALPNCallback({ servername, protocols }) {
      asked.push([servername, ...protocols].join());
      return answers.shift();
    },
  }, (socket) => socket.end(String(socket.alpnProtocol)));
  for (let i = 0; i < 3; i++) {
    const { text, error } = await visit(choosing, { ALPNProtocols: ['a', 'b'], servername: 'name.test' });
    console.log('ALPNCallback', text, error === undefined ? '' : 'refused');
  }
  console.log('ALPNCallback', asked.join(' '), choosing.errors.map((error) => error.code).join());
  await close(choosing);
}

async function names() {
  const server = await serve({}, (socket) => socket.end(String(socket.servername)));
  server.addContext('*.one.test', chain('leafServer'));
  server.addContext('two.test', tls.createSecureContext(chain('leafServer')));
  for (const servername of ['a.one.test', 'A.ONE.TEST', 'a.b.one.test', 'two.test', 'three.test', '']) {
    const { text, subject } = await visit(server, { servername });
    console.log('name', servername, text, subject);
  }
  await close(server);

  const failing = await serve({ SNICallback: (name, done) => done(new Error('not here')) }, () => console.log('never'));
  console.log('SNICallback', (await visit(failing, { servername: 'any.test' })).error.code, failing.errors[0].message);
  await close(failing);
}

/** Certificates of clients: nothing of the program passes before they are checked. */
async function clients() {
  for (const maxVersion of versions) {
    const came = [];
    const server = await serve({ maxVersion, requestCert: true, ca: certs.root }, (socket) => {
      came.push(once(socket, 'data'));
      socket.end(socket.getPeerCertificate().subject.CN);
    });
    const good = await visit(server, chain('leafClient'), 'good');
    console.log('client', maxVersion, good.text, String(await came[0]));
    for (const [name, options] of [['none', {}], ['stranger', { key: keys.selfsigned, cert: certs.selfsigned }]]) {
      server.errors.length = 0;
      const { text } = await visit(server, options, 'bad');
      console.log('client', maxVersion, name, JSON.stringify(text), came.length, server.errors.map((one) => one.code).join());
    }
    await close(server);
  }
}

/** What is left of the certificates in a resumed session. */
async function resumed() {
  for (const maxVersion of versions) {
    let there;
    const server = await serve({ maxVersion, requestCert: true, ca: certs.root }, (socket) => {
      const { fingerprint256, issuerCertificate } = socket.getPeerCertificate(true);
      there = [socket.authorized, byRaw.get(fingerprint256), byRaw.get(issuerCertificate?.fingerprint256)].join();
      socket.end('x');
    });
    let session;
    for (let i = 0; i < 2; i++) {
      const one = await visit(server, { ...chain('leafClient'), session });
      session = one.sessions[0];
      console.log('certificates', maxVersion, one.reused, one.subject, one.own, there);
    }
    await close(server);
  }
}

async function data() {
  const big = Buffer.alloc(3 * 1024 * 1024, 'abcdefg');
  for (const maxVersion of versions) {
    // Ended and given up at once, and all of it arrives.
    const server = await serve({ maxVersion }, (socket) => {
      socket.end(big);
      socket.destroySoon();
    });
    const { text } = await visit(server);
    console.log('data', maxVersion, text.length === big.length && text === big.toString('latin1'));
    await close(server);

    // The client ends its side, and still reads.
    const echo = await serve({ maxVersion, allowHalfOpen: true }, (socket) => {
      let all = '';
      socket.setEncoding('latin1').on('data', (part) => all += part).on('end', () => socket.end(all.toUpperCase()));
    });
    console.log('data', maxVersion, (await visit(echo, { allowHalfOpen: true }, 'half open')).text);
    await close(echo);
  }
}

async function wrong() {
  const server = await serve({ minVersion: 'TLSv1.3' }, () => console.log('never'));
  const { error } = await visit(server, { maxVersion: 'TLSv1.2' });
  console.log('version', error.code, server.errors[0].code);
  server.errors.length = 0;
  const socket = require('net').connect(server.address().port, '127.0.0.1', () => socket.write('GET / HTTP/1.1\r\n\r\n'));
  socket.on('error', () => {}).resume();
  await closed(socket);
  console.log('not tls', server.errors[0].code);
  await close(server);
}

(async () => {
  for (const part of [sessions, kept, told, protocols, names, clients, resumed, data, wrong]) await part();
})();
