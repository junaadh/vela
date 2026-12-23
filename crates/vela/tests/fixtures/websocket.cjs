// A WebSocket against a small server of its own, so that no package is needed.
const http = require('node:http');
const zlib = require('node:zlib');
const { createHash } = require('node:crypto');

const attempt = (f) => { try { return f(); } catch (e) { return [e.constructor.name, e.name, e.code, e.message]; } };
const frame = (first, body = Buffer.alloc(0)) => {
  let size = Buffer.from([body.length]);
  if (body.length > 125) { size = Buffer.alloc(3); size[0] = 126; size.writeUInt16BE(Math.min(body.length, 65535), 1); }
  if (body.length > 65535) { size = Buffer.alloc(9); size[0] = 127; size.writeUInt32BE(body.length, 5); }
  return Buffer.concat([Buffer.from([first]), size, body]);
};

// What the server does when a client connects to a path.
const starts = {
  '/fragments': (s) => {
    for (const [first, text] of [[0x01, 'one '], [0x89, 'p'], [0x00, 'two '], [0x80, 'three']]) s.write(frame(first, Buffer.from(text)));
  },
  '/deflate': (s) => {
    const deflate = zlib.createDeflateRaw();
    const parts = [];
    deflate.on('data', (d) => parts.push(d));
    deflate.write('deflated '.repeat(50));
    deflate.flush(zlib.constants.Z_SYNC_FLUSH, () => {
      const body = Buffer.concat(parts).subarray(0, -4);
      s.write(frame(0x41, body.subarray(0, 5)));
      s.write(frame(0x80, body.subarray(5)));
    });
  },
  '/bom': (s) => s.write(frame(0x81, Buffer.from([0xef, 0xbb, 0xbf, 0x6d]))),
  '/split': (s) => {
    const all = Buffer.concat([frame(0x81, Buffer.from('a'.repeat(300))), frame(0x82, Buffer.from([1, 2]))]);
    let i = 0;
    const next = () => { if (i < all.length) { s.write(all.subarray(i, i += 101)); setTimeout(next, 2); } };
    next();
  },
  '/masked': (s) => s.write(Buffer.from([0x81, 0x81, 1, 2, 3, 4, 5])),
  '/rsv': (s) => s.write(frame(0xa1, Buffer.from('x'))),
  '/continuation': (s) => s.write(frame(0x80, Buffer.from('x'))),
  '/utf8': (s) => s.write(frame(0x81, Buffer.from([0xff, 0xfe]))),
  '/close': (s) => s.write(frame(0x88, Buffer.concat([Buffer.from([0x0f, 0xa0]), Buffer.from('bye')]))),
  '/close-empty': (s) => s.write(frame(0x88)),
  '/close-bad': (s) => s.write(frame(0x88, Buffer.from([0x03, 0xec]))),
  '/end': (s) => s.end(),
};

const server = http.createServer((request, response) => response.end('no'));
server.on('upgrade', (request, socket) => {
  const { url, headers } = request;
  if (url === '/headers') {
    const shown = request.rawHeaders.map((h, i) => (i % 2 && /^(host|sec-websocket-key)$/.test(request.rawHeaders[i - 1]) ? '*' : h));
    console.log(url, request.method, JSON.stringify(shown));
  }
  const key = url === '/accept' ? 'x' : createHash('sha1').update(headers['sec-websocket-key'] + '258EAFA5-E914-47DA-95CA-C5AB0DC85B11').digest('base64');
  const wanted = headers['sec-websocket-protocol']?.split(', ').at(-1);
  const lines = ['HTTP/1.1 101 Switching Protocols', 'Upgrade: websocket', 'Connection: Upgrade', 'Sec-WebSocket-Accept: ' + key];
  if (url === '/deflate') lines.push('Sec-WebSocket-Extensions: permessage-deflate');
  if (wanted && url !== '/no-protocol') lines.push('Sec-WebSocket-Protocol: ' + (url === '/other-protocol' ? 'q' : wanted));
  socket.write(lines.join('\r\n') + '\r\n\r\n');
  starts[url]?.(socket);
  let data = Buffer.alloc(0);
  socket.on('error', () => {});
  socket.on('data', (chunk) => {
    data = Buffer.concat([data, chunk]);
    for (;;) {
      if (data.length < 2) return;
      let length = data[1] & 127;
      let at = 2;
      if (length === 126) { length = data.readUInt16BE(2); at = 4; } else if (length === 127) { length = data.readUInt32BE(6); at = 10; }
      if (data.length < at + 4 + length) return;
      const mask = data.subarray(at, at + 4);
      const body = Buffer.from(data.subarray(at + 4, at + 4 + length)).map((b, i) => b ^ mask[i & 3]);
      const first = data[0];
      data = data.subarray(at + 4 + length);
      if ((first & 15) >= 8) console.log('server got', first & 15, body.toString('hex'));
      if ((first & 15) === 8) {
        if (!url.startsWith('/close')) socket.write(frame(0x88, body));
        socket.end();
        return;
      }
      if ((first & 15) < 8) socket.write(frame(first, body));
    }
  });
});

