const { registerHooks } = require('module');
registerHooks({
  resolve(s, c, n) { const r = n(s, c); console.log('resolve', s.split('/').pop(), c.parentURL?.split('/').pop(), r.format); return r; },
  load(u, c, n) { const r = n(u, c); console.log('load', u.split('/').pop(), r.format); return r.format === 'builtin' ? r : { ...r, source: String(r.source).replaceAll('WORLD', 'hooks') }; },
});
