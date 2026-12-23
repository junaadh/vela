const util = require('util');
const out = [];
const WIDE = String.fromCharCode(256), BOM = String.fromCharCode(0xfeff);
const log = (...a) => out.push(a.map((x) => typeof x === 'string' ? x : util.inspect(x, { breakLength: Infinity, depth: 2 })).join(' '));
const t = (name, f) => {
  try { log(name, f()); } catch (e) { log(name, 'throws', e.constructor.name, e.name, e.code ?? '-', e.message); }
};
const a = async (name, f) => {
  try { log(name, await f()); } catch (e) { log(name, 'rejects', e.constructor.name, e.name, e.code ?? '-', e.message); }
};
const h = (x) => [...x.headers ?? x];
const req = (init, url = 'http://a/b') => new Request(url, init);
(async () => {
  for (const init of [undefined, {}, [], [['A', ' 1 ']], { b: '2', A: 1 }, new Map([['x', 'y']]), null, 5, 'ab', [['a']], [['a', 'b', 'c']], [5], { 'a b': '1' }, { a: 'x\ny' }, { a: WIDE }, { '': '1' }, { [Symbol('s')]: '1' }]) {
    t('headers ' + util.inspect(init), () => h(new Headers(init)));
  }
  const hs = new Headers([['Set-Cookie', 'a=1'], ['B', '1'], ['b', '2'], ['set-cookie', 'b=2'], ['Cookie', 'x'], ['cookie', 'y'], ['A', '\t v \r\n']]);
  log('list', [...hs], hs.get('B'), hs.get('set-cookie'), hs.getSetCookie(), hs.has('a'), hs.get('nope'));
  log('inspect', hs);
  hs.set('SET-COOKIE', 'c=3'); hs.delete('b'); log('after', [...hs], hs.getSetCookie());
  log('empty value', h(new Headers({ a: '' })), new Headers({ a: '' }).get('a'));
  for (const [m, args] of [['append', []], ['append', ['a']], ['delete', []], ['get', []], ['has', []], ['set', ['a']], ['get', ['a b']], ['has', ['\n']], ['delete', ['(']], ['set', ['a', '\0']], ['append', [Symbol('x'), 'b']], ['forEach', []]]) {
    t('Headers.' + m + ' ' + args.length, () => new Headers()[m](...args));
  }
  t('get brand', () => Headers.prototype.get.call({}, 'a'));
  t('no args', () => new Request());
  for (const url of ['nope', 'http://u:p@a/', 'HTTP://A/x y', 'data:,x']) t('url ' + url, () => new Request(url).url);
  for (const method of ['get', 'Post', 'patch', 'delete', 'options', 'x-y', 'CONNECT', 'trace', 'a b', '']) t('method ' + method, () => req({ method }).method);
  t('get body', () => req({ body: 'x' }));
  t('head body', () => req({ method: 'head', body: 'x' }));
  for (const [k, v] of [['mode', 'navigate'], ['mode', 'x'], ['credentials', 'x'], ['cache', 'x'], ['cache', 'only-if-cached'], ['redirect', 'x'], ['referrerPolicy', 'x'], ['duplex', 'full'], ['referrer', ''], ['referrer', 'http://c/d'], ['referrer', '::'], ['window', 1], ['window', null], ['signal', 5], ['signal', null], ['headers', null], ['integrity', 5], ['keepalive', 1], ['priority', 'x'], ['body', null]]) {
    t('init ' + k + ' ' + util.inspect(v), () => { const r = req({ [k]: v }); return [r.mode, r.credentials, r.cache, r.redirect, r.referrer, r.integrity, r.keepalive]; });
  }
  t('init 5', () => req(5).method);
  t('init null', () => req(null).method);
  const d = req();
  log('defaults', d.method, d.url, h(d), d.destination, d.referrer, d.referrerPolicy, d.mode, d.credentials, d.cache, d.redirect, d.integrity, d.keepalive, d.isReloadNavigation, d.isHistoryNavigation, d.duplex, d.body, d.bodyUsed, d.signal.aborted);
  const ac = new AbortController();
  const s = req({ signal: ac.signal });
  const s2 = new Request(s);
  const s3 = s.clone();
  ac.abort('why');
  log('signal', s.signal !== ac.signal, s.signal.aborted, s.signal.reason, s2.signal.aborted, s3.signal.reason);
  const bodies = () => [['string', 'héllo'], ['empty', ''], ['params', new URLSearchParams({ a: 'b c' })], ['u8', new Uint8Array([104, 105])], ['ab', new Uint8Array([1]).buffer], ['view', new DataView(new Uint8Array([7, 8]).buffer)], ['blob', new Blob(['bl'], { type: 'Text/Foo' })], ['blobNoType', new Blob(['bl'])], ['file', new File(['f'], 'n', { type: 'a/b' })], ['number', 5], ['object', { a: 1 }], ['stream', new ReadableStream({ start(c) { c.enqueue(new Uint8Array([115])); c.close(); } })]];
  for (const [name, body] of bodies()) {
    await a('Request body ' + name, async () => { const r = req({ method: 'POST', body, duplex: 'half' }); return [h(r), r.bodyUsed, r.body?.constructor.name, await r.text(), r.bodyUsed]; });
  }
  for (const [name, body] of bodies()) {
    await a('Response body ' + name, async () => { const r = new Response(body); const b = await r.blob(); return [h(r), b.type, b.size, r.bodyUsed]; });
  }
  t('stream no duplex', () => req({ method: 'POST', body: new ReadableStream() }));
  await a('own content-type', async () => h(new Response('x', { headers: { 'Content-Type': 'a/b' } })));
  const r1 = new Response('abc');
  await a('text', () => r1.text());
  await a('text again', () => r1.text());
  log('used', r1.bodyUsed, r1.body.locked);
  t('clone used', () => r1.clone());
  t('request from used', () => { const q = req({ method: 'POST', body: 'x' }); q.text(); return new Request(q); });
  await a('moved', async () => { const q = req({ method: 'POST', body: 'x' }); const q2 = new Request(q); return [q.bodyUsed, q2.bodyUsed, await q2.text()]; });
  await a('replaced', async () => { const q = req({ method: 'POST', body: 'x' }); const q2 = new Request(q, { body: 'y' }); return [q.bodyUsed, await q2.text(), await q.text()]; });
  await a('clone', async () => { const r = new Response('abc'); const c = r.clone(); return [await r.text(), await c.text(), h(c)]; });
  await a('clone after body', async () => { const r = new Response('abc'); const b = r.body; const c = r.clone(); return [b === r.body, b.locked, await r.text(), await c.text()]; });
  await a('null body', async () => { const r = new Response(); return [r.body, await r.text(), r.bodyUsed, await r.text(), (await new Response(null).arrayBuffer()).byteLength]; });
  await a('same stream', async () => { const r = new Response('x'); return [r.body === r.body, r.bodyUsed]; });
  await a('read by hand', async () => { const r = new Response('x'); const rd = r.body.getReader(); await rd.read(); rd.releaseLock(); return [r.bodyUsed, await r.text().catch((e) => e.message)]; });
  await a('locked', async () => { const r = new Response('x'); r.body.getReader(); return r.text(); });
  await a('bytes', async () => [await new Response('ab').bytes(), await new Response('ab').arrayBuffer()]);
  await a('json', async () => [await new Response(BOM + '{"a":1}').json(), (await new Response(BOM + 'x').text())]);
  await a('bad json', () => new Response('{').json().catch((e) => e.name));
  await a('string chunk', () => new Response(new ReadableStream({ start(c) { c.enqueue('x'); c.close(); } })).text());
  await a('brand text', () => Response.prototype.text.call({}));
  for (const init of [{ status: 101 }, { status: 199 }, { status: 600 }, { status: '201' }, { status: undefined }, { status: null }, { statusText: 'a\nb' }, { statusText: 5 }, { headers: null }, 5, null, 'x']) {
    t('Response init ' + util.inspect(init), () => { const r = new Response(null, init); return [r.status, r.statusText, r.ok, h(r)]; });
  }
  for (const status of [204, 205, 304]) t('null body status ' + status, () => new Response('x', { status }));
  const plain = new Response();
  log('plain', plain.status, plain.statusText, plain.ok, plain.url, plain.redirected, plain.type, plain.body);
  const er = Response.error();
  log('error', er.status, er.type, h(er), er.ok);
  t('error immutable', () => er.headers.append('a', 'b'));
  t('redirect', () => { const r = Response.redirect('http://a/b c'); return [r.status, h(r), r.type]; });
  t('redirect 301', () => Response.redirect(new URL('http://a'), 301).status);
  t('redirect bad status', () => Response.redirect('http://a', 200));
  t('redirect bad url', () => Response.redirect('nope'));
  t('redirect none', () => Response.redirect());
  t('redirect immutable', () => Response.redirect('http://a').headers.set('a', 'b'));
  t('redirect immutable delete', () => Response.redirect('http://a').headers.delete('location'));
  t('redirect clone immutable', () => Response.redirect('http://a').clone().headers.set('a', 'b'));
  await a('json static', async () => { const r = Response.json({ a: [1] }, { status: 201, headers: { x: 'y' } }); return [r.status, h(r), await r.text()]; });
  t('json none', () => Response.json());
  t('json undefined', () => Response.json(undefined));
  t('json 204', () => Response.json(1, { status: 204 }));
  log('inspect response', new Response(null, { status: 404, statusText: 'no', headers: { a: 'b' } }));
  log('inspect request', util.inspect(req({ headers: { a: 'b' } }), { breakLength: 80 }).split('signal:')[0]);
  t('FormData arg', () => new FormData({}));
  t('FormData undefined', () => [...new FormData(undefined)]);
  for (const [m, args] of [['append', []], ['append', ['a']], ['set', ['a']], ['get', []], ['getAll', []], ['has', []], ['delete', []], ['append', ['a', 'b', 'c']], ['set', ['a', {}, 'n']]]) {
    t('FormData.' + m + ' ' + args.length, () => new FormData()[m](...args));
  }
  const f = new FormData();
  f.append('a', 1); f.append('b', new Blob(['xy'], { type: 't/p' })); f.append('c', new Blob([]), 'n.txt');
  const file = new File(['z'], 'z.bin', { type: 'z/z', lastModified: 7 });
  f.append('d', file); f.append('e', file, 'renamed'); f.append('a', null); f.set('g', undefined);
  const show = (v) => typeof v === 'string' ? v : [v.constructor.name, v.name, v.type, v.size];
  log('form', [...f].map(([k, v]) => [k, show(v)]), f.get('d') === file, f.get('e') === file, f.get('e').lastModified, f.get('b') === f.get('b'));
  f.set('a', 'only'); log('set', [...f.keys()], f.getAll('a'));
  log('inspect form', util.inspect(f, { breakLength: Infinity }).replace(/lastModified: \d{9,}/g, 'lastModified: N'));
  const small = new FormData(); small.append('q', 'l1\nl2'); small.append('"n\r\n', new Blob(['B']), 'f"\n.x');
  await a('encode', async () => { const r = new Response(small); const type = r.headers.get('content-type'); const boundary = type.split('boundary=')[1]; return [type.replace(/\d{11}$/, 'N'), (await r.text()).split(boundary).join('B')]; });
  await a('round trip', async () => [...await new Response(small).formData()].map(([k, v]) => [k, show(v)]));
  await a('urlencoded', async () => [...await new Response(new URLSearchParams('a=1&a=2&b=%20')).formData()]);
  await a('formData wrong type', () => new Response('x').formData());
  await a('formData no body', () => new Response().formData());
  await a('formData no boundary', () => new Response('x', { headers: { 'content-type': 'multipart/form-data' } }).formData());
  await a('formData junk', () => new Response('x', { headers: { 'content-type': 'multipart/form-data; boundary=q' } }).formData());
  await a('formData hand', async () => [...await new Response('--q\r\nContent-Disposition: form-data; name="a"; filename="f"\r\n\r\nv\r\n--q--', { headers: { 'content-type': 'multipart/form-data; boundary=q' } }).formData()].map(([k, v]) => [k, show(v)]));
  for (const type of ['TEXT/HTML; Charset=UTF-8', 'a/b, c/d;x="y z"', 'nonsense', '', '*/*', 'text/a;charset=x, text/a']) {
    await a('blob type ' + JSON.stringify(type), async () => (await new Response(new Uint8Array(1), { headers: { 'content-type': type } }).blob()).type);
  }
  console.log(out.join('\n'));
})();
