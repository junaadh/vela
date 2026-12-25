// A FileHandle and WebAssembly's objects in a message, and what cannot be read there.
const fs = require('fs').promises;
const { once } = require('events');
const { MessageChannel } = require('worker_threads');
const t = (n, f) => { try { console.log(n, f()); } catch (e) { console.log(n, e.name, e.code, e.message); } };
(async () => {
  const fh = await fs.open(__filename);
  const { port1, port2 } = new MessageChannel();
  t('not listed', () => port1.postMessage(fh));
  port1.postMessage(fh, [fh]);
  console.log(fh.fd);
  const [moved] = await once(port2, 'message');
  console.log(moved.constructor.name, (await moved.readFile('utf8')).slice(0, 14));
  await moved.close();
  await fh.readFile().catch((e) => console.log(e.code, e.message));
  const other = await fs.open(__filename);
  const kTransfer = Object.getOwnPropertySymbols(Object.getPrototypeOf(other)).find((s) => s.description === 'messaging_transfer_symbol');
  other[kTransfer] = () => ({ data: 'x', deserializeInfo: 'net:NotARealTransferable' });
  port1.postMessage(other, [other]);
  // A port with no 'message' listener does not keep the program running.
  port2.on('message', () => {});
  const [error] = await once(port2, 'messageerror');
  console.log(error.message);
  port2.close();

  const module = new WebAssembly.Module(new Uint8Array([0, 97, 115, 109, 1, 0, 0, 0]));
  t('module', () => structuredClone(module) instanceof WebAssembly.Module);
  t('instance', () => structuredClone(new WebAssembly.Instance(module)));
  t('memory', () => structuredClone({ m: new WebAssembly.Memory({ initial: 1 }) }));
  t('table', () => structuredClone(new WebAssembly.Table({ element: 'anyfunc', initial: 1 })));
  t('global', () => structuredClone(new WebAssembly.Global({ value: 'i32' }, 1)));
  t('tag', () => structuredClone(new WebAssembly.Tag({ parameters: [] })));
  t('shared', () => structuredClone(new WebAssembly.Memory({ initial: 1, maximum: 2, shared: true })).buffer.byteLength);
  t('inherits', () => Object.keys(structuredClone(Object.create(WebAssembly.Memory.prototype))));

  // A port in another context gets no object of Node's own, and lets go of the file.
  const { port1: here, port2: there } = new MessageChannel();
  const far = require('worker_threads').moveMessagePortToContext(there, require('vm').createContext());
  const lost = new Promise((resolve) => { far.onmessageerror = resolve; });
  const rest = new Promise((resolve) => { far.onmessage = resolve; });
  far.start();
  const third = await fs.open(__filename);
  const { fd } = third;
  here.postMessage(third, [third]);
  here.postMessage('next');
  const refused = await lost;
  console.log(refused.type, refused.data.name, refused.data.code, refused.data.message);
  t('closed', () => require('fs').fstatSync(fd));
  console.log((await rest).data);
  here.close();
})();
