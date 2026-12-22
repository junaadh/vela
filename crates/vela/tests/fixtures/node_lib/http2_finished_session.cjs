// What a stream still sends once its session has finished goes nowhere, without an error.
const http2 = require('http2');
const log = [];
const server = http2.createServer((req, res) => { req.on('error', () => {}); res.writeHead(400); res.end('no'); });
server.listen(0, () => {
  const client = http2.connect('http://localhost:' + server.address().port);
  client.on('error', (error) => log.push('session ' + error.code));
  const req = client.request({ ':method': 'POST' });
  req.on('error', (error) => log.push('stream ' + error.code));
  req.on('close', () => log.push('stream closed'));
  client.on('close', () => { log.push('session closed'); server.close(() => console.log(log.sort().join('\n'))); });
  req.on('response', (headers) => {
    log.push('status ' + headers[':status']);
    client.destroy();
    log.push('destroyed ' + client.destroyed);
    req.write('late');
    req.end('later');
  });
  req.resume();
});
