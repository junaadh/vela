// structuredClone of Blob, File, DOMException, CryptoKey and MessagePort.
const util = require('util');
const { receiveMessageOnPort, MessageChannel, MessagePort } = require('worker_threads');
const show = (v) => util.inspect(v, { breakLength: Infinity });
const run = (n, f) => {
  try { const r = f(); console.log(n, r === undefined ? '' : show(r)); }
  catch (e) { console.log(n, '!', e.constructor.name, e.name, e.message, e.code ?? ''); }
};
const sc = structuredClone;
const got = (port) => receiveMessageOnPort(port)?.message;

run('blob', () => { const b = new Blob(['ab'], { type: 'a/b' }); b.x = 1; const c = sc(b); return [c === b, c instanceof Blob, c.constructor.name, c.size, c.type, c.x]; });
run('blob twice', () => { const b = new Blob(['ab']); const c = sc({ a: b, b }); return c.a === c.b; });
run('blob slice', () => sc(new Blob(['abcd']).slice(1, 3, 'c/d')));
run('file', () => { const f = new File(['ab'], 'n', { type: 'a/b', lastModified: 5 }); const c = sc(f); return [c instanceof File, c.name, c.lastModified, c.size, c.type]; });
run('blob subclass', () => { class B extends Blob { y = 1; } const c = sc(new B(['x'])); return [c.constructor.name, c.size, c.y]; });
run('blob proto', () => sc(Blob.prototype));
run('inherits blob', () => sc(Object.create(new Blob(['x']))));
run('dom', () => { const e = new DOMException('m', 'AbortError'); e.x = 1; const c = sc(e); return [c === e, c instanceof DOMException, c instanceof Error, c.name, c.message, c.code, c.stack === e.stack, c.x, Object.keys(c)]; });
run('dom cause', () => { const c = sc(new DOMException('m', { name: 'X', cause: { a: new Date(0) } })); return [c.cause, Object.getOwnPropertyDescriptor(c, 'cause')?.enumerable, Object.hasOwn(c, 'cause')]; });
run('dom cause fn', () => sc(new DOMException('m', { cause: () => 1 })).message);
run('dom no cause', () => Object.hasOwn(sc(new DOMException()), 'cause'));
run('dom subclass', () => { class D extends DOMException { y = 1; } const c = sc(new D('m', 'n')); return [c.constructor.name, c.name, c.message, c.y]; });
run('port not listed', () => { const { port1 } = new MessageChannel(); return sc(port1); });
run('port nested not listed', () => { const { port1 } = new MessageChannel(); return sc({ p: port1 }); });
run('port transfer', () => {
  const { port1, port2 } = new MessageChannel();
  const c = sc(port1, { transfer: [port1] });
  c.postMessage('to two');
  port2.postMessage('to clone');
  port1.postMessage('from the old one');
  return [c === port1, c instanceof MessagePort, got(port2), got(c), got(c), got(port2)];
});
run('port queued', () => { const { port1, port2 } = new MessageChannel(); port2.postMessage(1); port2.postMessage(2); const c = sc(port1, { transfer: [port1] }); return [got(c), got(c), got(c)]; });
run('port in object', () => { const { port1 } = new MessageChannel(); const c = sc({ a: port1, b: [port1] }, { transfer: [port1] }); return [c.a === c.b[0], c.a instanceof MessagePort, c.a !== port1]; });
// Node 26.12.1 itself crashes (SIGSEGV) reading a port that was listed for transfer
// but is not in the value, and posting a port to its own peer; neither is here.
run('port listed twice', () => { const { port1 } = new MessageChannel(); return sc(port1, { transfer: [port1, port1] }); });
run('port moved twice', () => { const { port1 } = new MessageChannel(); sc(port1, { transfer: [port1] }); return sc(port1, { transfer: [port1] }); });
run('port closed', () => { const { port1 } = new MessageChannel(); port1.close(); return sc(port1, { transfer: [port1] }); });
run('failed clone keeps port', () => { const { port1, port2 } = new MessageChannel(); try { sc([() => 1], { transfer: [port1] }); } catch {} port2.postMessage(3); return got(port1); });
run('port and buffer', () => { const { port1 } = new MessageChannel(); const b = new ArrayBuffer(2); const c = sc([port1, b], { transfer: [b, port1] }); return [b.detached, c[1].byteLength, c[0] instanceof MessagePort]; });
run('post port', () => {
  const a = new MessageChannel(), b = new MessageChannel();
  a.port1.postMessage({ p: b.port1 }, [b.port1]);
  const { p } = got(a.port2);
  b.port2.postMessage('through');
  return [p instanceof MessagePort, p !== b.port1, got(p)];
});
run('post blob', () => { const a = new MessageChannel(); a.port1.postMessage([new Blob(['z']), new DOMException('q', 'DataError')]); const [x, y] = got(a.port2); return [x instanceof Blob, x.size, y.name, y.message]; });
run('post own port', () => { const a = new MessageChannel(); a.port1.postMessage(1, [a.port1]); });

(async () => {
  const key = await crypto.subtle.importKey('raw', new Uint8Array(32).fill(1), { name: 'HMAC', hash: 'SHA-256' }, true, ['sign']);
  const aes = await crypto.subtle.importKey('raw', new Uint8Array(16).fill(2), 'AES-GCM', false, ['encrypt', 'decrypt']);
  run('key', () => { key.x = 1; const c = sc(key); delete key.x; return [c === key, c instanceof CryptoKey, c.type, c.extractable, c.algorithm, c.usages, c.x]; });
  run('key twice', () => { const c = sc([key, key]); return c[0] === c[1]; });
  run('key hidden', () => sc(aes));
  run('key own algorithm', () => { const c = sc(key); return [c.algorithm !== key.algorithm, c.usages !== key.usages]; });
  const c = sc(key);
  const a = await crypto.subtle.sign('HMAC', c, new Uint8Array(3));
  console.log('signs', Buffer.from(a).toString('hex'));
})();
