'use strict';
// Sockets and servers of node:net: what each end sees, in its own order.
const net = require('node:net');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { once } = require('node:events');

const lines = [];
const log = (...parts) => lines.push(parts.map(String).join(' '));
const listen = async (server, ...args) => {
  server.listen(...args);
  await once(server, 'listening');
  return server.address();
};
// `once` would reject for an error.
const gone = (socket) => new Promise((resolve) => socket.on('close', (failed) => resolve(failed)));
const closed = (server) => new Promise((resolve) => server.close(resolve));

async function echo() {
  const there = [];
  const server = net.createServer((socket) => {
    there.push('open ' + socket.readyState + ' ' + socket.remoteFamily);
    socket.on('data', (data) => { there.push('data ' + data); socket.write('echo ' + data); });
    socket.on('end', () => there.push('end'));
    socket.on('close', (failed) => there.push('close ' + failed + ' ' + socket.bytesRead + ' ' + socket.bytesWritten));
  });
  const { port, address, family } = await listen(server, 0, '127.0.0.1');
  log('address', address, family, typeof port);
  const socket = net.connect(port, '127.0.0.1');
  log(socket.connecting, socket.pending, socket.readyState, socket.remoteAddress, JSON.stringify(socket.address()));
  for (const name of ['lookup', 'connectionAttempt', 'connect', 'ready', 'end', 'finish', 'close']) {
    socket.on(name, (...args) => log(name, args.map((arg) => arg === port ? 'port' : arg).join()));
  }
  await once(socket, 'connect');
  log(socket.readyState, socket.localAddress, socket.localFamily, socket.remotePort === port, socket.autoSelectFamilyAttemptedAddresses);
  socket.write('héllo');
  log((await once(socket, 'data')).toString());
  socket.end('bye', 'latin1');
  log((await once(socket, 'data')).toString());
  await once(socket, 'close');
  log(socket.bytesRead, socket.bytesWritten, socket.destroyed, socket.readyState, socket.remoteAddress);
  await closed(server);
  log(there.join('; '), server.listening);
}

// More than a kernel buffer, in one piece and in many: nothing is lost or moved.
async function large(where) {
  const pieces = [];
  for (let i = 0; i < 40; i++) pieces.push(Buffer.alloc(30011, i + 1));
  const whole = Buffer.concat(pieces);
  const server = net.createServer((socket) => {
    socket.cork();
    for (const piece of pieces) socket.write(piece);
    socket.uncork();
    socket.write('é'.repeat(200000));
    socket.write('ü'.repeat(200000), 'latin1');
    socket.end(whole);
  });
  await listen(server, where);
  const socket = net.connect(typeof where === 'string' ? where : server.address().port);
  const got = [];
  socket.on('data', (data) => {
    got.push(data);
    if (got.length % 7 === 0) { socket.pause(); setImmediate(() => socket.resume()); }
  });
  await once(socket, 'close');
  const all = Buffer.concat(got);
  const text = whole.length;
  log('large', all.length, all.subarray(0, text).equals(whole),
      all.subarray(text, text + 400000).toString() === 'é'.repeat(200000),
      all.subarray(text + 400000, text + 600000).toString('latin1') === 'ü'.repeat(200000),
      all.subarray(text + 600000).equals(whole));
  await closed(server);
}

async function failures() {
  const free = net.createServer();
  const { port } = await listen(free, 0, '127.0.0.1');
  await closed(free);
  const show = (error) => log(error.name, error.message.replaceAll(port, 'port'), error.code, error.errno === -os.constants.errno[error.code], error.syscall,
                              error.address, error.port === port, Object.keys(error).join());
  const refused = net.connect(port, '127.0.0.1');
  show((await once(refused, 'error'))[0]);
  log('close', await gone(refused));
  const none = net.connect('/nowhere/at/all');
  show((await once(none, 'error'))[0]);
  const server = net.createServer();
  const taken = await listen(server, 0, '127.0.0.1');
  const second = net.createServer().listen(taken.port, '127.0.0.1');
  const [error] = await once(second, 'error');
  log(error.message.replace(/\d+$/, 'port'), error.code, error.syscall, second.listening);
  for (const attempt of [
    () => net.connect(65536), () => net.connect({}), () => server.listen(1), () => net.connect({ port: 1, localAddress: 'x' }),
    () => new net.Socket({ fd: -1 }), () => net.createServer(1), () => new net.Socket().connect(),
    () => net.connect({ port: 1, host: '::1', family: 9 }), () => net.createServer().listen({ port: -1 }),
    () => net.createServer().listen({ host: 'x' }), () => new net.Socket().setTimeout('1'),
  ]) {
    try { attempt().on?.('error', (error) => log('later', error.code)).destroy?.(); log('no error'); } catch (error) { log(error.name, error.code, error.message); }
  }
  await closed(server);
  log(await new Promise((resolve) => server.close((error) => resolve(error.code + ' ' + error.message))));
}

