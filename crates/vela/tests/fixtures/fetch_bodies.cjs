'use strict';
const http = require('node:http');
const zlib = require('node:zlib');
const lines = [];
const say = (label, value) => lines.push(label + ' ' + value);
const why = (e) => e && typeof e === 'object'
  ? e.name + '|' + e.message + (e.cause ? '|' + e.cause.name + ':' + e.cause.code : '') : String(e);
const server = http.createServer((req, res) => {
  const sent = req.rawHeaders.map((v, i) => (i % 2 ? '' : v + '=' + req.rawHeaders[i + 1])).filter(Boolean)
    .join(';').replace(/127\.0\.0\.1:\d+/g, 'HOST');
  if (req.url === '/echo') return res.end(sent);
  if (req.url === '/truncated') {
    res.writeHead(200, { 'content-encoding': 'gzip' });
    return res.end(zlib.gzipSync('hello hello').subarray(0, 12));
  }
  if (req.url === '/cut') {
    res.writeHead(200, { 'content-length': '10' });
    res.write('abc');
    return setImmediate(() => res.socket.destroy());
  }
  if (req.url === '/empty-gzip') {
    res.writeHead(200, { 'content-encoding': 'gzip' });
    return res.end();
  }
  if (req.url === '/r303') { res.writeHead(303, { location: '/echo' }); return res.end(); }
  res.end('ok');
});
server.listen(0, '127.0.0.1', async () => {
  const base = 'http://127.0.0.1:' + server.address().port;
  const run = async (label, path, init) => {
    try {
      say(label, JSON.stringify(await (await fetch(base + path, init)).text()));
    } catch (e) {
      say(label, '!' + why(e));
    }
  };
  await run('get', '/echo');
  await run('post string', '/echo', { method: 'POST', body: 'x' });
  await run('post empty', '/echo', { method: 'POST' });
  await run('custom', '/echo', { headers: { 'X-A': '1', Accept: 'a/b', 'Accept-Language': 'fr' } });
  await run('range', '/echo', { headers: { range: 'bytes=0-1' } });
  await run('after 303', '/r303', { method: 'POST', body: 'x' });
  await run('no-cors', '/echo', { mode: 'no-cors' });
  await run('truncated gzip', '/truncated');
  await run('cut off', '/cut');
  await run('empty gzip', '/empty-gzip');
  const done = new AbortController();
  const response = await fetch(base + '/', { signal: done.signal });
  say('text', await response.text());
  done.abort();
  say('abort after the end', response.status);
  const late = new AbortController();
  const unread = await fetch(base + '/', { signal: late.signal });
  await new Promise((resolve) => setTimeout(resolve, 50));
  late.abort('late');
  try {
    say('abort before reading', await unread.text());
  } catch (e) {
    say('abort before reading', '!' + why(e));
  }
  server.closeAllConnections();
  server.close(() => console.log(lines.join('\n')));
});
