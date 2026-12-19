import { createServer, connect } from 'node:net';
import { createSocket } from 'node:dgram';

const timeout = setTimeout(() => { throw new Error("socket test timed out"); }, 10000);
const server = createServer(socket => {
  socket.once('data', chunk => socket.end(chunk));
});
server.listen(0, '127.0.0.1', () => {
  const client = connect(server.address().port, '127.0.0.1', () => client.write('tcp'));
  client.once('data', chunk => {
    console.log(chunk.toString());
    client.destroy();
    server.close();
    roundTrip(1, 0);
  });
});

function roundTrip(n, port) {
  const socket = createSocket('udp4');
  const client = createSocket('udp4');
  socket.once('message', (chunk, peer) => {
    socket.send(chunk, peer.port, peer.address);
  });
  client.once('message', chunk => {
    console.log(chunk.toString());
    client.close();
    const bound = socket.address().port;
    // The server has another receive pending when we close and reuse its port.
    socket.close(() => {
      if (n === 1) roundTrip(2, bound);
      else clearTimeout(timeout);
    });
  });
  socket.bind(port, '127.0.0.1', () => {
    client.send(Buffer.from('udp' + n), socket.address().port, '127.0.0.1');
  });
}
