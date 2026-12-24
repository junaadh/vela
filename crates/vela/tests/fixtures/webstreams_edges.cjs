// Web streams as Node has them: exports, order of settlements, errors, inspect and adapters.
const web = require('node:stream/web');
const { Duplex, Readable, Writable, PassThrough } = require('node:stream');
const util = require('node:util');
const log = (...a) => console.log(...a);
const err = (e) => [e?.name, e?.code, e?.message].join(' | ');
const tick = (name, n) => { let p = Promise.resolve(); for (let i = 1; i <= n; i++) p = p.then(() => log('  tick', name, i)); return p; };

(async () => {
  for (const [k, v] of Object.entries(web)) log(k, v.length, v === globalThis[k]);

  {
    const rs = new ReadableStream({ start(c) { c.enqueue('a'); c.enqueue('b'); c.close(); } });
    const ws = new WritableStream({ write(c) { log('write', c); }, close() { log('close'); } });
    await Promise.all([rs.pipeTo(ws).then(() => log('piped')), tick('pipe', 14)]);
  }
  {
    const ts = new TransformStream({ transform(c, ctl) { ctl.enqueue(c.toUpperCase()); }, flush(ctl) { ctl.enqueue('!'); } });
    const [a, b] = ReadableStream.from(['x', 'y']).pipeThrough(ts).tee();
    const read = async (name, s) => { for await (const c of s) log(name, c); log(name, 'done'); };
    await Promise.all([read('A', a), read('B', b), tick('tee', 16)]);
  }
  {
    const rs = new ReadableStream({ type: 'bytes', start(c) { c.enqueue(new Uint8Array([1, 2, 3, 4, 5, 6])); c.close(); } });
    const r = rs.getReader({ mode: 'byob' });
    let buf = new ArrayBuffer(4);
    for (;;) {
      const { value, done } = await r.read(new Uint16Array(buf));
      log('byob', done, value && Array.from(value), value?.byteLength);
      if (done) break;
      buf = value.buffer;
    }
  }
  {
    const [a, b] = new ReadableStream({ start(c) { c.enqueue({ n: 1 }); c.close(); } }).tee();
    const x = (await a.getReader().read()).value, y = (await b.getReader().read()).value;
    log('same chunk', x === y);
    const [c, d] = web.ReadableStreamTee(ReadableStream.from([{ n: 2 }]), true);
    const u = (await c.getReader().read()).value, v = (await d.getReader().read()).value;
    log('cloned chunk', u === v, v.n);
    try { web.ReadableStreamTee({}, 1); } catch (e) { log(err(e)); }
  }
  for (const f of [
    () => new ReadableStream({ type: 'x' }),
    () => new ReadableStreamDefaultController(),
    () => new WritableStream({ type: 'x' }),
    () => new TransformStream({ readableType: 'x' }),
    () => new CompressionStream('zip'),
    () => new TextDecoderStream('nope'),
    () => new CountQueuingStrategy(),
    () => { const s = new ReadableStream(); s.getReader(); s.getReader(); },
  ]) { try { const r = f(); log('ok', r?.name); } catch (e) { log(err(e)); } }

  log(util.inspect(new ReadableStream()));
  log(util.inspect(new WritableStream()));
  log(util.inspect(new TransformStream()));
  log(util.inspect(new TextEncoderStream()));
  log(util.inspect(new CompressionStream('gzip'), { depth: 0 }));
  log(Object.prototype.toString.call(new ReadableStream().values()));
  log(Object.keys(ReadableStream.prototype).join());

  {
    const enc = new TextEncoderStream();
    const w = enc.writable.getWriter();
    w.write('a\u{d83d}'); w.write('\u{de00}b'); w.write('\u{d800}'); w.close();
    for await (const c of enc.readable) log('enc', Array.from(c));
  }
  for (const format of ['gzip', 'deflate', 'deflate-raw', 'brotli']) {
    const out = ReadableStream.from([Buffer.from('hello '.repeat(5))])
      .pipeThrough(new CompressionStream(format))
      .pipeThrough(new DecompressionStream(format))
      .pipeThrough(new TextDecoderStream());
    let s = '';
    for await (const c of out) s += c;
    log(format, s);
  }
  {
    const d = new DecompressionStream('gzip');
    const w = d.writable.getWriter();
    w.write(new Uint8Array([1, 2, 3])).catch((e) => log('write', err(e)));
    w.close().catch((e) => log('close', err(e)));
    await d.readable.getReader().read().catch((e) => log('read', err(e)));
    const c = new CompressionStream('gzip').writable.getWriter();
    await c.write('text').catch((e) => log('string chunk', err(e)));
  }
  {
    for await (const c of Readable.toWeb(Readable.from(['p', 'q']))) log('toWeb', c);
    for await (const c of Readable.fromWeb(ReadableStream.from(['r', 's']), { encoding: 'utf8' })) log('fromWeb', c);
    const chunks = [];
    const w = Writable.fromWeb(new WritableStream({ write(c) { chunks.push(Array.from(c)); } }));
    w.end('hi');
    await require('node:stream/promises').finished(w);
    log('fromWeb writable', JSON.stringify(chunks));
    const pair = Duplex.toWeb(new PassThrough());
    const writer = pair.writable.getWriter();
    writer.write('z'); writer.close();
    for await (const c of pair.readable) log('duplex', String(c));
  }
})().then(() => log('end'), (e) => { log('FAILED', e); process.exitCode = 1; });
