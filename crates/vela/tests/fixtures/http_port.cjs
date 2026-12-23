'use strict';
// What the ported http and its parser do, printed the way Node prints it.
const http = require('http');
const net = require('net');
const { HTTPParser, methods } = require('_http_common');

const show = (...parts) => console.log(...parts);
const once = (emitter, name) => new Promise((resolve) => emitter.once(name, (...given) => resolve(given)));
const listen = async (server) => {
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  return server.address().port;
};
// Sends `text` as it is and gives all that comes back.
const raw = async (port, text) => {
  const socket = net.connect(port, '127.0.0.1');
  let got = '';
  socket.setEncoding('latin1').on('data', (data) => got += data);
  socket.on('error', (err) => got += err.code);
  socket.write(text);
  await once(socket, 'close');
  return got.replace(/Date: [^\r]+/, 'Date: now');
};

// Every event of the parser, with the text split at each place in turn.
function parser() {
  const told = (type, text, cut) => {
    const events = [];
    const own = new HTTPParser();
    own.initialize(type, {});
    let headers = [];
    let url = '';
    let body = '';
    own[HTTPParser.kOnHeaders] = (more, path) => {
      headers.push(...more);
      url += path;
    };
    own[HTTPParser.kOnHeadersComplete] = (major, minor, all, method, path, status, reason, upgrade, keep) => {
      events.push([major, minor, all ?? headers.splice(0), methods[method], path ?? url, status, reason, upgrade, keep]);
      headers = [];
    };
    own[HTTPParser.kOnBody] = (part) => body += part.latin1Slice();
    own[HTTPParser.kOnMessageComplete] = () => {
      events.push([body, headers]);
      body = url = '';
      headers = [];
    };
    for (const part of cut === undefined ? [text] : [text.slice(0, cut), text.slice(cut)]) {
      if (part === '') continue;
      const result = own.execute(Buffer.from(part, 'latin1'));
      if (result instanceof Error) {
        events.push([result.code, result.reason, result.bytesParsed]);
        break;
      }
    }
    own.close();
    return events;
  };
  const { REQUEST, RESPONSE } = HTTPParser;
  for (const [type, text] of [
    [REQUEST, 'GET /a?b HTTP/1.1\r\nHost: x\r\nEmpty:\r\nTwo:  a b \r\n\r\nPUT /c HTTP/1.0\r\nContent-Length: 3\r\n\r\nabc'],
    [REQUEST, 'POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n4;x=y\r\nwiki\r\n0\r\nEnd: 1\r\n\r\n'],
    [REQUEST, `GET / HTTP/1.1\r\n${Array.from({ length: 40 }, (_, i) => `H${i}: ${i}\r\n`).join('')}\r\n`],
    [REQUEST, 'CONNECT a:1 HTTP/1.1\r\n\r\nraw'],
    [RESPONSE, 'HTTP/1.1 204 No Content\r\nX: \xe9\r\n\r\nHTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nhi'],
    [RESPONSE, 'HTTP/1.1 200\r\n\r\nuntil the end'],
    [REQUEST, 'GET / HTTP/1.1\r\nA\x00: 1\r\n\r\n'],
    [REQUEST, 'POST / HTTP/1.1\r\nContent-Length: 1x\r\n\r\n'],
    [RESPONSE, 'HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nzz\r\n'],
  ]) {
    const whole = JSON.stringify(told(type, text));
    let alike = 0;
    for (let cut = 1; cut < text.length; cut++) alike += JSON.stringify(told(type, text, cut)) === whole;
    show(whole, alike, text.length);
  }
}

async function roundTrips() {
  const server = http.createServer((req, res) => {
    let body = '';
    req.setEncoding('utf8').on('data', (data) => body += data);
    req.on('end', () => {
      res.setHeader('X-Two', ['a', 'b']);
      res.addTrailers({ 'X-End': 'yes' });
      res.write(`${req.method} ${req.url} `);
      res.end(body + JSON.stringify(req.trailers));
    });
  });
  const port = await listen(server);
  const agent = new http.Agent({ keepAlive: true, maxSockets: 1 });
  const sockets = new Set();
  await Promise.all(['GET', 'POST', 'PUT', 'DELETE'].map(async (method, i) => {
    const req = http.request({ port, host: '127.0.0.1', path: `/${i}`, method, agent });
    if (i > 0) req.write('some ');
    req.end(i > 0 ? 'body' : undefined);
    const [res] = await once(req, 'response');
    sockets.add(req.socket);
    let body = '';
    res.setEncoding('utf8').on('data', (data) => body += data);
    await once(res, 'end');
    show(res.statusCode, body, res.headers['x-two'], res.trailers, req.reusedSocket);
  }));
  show('sockets', sockets.size);
  agent.destroy();
  show(await raw(port, 'POST /c HTTP/1.1\r\nHost: x\r\nConnection: close\r\nTransfer-Encoding: chunked\r\n\r\n' +
    '3\r\nabc\r\n0\r\nX-T: 1\r\n\r\n'));
  server.close();
  await once(server, 'close');
}

