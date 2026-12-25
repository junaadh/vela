'use strict';
// What `uvMetricsInfo` counts of sockets: each read is an event of the loop.
const net = require('net');
const { performance } = require('perf_hooks');

const ROUNDS = 100;
const server = net.createServer((socket) => socket.pipe(socket));
server.listen(0, '127.0.0.1', () => {
  const client = net.connect(server.address().port, '127.0.0.1');
  const before = performance.nodeTiming.uvMetricsInfo;
  let left = ROUNDS;
  client.on('data', () => {
    if (--left > 0) return client.write('x');
    const after = performance.nodeTiming.uvMetricsInfo;
    const events = after.events - before.events;
    console.log('two reads a round', events >= 2 * ROUNDS, events < 3 * ROUNDS);
    console.log('waiting are some of them', after.eventsWaiting <= after.events);
    client.end();
    server.close();
  });
  client.write('x');
});
