// Flags: --experimental-web-worker
// The browsers' `Worker`: its scope, messages, errors, and what it refuses.
const { pathToFileURL } = require('url');
const base = pathToFileURL(__dirname + '/');
const once = (worker) => new Promise((resolve) => {
  worker.onmessage = ({ data, ports, constructor: { name } }) => { resolve([name, data, ports.length]); worker.terminate(); };
  worker.onerror = (event) => { event.preventDefault(); resolve([event.constructor.name, event.message, event.error?.name]); worker.terminate(); };
});
const data = (source, options) => new Worker(`data:text/javascript,${encodeURIComponent(source)}`, options);

(async () => {
  console.log(typeof Worker, Object.getOwnPropertyNames(Worker.prototype), Object.prototype.toString.call(Worker.prototype));
  for (const args of [[], ['http://a/b.js'], ['https://['], ['x.js', { type: 'other' }], ['x.js', 1]]) {
    try {
      new Worker(...args);
    } catch (e) {
      console.log(e.name, e.code, e.message.replace(/ \S*x\.js/, ' x.js'));
    }
  }
  console.log(await once(new Worker(new URL('classic.mjs', base), { name: 'one' })));
  console.log(await once(new Worker(new URL('module.cjs', base), { type: 'module' })));
  console.log(await once(data('throw new RangeError("no")')));
  console.log(await once(data('null.x', { type: 'module' })));
  console.log(await once(new Worker('data:text/plain,1')));

  const url = URL.createObjectURL(new Blob(['importScripts("data:text/javascript,var got = 7"); postMessage([got, location.href === self.location + ""])']));
  console.log(await once(new Worker(url)));

  const echo = data('onmessage = ({ data, ports }) => { ports[0].postMessage(data.byteLength); postMessage(data, [data]); }');
  const { port1, port2 } = new MessageChannel();
  const buffer = new ArrayBuffer(16);
  const answers = Promise.all([new Promise((resolve) => { port1.onmessage = ({ data }) => { resolve(data); port1.close(); }; }), once(echo)]);
  echo.postMessage(buffer, [buffer, port2]);
  console.log(buffer.byteLength, await answers);
})();
