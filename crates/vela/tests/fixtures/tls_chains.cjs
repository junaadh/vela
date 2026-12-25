// Which chains of certificates a TLS peer accepts, and what it says of the others. The
// certificates of tls_chains.json were made with openssl(1) and are valid until 2120.
'use strict';
const tls = require('tls');
const { X509Certificate } = require('crypto');
const { once } = require('events');
const { certs, keys, crls } = require('./tls_chains.json');

const pem = (names) => names.split(' ').map((name) => certs[name]).join('');
const weak = { ciphers: 'DEFAULT@SECLEVEL=0' };

// What it is called, the server's chain, what the client trusts, and more options of the client.
const chains = [
  ['good', 'leaf int', 'root'],
  ['good, in any order', 'leaf notca int', 'root'],
  ['good, with the root', 'leaf int root', 'root'],
  ['without the intermediate', 'leaf', 'root'],
  ['the intermediate is trusted, not the root', 'leaf', 'int'],
  ['a partial chain', 'leaf', 'int', { allowPartialTrustChain: true }],
  ['a partial chain of one', 'leaf', 'leaf', { allowPartialTrustChain: true }],
  ['trusts the leaf only', 'leaf', 'leaf'],
  ['the root is not trusted', 'leaf int root', 'rootExpired'],
  ['self-signed', 'selfsigned', 'root'],
  ['self-signed and trusted', 'selfsigned', 'selfsigned'],
  ['no CA signed it', 'leafNotca notca', 'root'],
  ['no basic constraints', 'leafNobasic nobasic', 'root'],
  ['may not sign certificates', 'leafNosign nosign', 'root'],
  ['path too long', 'leafPath path1 path0', 'root'],
  ['leaf expired', 'leafExpired int', 'root'],
  ['leaf not valid yet', 'leafFuture int', 'root'],
  ['intermediate expired', 'leafIntExpired intExpired', 'root'],
  ['root expired', 'leafRootExpired', 'rootExpired'],
  ['expired and unknown', 'leafExpired', 'root'],
  ['leaf is for clients', 'leafClient int', 'root'],
  ['leaf is for servers', 'leafServer int', 'root'],
  ['intermediate is for clients', 'leafIntClient intClient', 'root'],
  ['leaf is only for signing', 'leafCertsign int', 'root'],
  ['unknown critical extension', 'leafCritical int', 'root'],
  ['critical subject key id', 'leafCritSkid int', 'root'],
  ['critical authority key id', 'leafCritAkid int', 'root'],
  ['critical issuer alternative name', 'leafCritIan int', 'root'],
  ['critical alternative name', 'leafCritSan int', 'root'],
  ['critical authority information', 'leafCritAia int', 'root'],
  ['authority information cut short', 'leafBadAia int', 'root'],
  ['an alternative name that is not text', 'leafLatinSan int', 'root'],
  ['alternative names cut short', 'leafCutSan int', 'root'],
  ['not text, not permitted', 'leafLatinPermit intPermit', 'root'],
  ['not text, excluded', 'leafLatinExclude intExclude', 'root'],
  ['a path length below zero', 'leafNegative intNegative', 'root'],
  ['name not permitted', 'leafPermit intPermit', 'root'],
  ['name permitted', 'leafPermitOk intPermit', 'root'],
  ['name excluded', 'leafExclude intExclude', 'root'],
  ['common name excluded, but no host name', 'leafExcludeCn intExclude', 'root'],
  // One that is not permitted is for test-tls-name-constraints-cn.js: OpenSSL 4 does not look at it.
  ['common name permitted', 'leafCnOk intPermit', 'root'],
  ['directory name not permitted', 'leafDir intDir', 'root'],
  ['directory name permitted', 'leafDirOk intDir', 'root'],
  ['address excluded', 'leafIp intIp', 'root'],
  ['another root of the name', 'leaf int', 'impostor'],
  ['another root of the name, no key ids', 'leafNokid intNokid', 'impostor'],
  ['SHA-1', 'leafSha1 intSha1', 'root'],
  ['SHA-1 at level 0', 'leafSha1 intSha1', 'root', weak],
  ['a small key', 'leafSmall intSmall', 'root'],
  ['a small key at level 0', 'leafSmall intSmall', 'root', weak],
  ['a root of X.509 v1', 'leafV1', 'rootV1'],
  ['not revoked', 'leaf int', 'root', { crl: [crls.Root, crls.Int] }],
  ['revoked', 'leafServer int', 'root', { crl: [crls.Root, crls.Int] }],
  ['intermediate revoked', 'leaf int', 'root', { crl: [crls.RootInt, crls.Int] }],
  ['no list of the intermediate', 'leaf int', 'root', { crl: crls.Root }],
  ['list expired', 'leaf int', 'root', { crl: [crls.Root, crls.IntExpired] }],
  ['list not valid yet', 'leaf int', 'root', { crl: [crls.Root, crls.IntFuture] }],
  ['list of another key', 'leaf int', 'root', { crl: [crls.Root, crls.Forged] }],
];

async function connect(server, options) {
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  const socket = tls.connect({ port: server.address().port, host: '127.0.0.1', servername: 'localhost', ...options });
  const outcome = await new Promise((resolve) => {
    socket.once('secureConnect', () => resolve(`${socket.authorized} ${socket.authorizationError}`));
    socket.once('error', (error) => resolve(`${error.code}: ${error.message}`));
  });
  return { socket, outcome };
}

async function ofServer([, chain, ca, more], rejectUnauthorized) {
  const server = tls.createServer({ cert: pem(chain), key: keys[chain.split(' ')[0]], ...weak }, () => {});
  server.on('tlsClientError', () => {});
  const options = { ca: pem(ca), checkServerIdentity() {}, rejectUnauthorized, ...more };
  const { socket, outcome } = await connect(server, options);
  socket.destroy();
  server.close();
  return outcome;
}

async function ofClient([, chain, ca, more]) {
  const server = tls.createServer({
    cert: pem('leaf int'), key: keys.leaf, ca: pem(ca), requestCert: true, rejectUnauthorized: false, ...more,
  });
  const secured = once(server, 'secureConnection');
  const { socket } = await connect(server, {
    cert: pem(chain), key: keys[chain.split(' ')[0]], rejectUnauthorized: false, ...weak,
  });
  const [peer] = await secured;
  const outcome = `${peer.authorized} ${peer.authorizationError}`;
  peer.destroy();
  socket.destroy();
  server.close();
  return outcome;
}

(async () => {
  for (const chain of chains) {
    console.log(chain[0]);
    console.log('  ', await ofServer(chain, true));
    console.log('  ', await ofServer(chain, false));
    console.log('  ', await ofClient(chain));
  }
  const all = Object.entries(certs).map(([name, text]) => [name, new X509Certificate(text)]);
  for (const [name, cert] of all) {
    const issuers = all.filter(([, issuer]) => cert.checkIssued(issuer)).map(([issuer]) => issuer);
    console.log(name, cert.ca, cert.toLegacyObject().ca, issuers.join());
  }
  for (const crl of ['nothing', certs.root]) {
    try {
      tls.createSecureContext({ crl });
    } catch (error) {
      console.log(error.code, error.message);
    }
  }
})();
