const here = new URL('.', import.meta.url).pathname;
const show = (e) => console.log(`${e.name} ${e.code} ${e.message}`.replaceAll(here, '/'));
for (const n of ['./in', './in/b', './in/none', '../resolver_warnings/in/b', 'maps/in/y', 'nomain/index', 'nomain/gone', 'lone.js', 'gone', '@s/p/index', './sp ace/a%b', new URL('./in', import.meta.url).href, new URL('./in/b', import.meta.url).pathname]) await import(n).catch(show);
await import('./in/b').catch(show);
await import('nomain/index').catch(show);
try { import.meta.resolve('nomain/gone'); import.meta.resolve('gone'); } catch (e) { show(e); }