async function details() {
  let accepted;
  let ends = 0;
  const server = net.createServer({ allowHalfOpen: true, highWaterMark: 1000 }, (socket) => {
    accepted = socket;
    socket.on('error', (error) => log('there', error.message));
    socket.on('data', () => {});
    socket.on('end', () => { ends++; log('there half open', socket.writable, socket.readyState); socket.end('late'); });
  });
  const { port } = await listen(server, { port: 0, host: '127.0.0.1' });
  const half = net.connect(port, '127.0.0.1').end('x');
  log(String((await once(half, 'data'))[0]));
  await once(half, 'close');
  // One buffer for all that comes.
  const seen = [];
  const memory = Buffer.alloc(8);
  const reads = net.connect({ port, host: '127.0.0.1', onread: { buffer: memory, callback(size, buffer) {
    seen.push(buffer === memory ? buffer.toString('latin1', 0, size) : 'another');
    return true;
  } } });
  await once(reads, 'connect');
  reads.end();
  await once(reads, 'close');
  log('onread', seen.join('|'), reads.bytesRead);
  const reset = net.connect(port, '127.0.0.1');
  await once(reset, 'connect');
  reset.write('x');
  while (accepted.bytesRead !== 1 || accepted.destroyed) await new Promise(setImmediate);
  const over = gone(accepted);
  log(reset.resetAndDestroy() === reset);
  log('reset close', await gone(reset), await over);
  const aborter = new AbortController();
  const aborted = net.connect({ port, host: '127.0.0.1', signal: aborter.signal });
  aborter.abort();
  log((await once(aborted, 'error'))[0].name);
  const blockList = new net.BlockList();
  blockList.addSubnet('127.0.0.0', 8);
  const [blocked] = await once(net.connect({ port, host: '127.0.0.1', blockList }), 'error');
  log(blocked.code, blocked.message);
  const before = ends;
  const idle = net.connect(port, '127.0.0.1');
  idle.setTimeout(20, () => { log('timeout', idle.timeout); idle.destroy(); });
  await once(idle, 'close');
  // The other side sees the end in a turn of its own, before or after this one's close.
  while (ends === before) await new Promise(setImmediate);
  log(idle.setNoDelay() === idle, idle.setKeepAlive(true, 10) === idle, idle.ref() === idle, idle.unref() === idle);
  idle.write('x', (error) => log('write', error.code));
  await new Promise(setImmediate);
  server.maxConnections = 0;
  const dropped = once(server, 'drop');
  const refused = net.connect(port, '127.0.0.1').on('error', () => {});
  log(Object.keys((await dropped)[0]).join());
  await gone(refused);
  accepted.destroy();
  await closed(server);
}

async function names() {
  const server = net.createServer((socket) => socket.end('ok'));
  const { port } = await listen(server, 0, '127.0.0.1');
  const lookup = (host, options, callback) => {
    log('lookup', host, JSON.stringify(options));
    callback(null, [{ address: '::1', family: 6 }, { address: '127.0.0.1', family: 4 }]);
  };
  const socket = net.connect({ port, host: 'some.name', lookup });
  const over = gone(socket);
  socket.on('lookup', (error, address, family, host) => log(error, address, family, host));
  socket.on('connectionAttempt', (address, _, family) => log('attempt', address, family));
  socket.on('connectionAttemptFailed', (address, _, family, error) => log('failed', address, family, error.code));
  socket.resume();
  await over;
  log(socket.autoSelectFamilyAttemptedAddresses.map((address) => address.replace(port, 'port')).join());
  await closed(server);
  const all = net.connect({ port, host: 'some.name', lookup });
  const [error] = await once(all, 'error');
  log(error.name, error.code, error.errors.map((one) => one.message.replaceAll(port, 'port')).join('; '));
}

(async () => {
  await echo();
  await large(0);
  await large(path.join(fs.realpathSync(os.tmpdir()), 'vela-net-' + process.pid));
  await failures();
  await details();
  await names();
  console.log(lines.join('\n'));
})();
