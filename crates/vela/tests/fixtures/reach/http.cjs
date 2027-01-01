const http = require('node:http');
const server = http.createServer((request, response) => {
  let body = '';
  request.on('data', (chunk) => { body += chunk; });
  request.on('end', () => { response.writeHead(200, { 'content-type': 'text/plain' }); response.end(request.method + ' ' + body); });
});
server.listen(0, '127.0.0.1', () => {
  const sent = http.request({ port: server.address().port, host: '127.0.0.1', method: 'POST' }, (response) => {
    let text = '';
    response.on('data', (chunk) => { text += chunk; });
    response.on('end', () => { console.log(response.statusCode, text); server.close(); });
  });
  sent.end('ping');
});
