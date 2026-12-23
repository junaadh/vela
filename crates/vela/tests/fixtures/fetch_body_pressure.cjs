'use strict';
// A response body comes off the socket as it is read.
const http = require('node:http');
const zlib = require('node:zlib');
const lines = [];
const say = (label, value) => lines.push(label + ' ' + value);
const size = 64 * 1024 * 1024;
let sent = false;
const server = http.createServer((req, res) => {
  sent = false;
  res.on('finish', () => { sent = true; });
  if (req.url === '/small') return res.end('small');
  if (req.url === '/gzip') {
    res.writeHead(200, { 'content-encoding': 'gzip' });
    return res.end(zlib.gzipSync(Buffer.alloc(8 * 1024 * 1024, 7)));
  }
  res.end(Buffer.alloc(size, 1));
});
const wait = () => new Promise((resolve) => setTimeout(resolve, 200));
server.listen(0, '127.0.0.1', async () => {
  const base = 'http://127.0.0.1:' + server.address().port;
  const small = await fetch(base + '/small');
  await wait();
  say('small sent before reading', sent);
  say('small', await small.text());
  const big = await fetch(base + '/big');
  await wait();
  say('big sent before reading', sent);
  say('big length', (await big.arrayBuffer()).byteLength);
  await wait();
  say('big sent after reading', sent);
  const stepped = await fetch(base + '/big');
  const reader = stepped.body.getReader();
  let total = (await reader.read()).value.byteLength;
  await wait();
  say('one chunk read, sent', sent);
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    total += value.byteLength;
  }
  say('all chunks', total);
  const cancelled = await fetch(base + '/big');
  await cancelled.body.cancel();
  await wait();
  say('cancelled, sent', sent);
  const twice = await fetch(base + '/big');
  const copy = twice.clone();
  const [a, b] = await Promise.all([twice.arrayBuffer(), copy.arrayBuffer()]);
  say('clone', a.byteLength + ' ' + b.byteLength);
  const lazy = await fetch(base + '/big');
  const first = lazy.clone();
  say('one of a clone', (await first.arrayBuffer()).byteLength);
  say('then the other', (await lazy.arrayBuffer()).byteLength);
  const packed = await fetch(base + '/gzip');
  await wait();
  say('gzip', (await packed.arrayBuffer()).byteLength);
  const aborter = new AbortController();
  const held = await fetch(base + '/big', { signal: aborter.signal });
  await wait();
  aborter.abort('stop');
  try {
    await held.arrayBuffer();
    say('abort while paused', 'resolved');
  } catch (error) {
    say('abort while paused', String(error));
  }
  server.closeAllConnections();
  server.close(() => console.log(lines.join('\n')));
});
