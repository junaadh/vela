// Sessions and streams between Node's own two ends: each side's events, in order.
const http2 = require('http2');
const fs = require('fs');
const path = require('path');
const { once } = require('events');

const said = { compat: [], server: [], client: [], calls: [] };
const attempt = (name, run) => {
  try {
    run();
    said.calls.push(name + ' ok');
  } catch (error) {
    said.calls.push(name + ' ' + error.name + ' ' + error.code + ' ' + error.message);
  }
};
const plain = (headers) => JSON.stringify(headers, (key, value) => (key === 'date' ? undefined : value));
const file = path.join(__dirname, 'http2_finished_session.cjs');

// The request listener puts a response on every stream, so the other streams have a server without one.
const compat = http2.createServer((req, res) => {
  const log = said.compat;
  log.push('request ' + req.method + ' ' + req.url + ' ' + req.httpVersion + ' ' + req.authority + ' ' + req.scheme);
  let body = '';
  req.on('data', (chunk) => body += chunk);
  req.on('end', () => {
    log.push('body ' + body + ' ' + req.complete + ' ' + JSON.stringify(req.trailers));
    attempt('setHeader pseudo', () => res.setHeader(':status', 1));
    attempt('setHeader undefined', () => res.setHeader('a', undefined));
    attempt('statusCode', () => { res.statusCode = 700; });
    attempt('writeInformation', () => res.writeInformation(101));
    log.push('hints ' + res.writeEarlyHints({ link: '</style.css>; rel=preload' }));
    res.setHeader('X-One', ['a', 'b']);
    res.appendHeader('x-one', 'c');
    res.setTrailer('x-end', 'yes');
    res.writeHead(201, { 'x-two': 2 });
    attempt('setHeader sent', () => res.setHeader('a', 'b'));
    res.write('part ');
    res.end('rest', () => log.push('ended ' + res.finished + ' ' + res.writableEnded));
  });
  res.on('finish', () => log.push('finish'));
  res.on('close', () => log.push('close'));
});

const server = http2.createServer({ settings: { maxConcurrentStreams: 50 } });
server.on('session', (session) => {
  session.on('remoteSettings', (settings) => said.server.push('remoteSettings ' + settings.enablePush + ' ' + settings.initialWindowSize));
  session.on('ping', (payload) => said.server.push('ping ' + payload));
  session.on('goaway', (code, last, data) => said.server.push('goaway ' + code + ' ' + last + ' ' + data));
  session.on('close', () => said.server.push('session close'));
});

server.on('stream', (stream, headers) => {
  const log = said.server;
  const url = headers[':path'];
  if (url === '/core') {
    log.push('stream ' + plain(headers) + ' ' + stream.pushAllowed);
    stream.additionalHeaders({ ':status': 103, 'x-info': 'i' });
    stream.pushStream({ ':path': '/pushed' }, (error, pushed) => {
      log.push('pushed ' + error + ' ' + pushed.id);
      attempt('nested push', () => pushed.pushStream({}, () => {}));
      pushed.respond({ 'x-pushed': 1 });
      pushed.end('pushed body');
    });
    stream.respond({ 'x-core': 'yes', 'cookie': ['a=1', 'b=2'], 'x-secret': 's', [http2.sensitiveHeaders]: ['x-secret'] }, { waitForTrailers: true });
    attempt('respond twice', () => stream.respond());
    attempt('info late', () => stream.additionalHeaders({ ':status': 103 }));
    stream.on('wantTrailers', () => {
      stream.sendTrailers({ 'x-trailer': 't' });
      attempt('trailers twice', () => stream.sendTrailers({}));
    });
    stream.end('core body');
  } else if (url === '/file') {
    stream.respondWithFile(file, { 'x-file': 1 }, { offset: 3, length: 20, statCheck: (stat, sent) => { sent['x-size'] = stat.size; } });
  } else if (url === '/fd') {
    const fd = fs.openSync(file);
    stream.on('close', () => fs.closeSync(fd));
    stream.respondWithFD(fd, { 'x-fd': 1 });
  } else if (url === '/nofile') {
    stream.respondWithFile('/no/such/file', {}, { onError: (error) => { stream.respond({ ':status': 404 }); stream.end(error.code); } });
  } else if (url === '/big') {
    stream.respond();
    stream.end(Buffer.alloc(300000, 'x'));
  } else if (url === '/refuse') {
    stream.on('error', (error) => log.push('refused ' + error.code));
    stream.close(http2.constants.NGHTTP2_REFUSED_STREAM);
  }
});

