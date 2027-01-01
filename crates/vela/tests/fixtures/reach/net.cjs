const net = require('node:net');
const dns = require('node:dns');
const server = net.createServer((socket) => socket.pipe(socket));
server.listen(0, '127.0.0.1', () => {
  const client = net.connect(server.address().port, '127.0.0.1', () => client.end('echo'));
  client.setEncoding('utf8');
  client.on('data', (data) => console.log(data, net.isIP('::1')));
  client.on('close', () => server.close());
});
dns.lookup('localhost', { family: 4 }, (error, address) => console.log(error ?? address));
