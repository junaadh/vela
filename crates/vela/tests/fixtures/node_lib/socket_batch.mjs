import net from 'node:net';

let order = '';
let count = 0;
const server = net.createServer(socket => {
  const parts = [];
  socket.on('data', data => parts.push(data));
  socket.on('end', () => {
    console.log(Buffer.concat(parts).toString(), order, count);
    server.close();
  });
});
server.listen(0, '127.0.0.1', () => {
  const client = net.connect(server.address().port, '127.0.0.1', () => {
    const writev = client._writev;
    client._writev = function(chunks, cb) {
      count = chunks.length;
      writev.call(this, chunks, cb);
    };
    client.cork();
    client.write('61', 'hex', () => order += '1');
    client.write(Buffer.from('bc'), () => order += '2');
    client.write('é', () => order += '3');
    client.uncork();
    client.end();
  });
});
