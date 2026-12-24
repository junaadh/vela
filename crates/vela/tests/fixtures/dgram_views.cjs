// What bind and send take beside a port and a Buffer.
const dgram = require('node:dgram');
const bytes = new Uint8Array([104, 105, 33, 63]);
const cases = [
  ['strings', ['foo', 'bar', 'baz']],
  ['Int8Array', new Int8Array(bytes)],
  ['part of a Uint16Array', new Uint16Array(new Uint8Array([120, 120, 111, 107]).buffer, 2, 1)],
  ['DataView', new DataView(bytes.buffer, 1, 2)],
  ['mixed list', ['a', bytes, new DataView(bytes.buffer, 2), Buffer.from('z')]],
  ['empty list', []],
];
const socket = dgram.createSocket('udp4');
let at = 0;
const next = () => {
  if (at === cases.length) return socket.close(() => console.log('closed'));
  const [, value] = cases[at];
  socket.send(value, socket.address().port, 'localhost', (error, sent) => console.log('sent', error, sent));
};
socket.on('message', (message, info) => {
  console.log(cases[at++][0], JSON.stringify(message.toString()), info.size);
  setImmediate(next);
});
socket.bind(function () {
  console.log(this === socket, socket.address().port > 0);
  next();
});
