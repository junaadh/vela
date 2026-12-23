// `close` says whether there was an error, and a server hears of a client that went away.
const http = require('node:http');
const net = require('node:net');
const log = (...a) => console.log(...a);
const closes = []; let first = false;
const server = net.createServer((s) => { s.on('error', () => {}); s.on('close', (h) => { if (!first) { first = true; closes.push(h); } }); s.write('x'); s.resume(); });
server.listen(0, '127.0.0.1', () => {
  const port = server.address().port;
  const a = net.connect(port, '127.0.0.1');
  a.once('data', () => a.end());
  a.on('close', (...args) => {
    log('ended', args);
    const b = net.connect(port, '127.0.0.1');
    b.on('error', (e) => log('error', e.message));
    b.once('data', () => b.destroy(new Error('mine')));
    b.on('close', (...args) => {
      log('destroyed', args, b.destroyed, b.closed, b._writableState.closeEmitted);
      const c = new net.Socket();
      c.on('close', (...args) => {
        log('never connected', args);
        const d = net.connect(port, '127.0.0.1');
        d.destroy();
        d.on('close', (...args) => { log('while connecting', args);
          const e = net.connect(1, '127.0.0.1');
          e.on('error', (x) => log(x.code));
          e.on('close', (...args) => { log('refused', args); server.close(() => { log('closed', closes); gone(); }); });
        });
      });
      c.destroy();
    });
  });
});

function gone() {
  const server = http.createServer((req, res) => {
    req.socket.on('error', (e) => log('socket error', e.code === 'EPIPE' || e.code === 'ECONNRESET'));
    req.socket.on('close', (h) => { log('socket close', h); server.close(); });
    res.on('error', (e) => log('response error', e.code));
    res.on('close', () => log('response close', res.writableFinished));
    res.end(Buffer.alloc(64 * 1024 * 1024, 1));
  });
  server.on('clientError', () => log('clientError'));
  server.listen(0, '127.0.0.1', async () => {
    const response = await fetch('http://127.0.0.1:' + server.address().port);
    await new Promise((resolve) => setTimeout(resolve, 200));
    await response.body.cancel();
  });
}
