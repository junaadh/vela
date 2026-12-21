// How long an HTTP server keeps a connection, and what it says about it.
const http = require('node:http');
const net = require('node:net');

const get = (path, extra = '') => `GET ${path} HTTP/1.1\r\nHost: a\r\n${extra}\r\n`;
const shown = (text) => text.replace(/Date: .*\r\n/g, '').replace(/\r\n/g, '|');

// Sends `parts` in turn, each after the response to the one before it, until the server
// ends the connection. Answers what came back and how long the last wait was.
const talk = (server, parts) => new Promise((resolve) => {
  server.on('clientError', (error, socket) => { console.log('clientError', error.code); socket.destroy(); });
  server.listen(0, '127.0.0.1', () => {
    const client = net.connect(server.address().port, '127.0.0.1');
    let text = '', at = 0, last = performance.now();
    const next = () => { last = performance.now(); if (at < parts.length) client.write(parts[at++]); };
    client.setEncoding('latin1');
    client.on('connect', next);
    client.on('data', (chunk) => { text += chunk; next(); });
    client.on('error', (error) => console.log('client', error.code));
    client.on('close', () => {
      const waited = performance.now() - last;
      server.close(() => resolve([text, waited]));
      server.closeAllConnections();
    });
  });
});
const answer = (req, res) => { res.writeHead(200, { 'Content-Length': req.url.length }); res.end(req.url); };

(async () => {
  let [text, waited] = await talk(http.createServer({ keepAliveTimeout: 200, keepAliveTimeoutBuffer: 100 }, answer), [get('/a'), '\r\n']);
  console.log('empty line', shown(text), waited >= 290);

  [text] = await talk(http.createServer({ keepAliveTimeout: 2000 }, answer), ['\r\n\n\r\n' + get('/a') + '\r\n' + get('/b', 'Connection: close\r\n')]);
  console.log('pipelined', shown(text));

  const limited = http.createServer({ keepAliveTimeout: 100, keepAliveTimeoutBuffer: 0 }, answer);
  limited.maxRequestsPerSocket = 2;
  limited.on('dropRequest', (req) => console.log('dropped', req.url));
  [text] = await talk(limited, [get('/1'), get('/2'), get('/3')]);
  console.log('limited', shown(text));

  [text] = await talk(http.createServer({ keepAliveTimeout: 100, keepAliveTimeoutBuffer: 0 }, (req, res) => {
    res.setHeader('Keep-Alive', 'timeout=9');
    answer(req, res);
  }), [get('/own')]);
  console.log('own header', shown(text));

  const none = http.createServer({ keepAliveTimeout: 0 }, answer);
  none.timeout = 200;
  [text, waited] = await talk(none, [get('/none')]);
  console.log('no keep-alive timeout', shown(text), waited >= 190);

  const slow = http.createServer((req, res) => { res.on('timeout', () => { console.log('response timeout'); res.end('late'); }); });
  slow.setTimeout(100);
  slow.keepAliveTimeout = 100;
  slow.keepAliveTimeoutBuffer = 0;
  [text] = await talk(slow, [get('/slow')]);
  console.log('slow', shown(text));

  const heard = http.createServer(() => {});
  heard.setTimeout(100, (socket) => { console.log('server timeout', socket.destroyed); socket.destroy(); });
  [text] = await talk(heard, [get('/never')]);
  console.log('heard', shown(text) || 'nothing');
})();
