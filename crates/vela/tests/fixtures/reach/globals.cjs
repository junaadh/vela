const http = require('node:http');
const loose = (function () {
  return this;
})();
for (const name of ['Blob', 'URLPattern']) typeof loose[name];
console.log(Object.keys({ ...http }).includes('WebSocket'), typeof new TextDecoder(), typeof performance.now(), typeof process.binding('constants'));
