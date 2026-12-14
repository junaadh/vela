import { createServer } from 'node:http';
import { Socket } from 'node:net';

// Feed a split request and the first protocol bytes without binding a port.
const socket = new Socket();
const server = createServer(() => { throw new Error('unexpected HTTP request'); });
const log = [];
server.on('upgrade', (req, stream, head) => {
  log.push(req.upgrade, stream === socket, head.toString(), stream.listenerCount('data'));
  stream.on('data', chunk => log.push(chunk.toString()));
});
server.emit('connection', socket);
socket.emit('data', Buffer.from('GET / HTTP/1.1\r\nConnection: keep-alive, Up'));
socket.emit('data', Buffer.from('grade\r\nUpgrade: websocket\r\n\r\nfirst'));
socket.emit('data', Buffer.from('second'));
log.join('|');
