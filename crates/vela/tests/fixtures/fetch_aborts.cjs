// Node 26 fetch: abort, content decoding, and default request headers.
'use strict';

const http = require('http');
const zlib = require('zlib');

const lines = [];
function showError(err) {
  const cause = err && err.cause;
  return [
    err && err.name,
    err && err.message,
    err && err.code || '-',
    cause ? (cause.name + ':' + cause.message + ':' + (cause.code || '-')) : '-',
    err && err.reason === undefined ? '' : '',
  ].join('|');
}
function reasonOf(err) {
  if (!err) return '-';
  return (err.name || '') + '|' + (err.message || '') + '|' + String(err);
}

function listen(server) {
  return new Promise((resolve) => server.listen(0, '127.0.0.1', () => resolve(server.address().port)));
}
function close(server) {
  return new Promise((resolve) => {
    server.close(() => resolve());
    server.closeAllConnections();
  });
}

function headerOrder(req) {
  const names = [];
  for (let i = 0; i < req.rawHeaders.length; i += 2) {
    const name = req.rawHeaders[i].toLowerCase();
    let value = req.rawHeaders[i + 1];
    if (name === 'host') value = value.replace(/:\d+$/, '');
    names.push(name + '=' + value);
  }
  return names.join(',');
}

async function main() {
  const seen = [];
  let sawHeaders;
  let sawBody;
  let headersArrived = new Promise((resolve) => { sawHeaders = resolve; });
  let bodyArrived = new Promise((resolve) => { sawBody = resolve; });
  function arm() {
    headersArrived = new Promise((resolve) => { sawHeaders = resolve; });
    bodyArrived = new Promise((resolve) => { sawBody = resolve; });
  }

  const server = http.createServer((req, res) => {
    seen.push(req.url + ' ' + headerOrder(req));
    const url = req.url;
    if (url === '/hold-headers') {
      sawHeaders();
      return;
    }
    if (url === '/hold-body') {
      res.writeHead(200, { 'content-type': 'text/plain' });
      res.write('part');
      sawBody();
      return;
    }
    if (url === '/plain') {
      res.writeHead(200, { 'content-type': 'text/plain' });
      res.end('plain');
      return;
    }
    const text = Buffer.from('decoded-body');
    if (url === '/gzip' || url === '/x-gzip') {
      res.writeHead(200, { 'content-encoding': url.slice(1), 'content-type': 'text/plain' });
      res.end(zlib.gzipSync(text));
      return;
    }
    if (url === '/deflate') {
      res.writeHead(200, { 'content-encoding': 'deflate' });
      res.end(zlib.deflateSync(text));
      return;
    }
    if (url === '/deflate-raw') {
      res.writeHead(200, { 'content-encoding': 'deflate' });
      res.end(zlib.deflateRawSync(text));
      return;
    }
    if (url === '/br') {
      res.writeHead(200, { 'content-encoding': 'br' });
      res.end(zlib.brotliCompressSync(text));
      return;
    }
    if (url === '/zstd') {
      res.writeHead(200, { 'content-encoding': 'zstd' });
      res.end(zlib.zstdCompressSync(text));
      return;
    }
    if (url === '/multi') {
      const once = zlib.gzipSync(text);
      res.writeHead(200, { 'content-encoding': 'gzip, br' });
      res.end(zlib.brotliCompressSync(once));
      return;
    }
    if (url === '/unknown') {
      res.writeHead(200, { 'content-encoding': 'compress' });
      res.end(text);
      return;
    }
    if (url === '/corrupt') {
      res.writeHead(200, { 'content-encoding': 'gzip' });
      res.end(Buffer.from('not-gzip'));
      return;
    }
    if (url === '/head') {
      res.writeHead(200, { 'content-encoding': 'gzip', 'content-length': '4' });
      res.end();
      return;
    }
    if (url === '/empty') {
      res.writeHead(204, { 'content-encoding': 'gzip' });
      res.end();
      return;
    }
    if (url === '/many') {
      res.writeHead(200, { 'content-encoding': 'gzip, gzip, gzip, gzip, gzip, gzip' });
      res.end(zlib.gzipSync(text));
      return;
    }
    if (url === '/redir') {
      res.writeHead(302, { location: '/plain' });
      res.end();
      return;
    }
    res.writeHead(404);
    res.end();
  });

  const port = await listen(server);
  const base = 'http://127.0.0.1:' + port;

  async function grab(label, fn) {
    try {
      lines.push(label + ' ' + await fn());
    } catch (err) {
      lines.push(label + ' !' + showError(err) + ' reason=' + reasonOf(err));
    }
  }

  await grab('already aborted', async () => {
    const ac = new AbortController();
    ac.abort();
    await fetch(base + '/plain', { signal: ac.signal });
    return 'resolved';
  });
  await grab('already aborted reason', async () => {
    const ac = new AbortController();
    ac.abort('stop');
    try {
      await fetch(base + '/plain', { signal: ac.signal });
      return 'resolved';
    } catch (err) {
      return err === 'stop' ? 'stop' : reasonOf(err);
    }
  });
  await grab('request signal', async () => {
    const ac = new AbortController();
    const req = new Request(base + '/plain', { signal: ac.signal });
    const same = req.signal === ac.signal;
    ac.abort('why');
    return [same, req.signal.aborted, req.signal.reason, new Request(req).signal.reason];
  });

  const waitHeaders = new AbortController();
  const pendingHeaders = fetch(base + '/hold-headers', { signal: waitHeaders.signal });
  await headersArrived;
  waitHeaders.abort();
  await grab('abort headers', async () => {
    try {
      await pendingHeaders;
      return 'resolved';
    } catch (err) {
      return reasonOf(err);
    }
  });

  arm();
  const waitBody = new AbortController();
  const held = await fetch(base + '/hold-body', { signal: waitBody.signal });
  const reading = held.text();
  await bodyArrived;
  waitBody.abort('body-stop');
  await grab('abort body text', async () => {
    try {
      await reading;
      return 'resolved';
    } catch (err) {
      return err === 'body-stop' ? 'body-stop' : reasonOf(err);
    }
  });

  for (const method of ['json', 'arrayBuffer', 'blob', 'bytes']) {
    arm();
    const ac = new AbortController();
    const res = await fetch(base + '/hold-body', { signal: ac.signal });
    await bodyArrived;
    const pending = res[method]();
    ac.abort();
    await grab('abort body ' + method, async () => {
      try {
        await pending;
        return 'resolved';
      } catch (err) {
        return reasonOf(err);
      }
    });
  }

  {
    arm();
    const ac = new AbortController();
    const res = await fetch(base + '/hold-body', { signal: ac.signal });
    await bodyArrived;
    const reader = res.body.getReader();
    // The first chunk is taken, so this read has to wait.
    await reader.read();
    const pending = reader.read();
    ac.abort('reader');
    await grab('abort reader', async () => {
      try {
        await pending;
        return 'resolved';
      } catch (err) {
        return err === 'reader' ? 'reader' : reasonOf(err);
      }
    });
  }
  {
    arm();
    const ac = new AbortController();
    const res = await fetch(base + '/hold-body', { signal: ac.signal });
    await bodyArrived;
    ac.abort('iter');
    await grab('abort iterate', async () => {
      try {
        for await (const chunk of res.body) return 'chunk ' + chunk.byteLength;
        return 'done';
      } catch (err) {
        return err === 'iter' ? 'iter' : reasonOf(err);
      }
    });
  }

  for (const path of ['/gzip', '/x-gzip', '/deflate', '/deflate-raw', '/br', '/zstd', '/multi']) {
    await grab('decode ' + path, async () => {
      const res = await fetch(base + path);
      const text = await res.text();
      return [res.status, res.headers.get('content-encoding'), text];
    });
  }
  await grab('decode unknown', async () => {
    const res = await fetch(base + '/unknown');
    return [res.headers.get('content-encoding'), Buffer.from(await res.arrayBuffer()).toString()];
  });
  await grab('decode corrupt', async () => {
    const res = await fetch(base + '/corrupt');
    try {
      await res.bytes();
      return 'read';
    } catch (err) {
      return showError(err);
    }
  });
  await grab('decode head', async () => {
    const res = await fetch(base + '/head', { method: 'HEAD' });
    return [res.status, res.headers.get('content-encoding'), res.body, await res.text()];
  });
  await grab('decode 204', async () => {
    const res = await fetch(base + '/empty');
    return [res.status, res.body, await res.text()];
  });
  await grab('decode many', async () => {
    await fetch(base + '/many');
    return 'resolved';
  });

  await grab('headers default', async () => {
    seen.length = 0;
    await (await fetch(base + '/plain')).text();
    return seen[0];
  });
  await grab('headers caller', async () => {
    seen.length = 0;
    await (await fetch(base + '/plain', { headers: { accept: 'text/plain', 'user-agent': 'mine', 'accept-encoding': 'identity' } })).text();
    return seen[0];
  });
  await grab('headers redirect', async () => {
    seen.length = 0;
    const res = await fetch(base + '/redir');
    await res.text();
    return [res.redirected, seen.join(' || ')];
  });

  await close(server);
  console.log(lines.join('\n'));
}

main().catch((err) => {
  console.log('probe failed ' + (err && err.stack || err));
});
