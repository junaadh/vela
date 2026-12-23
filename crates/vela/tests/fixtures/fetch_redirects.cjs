// fetch's redirects, against a local server. Expected output in redirect_edges.node.txt.
const http = require('http');
const out = [];
const log = (...a) => out.push(a.join(' '));
const SHOWN = ['content-type', 'content-length', 'content-language', 'content-encoding', 'content-location', 'authorization', 'proxy-authorization', 'cookie', 'x-keep'];
let base = '', other = '';
const serve = (q, r) => {
  const chunks = [];
  q.on('data', (d) => chunks.push(d));
  q.on('end', () => {
    const url = new URL(q.url, 'http://h');
    if (url.pathname === '/to') {
      const loc = url.searchParams.get('loc');
      const headers = { 'x-hop': '1' };
      if (loc !== null) headers.location = loc.replace('OTHER', other);
      r.writeHead(Number(url.searchParams.get('s')), headers);
      return r.end('moved');
    }
    if (url.pathname === '/chain') {
      const n = Number(url.searchParams.get('n'));
      if (n > 0) { r.writeHead(302, { location: '/chain?n=' + (n - 1) }); return r.end(); }
    }
    const seen = SHOWN.filter((h) => q.headers[h] !== undefined).map((h) => h + '=' + q.headers[h]);
    r.writeHead(200, {});
    r.end(q.method + ' ' + url.pathname + url.search + ' [' + seen.join(';') + '] ' + Buffer.concat(chunks).toString());
  });
};
const a = http.createServer(serve), b = http.createServer(serve);
const listen = (s) => new Promise((done) => s.listen(0, '127.0.0.1', () => done('http://127.0.0.1:' + s.address().port)));
const strip = (s) => String(s).split(base).join('A').split(other).join('B');
async function go(name, path, init) {
  try {
    const r = await fetch(base + path, init);
    log(name, r.status, r.redirected, strip(r.url), r.type, strip(r.headers.get('location')), r.headers.get('x-hop'), strip(await r.text()));
  } catch (e) {
    log(name, 'rejects', e.name, e.message, '|', e.cause?.name, strip(e.cause?.message), e.cause?.code ?? '-');
  }
}
const to = (s, loc) => '/to?s=' + s + (loc === undefined ? '' : '&loc=' + encodeURIComponent(loc));
const headers = () => ({ 'Content-Language': 'en', 'Content-Location': '/c', 'Content-Encoding': 'identity', Authorization: 'a', 'Proxy-Authorization': 'p', Cookie: 'c=1', 'X-Keep': 'k' });
(async () => {
  base = await listen(a);
  other = await listen(b);
  for (const s of [301, 302, 303, 307, 308]) {
    for (const method of ['GET', 'HEAD', 'POST', 'PUT', 'DELETE']) {
      const body = method === 'GET' || method === 'HEAD' ? undefined : 'data';
      await go(s + ' ' + method, to(s, '/end'), { method, body, headers: headers() });
    }
  }
  await go('cross origin 307', to(307, 'OTHER/end'), { method: 'POST', body: 'x', headers: headers() });
  await go('cross origin 302', to(302, 'OTHER/end'), { headers: headers() });
  await go('cross and back', to(302, 'OTHER/to?s=302&loc=' + encodeURIComponent(base + '/end')), {});
  await go('cross then same', to(302, 'OTHER/to?s=302&loc=%2Fend'), {});
  await go('cross same-origin mode', to(302, 'OTHER/end'), { mode: 'same-origin' });
  await go('cross no-cors mode', to(302, 'OTHER/end'), { mode: 'no-cors' });
  await go('same same-origin mode', to(302, '/end'), { mode: 'same-origin' });
  const h = await fetch(base + to(302, 'OTHER/end'));
  log('cross headers', [...h.headers].filter(([k]) => k !== 'date').join(' '));
  for (const s of [300, 304, 305, 306]) await go('not a redirect ' + s, to(s, '/end'));
  await go('no location', to(302));
  await go('empty location', to(302, ''));
  await go('relative', to(302, 'end?q=1'));
  await go('query only', to(302, '?s=200'));
  await go('fragment kept', to(302, '/end') + '#f');
  await go('fragment given', to(302, '/end#g') + '#f');
  await go('bad location', to(302, 'http://['));
  await go('data scheme', to(302, 'data:,x'));
  await go('credentials', to(302, 'http://u:p@127.0.0.1:1/'));
  await go('chain 20', '/chain?n=20');
  await go('chain 21', '/chain?n=21');
  await go('manual', to(302, '/end'), { redirect: 'manual' });
  await go('manual post', to(307, 'OTHER/end'), { redirect: 'manual', method: 'POST', body: 'x' });
  await go('error', to(302, '/end'), { redirect: 'error' });
  await go('error no location', to(302), { redirect: 'error' });
  await go('error 200', '/end', { redirect: 'error' });
  const stream = () => new ReadableStream({ start(c) { c.enqueue(new TextEncoder().encode('s')); c.close(); } });
  await go('stream 307', to(307, '/end'), { method: 'POST', body: stream(), duplex: 'half' });
  await go('stream 303', to(303, '/end'), { method: 'POST', body: stream(), duplex: 'half' });
  await go('stream 302', to(302, '/end'), { method: 'POST', body: stream(), duplex: 'half' });
  const req = new Request(base + to(307, '/end'), { method: 'POST', body: 'again' });
  await go('request object', to(307, '/end'), { method: 'POST', body: 'again' });
  const r = await fetch(req);
  const c = r.clone();
  log('clone', c.redirected, strip(c.url), c.status);
  log('from Request', r.redirected, strip(r.url), await r.text(), req.bodyUsed, strip(req.url));
  for (const f of [() => new Request('zz'), () => Response.redirect('zz')]) {
    try { f(); } catch (e) { log(e.name, e.message, '|', e.cause?.name, e.cause?.message, e.cause?.code, e.cause?.input); }
  }
  a.closeAllConnections(); b.closeAllConnections();
  a.close(); b.close();
  console.log(out.join('\n'));
})();
