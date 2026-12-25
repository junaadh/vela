// What a PerformanceObserver is told of sessions whose sockets went away while nothing was written.
const http2 = require('http2');
const { PerformanceObserver } = require('perf_hooks');
(async () => {
  const lines = [];
  let seen;
  const all = new Promise((resolve) => { seen = resolve; });
  const observer = new PerformanceObserver((list) => {
    for (const { name, detail } of list.getEntries()) {
      if (name === 'Http2Session') lines.push(`${detail.type} received ${detail.framesReceived} sent ${detail.framesSent} streams ${detail.streamCount}`);
    }
    if (lines.length === 2) seen();
  });
  observer.observe({ type: 'http2' });
  const server = http2.createServer((request, response) => response.end('ok'));
  await new Promise((resolve) => server.listen(0, resolve));
  const client = http2.connect(`http://localhost:${server.address().port}`);
  client.on('error', () => {});
  server.on('session', (session) => { server.last = session; });
  await new Promise((resolve) => client.request().resume().on('close', resolve));
  await new Promise((resolve) => client.ping(resolve));
  server.last.socket.destroy();
  client.socket.destroy();
  await all;
  observer.disconnect();
  server.close();
  console.log(lines.sort().join(', '));
})();