async function get(client, headers, options, body) {
  const log = [];
  const stream = client.request(headers, options);
  stream.on('continue', () => log.push('continue'));
  stream.on('headers', (h) => log.push('headers ' + plain(h)));
  stream.on('response', (h, flags) => log.push('response ' + flags + ' ' + plain(h) + ' ' + h[http2.sensitiveHeaders]));
  stream.on('trailers', (h) => log.push('trailers ' + plain(h)));
  stream.on('aborted', () => log.push('aborted'));
  stream.on('error', (error) => log.push('error ' + error.code + ' ' + error.message));
  const parts = [];
  stream.on('data', (chunk) => parts.push(chunk));
  stream.on('end', () => log.push('end ' + (parts.length && Buffer.concat(parts).length)));
  if (body !== undefined) stream.end(body);
  await new Promise((resolve) => stream.on('close', resolve));
  const text = Buffer.concat(parts).toString();
  log.push('close ' + stream.rstCode + ' ' + stream.id + ' ' + (text.length < 60 ? text : text.length));
  said.client.push(headers[':path'] + '\n    ' + log.join('\n    '));
}

server.listen(0, async () => {
  compat.listen(0);
  await once(compat, 'listening');
  const first = http2.connect('http://localhost:' + compat.address().port);
  const client = http2.connect('http://localhost:' + server.address().port);
  const log = said.client;
  client.on('stream', (pushed, headers, flags) => {
    log.push('push ' + headers[':path'] + ' ' + flags);
    pushed.on('push', (h) => log.push('push response ' + plain(h)));
    pushed.on('data', (chunk) => log.push('push data ' + chunk));
  });
  client.on('localSettings', () => log.push('localSettings'));
  client.on('goaway', (code) => log.push('goaway ' + code));
  client.on('close', () => log.push('session close'));
  attempt('settings', () => client.settings({ initialWindowSize: -1 }));
  attempt('ping', () => client.ping(Buffer.alloc(7), () => {}));
  await once(client, 'remoteSettings');
  log.push('remote ' + client.remoteSettings.maxConcurrentStreams + ' ' + client.alpnProtocol + ' ' + client.encrypted + ' ' + client.type);
  const authority = 'example.org';
  await get(first, { ':path': '/compat', ':method': 'POST', ':authority': authority }, undefined, 'given');
  await get(client, { ':path': '/core', ':authority': authority });
  await get(client, { ':path': '/file' });
  await get(client, { ':path': '/fd' });
  await get(client, { ':path': '/nofile' });
  await get(client, { ':path': '/big' });
  await get(client, { ':path': '/refuse' });
  await get(client, { ':path': '/abort' }, { signal: AbortSignal.abort() });
  await new Promise((resolve) => client.ping(Buffer.from('12345678'), (error, duration, payload) => {
    log.push('pong ' + error + ' ' + typeof duration + ' ' + payload);
    resolve();
  }));
  await new Promise((resolve) => client.settings({ initialWindowSize: 100000, enablePush: false }, (error, settings) => {
    log.push('acknowledged ' + error + ' ' + settings.initialWindowSize + ' ' + client.pendingSettingsAck);
    resolve();
  }));
  attempt('connection header', () => client.request({ 'connection': 'close' }));
  attempt('two paths', () => client.request({ ':path': ['a', 'b'] }));
  attempt('unknown pseudo', () => client.request({ ':nothing': 1 }));
  attempt('socket', () => client.socket.write);
  first.close();
  compat.close();
  client.close();
  attempt('goaway closed', () => client.goaway(0, 0, Buffer.from('bye')));
  await once(client, 'close');
  attempt('ping destroyed', () => client.ping(() => {}));
  server.close(() => {
    for (const side in said) console.log(side + '\n  ' + said[side].join('\n  '));
    console.log(http2.getPackedSettings({ headerTableSize: 1, enablePush: false, customSettings: { 9999: 5 } }).toString('hex'));
    console.log(http2.getUnpackedSettings(Buffer.from('00010000000100020000000000050000400027100000000a', 'hex')));
    console.log(Object.keys(http2).join());
  });
});