const show = (data) => {
  if (typeof data === 'string') return data.length > 40 ? data.length + ':' + data.slice(0, 12) : JSON.stringify([...data].map((c) => c.codePointAt(0)));
  if (data instanceof Blob) return 'Blob ' + data.size + ' ' + JSON.stringify(data.type);
  return data.constructor.name + ' ' + data.byteLength + ' ' + new Uint8Array(data.slice(0, 4));
};
const run = (url, options, act) => new Promise((done) => {
  const ws = new WebSocket(url, options);
  const name = new URL(url).pathname;
  let n = 0;
  ws.onopen = (e) => {
    console.log(name, e.constructor.name, e.type, ws.readyState, JSON.stringify([ws.protocol, ws.extensions]));
    act?.open?.(ws);
  };
  ws.onmessage = (e) => {
    console.log(name, e.constructor.name, show(e.data), e.origin.replace(/\d+$/, ''), e.lastEventId === '', e.source, e.ports.length);
    if (act?.message) act.message(ws, ++n); else ws.close();
  };
  ws.onerror = (e) => console.log(name, e.constructor.name, JSON.stringify([e.message, e.filename, e.lineno, e.colno]), String(e.error), ws.readyState);
  ws.onclose = (e) => {
    console.log(name, e.constructor.name, e.code, JSON.stringify(e.reason), e.wasClean, ws.readyState);
    done();
  };
});

server.listen(0, '127.0.0.1', async () => {
  const base = 'ws://127.0.0.1:' + server.address().port;
  const names = (o) => Reflect.ownKeys(o).map((k) => {
    const d = Object.getOwnPropertyDescriptor(o, k);
    return String(k) + [d.writable, d.enumerable, d.configurable].map(Number).join('') + (d.get ? 'g' : '') + (d.set ? 's' : '');
  }).join(' ');
  console.log(names(WebSocket.prototype));
  console.log(names(WebSocket).split(' ').sort().join(' '), WebSocket.length, WebSocket.name);
  for (const args of [[], ['nope'], ['ftp://a'], ['ws://a#b'], ['ws://a#'], [Symbol('s')], ['ws://a', ['x', 'X']], ['ws://a', 'a b'],
    ['ws://a', ['']], ['ws://a', [Symbol('p')]], ['ws://a', Symbol('p')]]) {
    console.log(args.length, attempt(() => new WebSocket(...args)));
  }
  console.log(attempt(() => WebSocket.prototype.url), attempt(() => WebSocket.prototype.close.call({})), attempt(() => { WebSocket.prototype.onopen = 1; }));

  await run(base + '/headers', { protocols: ['a', 'b'], headers: { 'X-Test': 'yes', 'User-Agent': 'me' } }, {
    open(ws) {
      for (const f of [() => ws.send(), () => ws.send(Symbol('q')), () => ws.close(5), () => ws.close(1001), () => ws.close(3000, 'x'.repeat(124)), () => structuredClone(ws)]) console.log(attempt(f));
      const object = {};
      ws.onmessage = 5;
      console.log(ws.onmessage);
      ws.onmessage = object;
      console.log(ws.onmessage === object);
      ws.onmessage = null;
      console.log(ws.binaryType, (ws.binaryType = 'arraybuffer', ws.binaryType), (ws.binaryType = 'x', ws.binaryType));
      ws.close(3000.4, 'done');
      console.log(ws.readyState);
      ws.close();
      ws.send('late');
    },
  });
  const messages = ['hi', '', 'z'.repeat(126), String.fromCodePoint(0xe9, 0x1f600, 0xd800), 'big'.repeat(30000), Uint8Array.of(1, 2, 3), Uint8Array.of(1, 2, 3, 4).buffer,
    new DataView(Uint8Array.of(5, 6, 7).buffer, 1), new Blob(['blob']), 'after', 12, null];
  for (const type of ['blob', 'arraybuffer']) {
    await run(base + '/echo', undefined, {
      open(ws) {
        ws.binaryType = type;
        for (const m of messages) ws.send(m);
        console.log('buffered', ws.bufferedAmount > 0);
      },
      message(ws, n) {
        if (n === messages.length) { console.log('buffered', ws.bufferedAmount); ws.close(1000); }
      },
    });
  }
  await run(base + '/split', [], { message(ws, n) { if (n === 2) ws.close(); } });
  for (const path of ['/fragments', '/deflate', '/bom', '/masked', '/rsv', '/continuation', '/utf8', '/close', '/close-empty', '/close-bad', '/end', '/accept']) await run(base + path);
  await run(base + '/no-protocol', 'a');
  await run(base + '/other-protocol', 'a');
  await new Promise((done) => {
    const ws = new WebSocket(base + '/at-once');
    console.log(attempt(() => ws.send('x')));
    ws.onerror = (e) => console.log('at-once', e.type);
    ws.onclose = (e) => { console.log('at-once', e.code, ws.readyState); setTimeout(done, 20); };
    ws.close();
    console.log(ws.readyState);
  });
  server.removeAllListeners('upgrade');
  await run(base + '/not-upgraded');
  await run('ws://127.0.0.1:1/refused');
  process.exit();
});