async function refusals() {
  const server = http.createServer((req, res) => res.end('fine'));
  const port = await listen(server);
  for (const text of [
    'GET / HTTP/1.1\r\n\r\n',
    'BAD / HTTP/1.1\r\nHost: x\r\n\r\n',
    'GET / HTTP/1.1\r\nHost: x\r\nBad Name: 1\r\n\r\n',
    'POST / HTTP/1.1\r\nHost: x\r\nContent-Length: 1\r\nTransfer-Encoding: chunked\r\n\r\n',
    `GET / HTTP/1.1\r\nHost: x\r\nX: ${'y'.repeat(20000)}\r\n\r\n`,
    'GET / HTTP/1.1\r\nHost: x\r\nExpect: more\r\nConnection: close\r\n\r\n',
    'GET / HTTP/1.0\r\n\r\n',
  ]) show(JSON.stringify(await raw(port, text)));
  server.on('clientError', (err, socket) => {
    show(err.name, err.code, err.reason, err.bytesParsed, err.rawPacket.length);
    socket.destroy();
  });
  await raw(port, 'GET / HTTP/9.9\r\n\r\n');
  server.close();
  await once(server, 'close');
}

// A client that leaves in the middle of a response is no error of the server.
async function clientLeaves() {
  const chunk = Buffer.alloc(65536);
  let closed;
  const ended = new Promise((resolve) => closed = resolve);
  const server = http.createServer((req, res) => {
    const more = () => {
      while (!res.destroyed && res.write(chunk));
    };
    res.on('drain', more).on('close', () => closed([res.writableFinished, res.destroyed]));
    more();
  });
  const port = await listen(server);
  const socket = net.connect(port, '127.0.0.1');
  socket.write('GET / HTTP/1.1\r\nHost: x\r\n\r\n');
  await once(socket, 'data');
  socket.destroy();
  show('left', await ended);
  server.close();
  await once(server, 'close');
}

// A body nobody reads stays with its sender.
async function unread() {
  const server = http.createServer(() => {});
  const port = await listen(server);
  const req = http.request({ port, host: '127.0.0.1', method: 'POST' });
  req.on('error', (err) => show('unread', err.code === 'EPIPE' || err.code === 'ECONNRESET'));
  const [got] = await Promise.all([once(server, 'request'), req.flushHeaders()]);
  const chunk = Buffer.alloc(1 << 20);
  let sent = 0;
  while (sent < 64) {
    sent++;
    if (!req.write(chunk) && await Promise.race([
      once(req, 'drain').then(() => false),
      new Promise((resolve) => setTimeout(resolve, 200, true)),
    ])) break;
  }
  show('stopped', sent < 64, got[0].readableLength <= 2 * got[0].readableHighWaterMark);
  const closed = once(req, 'close');
  server.close();
  server.closeAllConnections();
  await closed;
}

async function upgrades() {
  const server = http.createServer();
  server.on('upgrade', (req, socket, head) => {
    show('upgrade', req.headers.upgrade, String(head));
    socket.end('HTTP/1.1 101 Switching Protocols\r\nUpgrade: x\r\nConnection: Upgrade\r\n\r\nhello');
  });
  const port = await listen(server);
  const req = http.get({ port, host: '127.0.0.1', headers: { Connection: 'Upgrade', Upgrade: 'x' } });
  const [res, socket, head] = await once(req, 'upgrade');
  let rest = String(head);
  socket.on('data', (data) => rest += data);
  await once(socket, 'close');
  show(res.statusCode, res.statusMessage, rest);
  server.close();
  await once(server, 'close');
}

function mistakes() {
  const res = new http.ServerResponse({ method: 'GET', httpVersionMajor: 1, httpVersionMinor: 1 });
  for (const run of [
    () => res.setHeader('a b', 1),
    () => res.setHeader('a', undefined),
    () => res.setHeader('a', '\n'),
    () => res.writeHead(99),
    () => res.writeHead(200, 'a\nb'),
    () => http.request({ path: '/a b' }),
    () => http.request({ method: 'A B' }),
    () => http.request({ protocol: 'ftp:' }),
    () => new http.Agent({ maxTotalSockets: 0 }),
  ]) {
    try {
      run();
      show('no error');
    } catch (err) {
      show(err.name, err.code, err.message);
    }
  }
}

(async () => {
  parser();
  await roundTrips();
  await refusals();
  await clientLeaves();
  await unread();
  await upgrades();
  mistakes();
})();
