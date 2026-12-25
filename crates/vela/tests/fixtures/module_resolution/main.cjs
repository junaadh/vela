// What packages' targets, `data:` URLs and import attributes lead to.
const fs = require('fs');
const { tmpdir } = require('os');
const names = (value) => (value !== null && typeof value === 'object' ? Object.keys(value).slice(0, 3) : value);
async function show(label, find) {
  try {
    const found = await find();
    console.log(label, names(found), names(found?.default));
  } catch (error) {
    console.log(label, error?.name, error?.code, String(error?.message ?? error).replaceAll(__dirname, '.').replaceAll(late, 'late.mjs'), Object.keys(Object(error)));
  }
}
const own = require('./node_modules/pk/ask.cjs');
const folder = fs.mkdtempSync(fs.realpathSync(tmpdir()) + '/resolution-');
const late = folder + '/late.mjs';
(async () => {
  for (const name of ['pk/space', 'pk/sub/one', 'pk/enc', 'pk/dir/one.js', 'pk/esc', 'pk/sub/%6fne', 'pk/sub/..%2fx']) {
    await show('require ' + name, () => require(name));
    await show('import ' + name, () => import(name));
  }
  for (const name of ['#cjs', '#pkg/one', '#own', '#cond', '#none', '#', '#/x']) {
    await show('require ' + name, () => own.get(name));
    await show('import ' + name, () => own.imp(name));
  }
  await show('require # package', () => require('#named'));
  await show('import # package', () => import('#named'));
  await show('double slash', () => require('pk/dbl'));
  await show('import #ext', () => own.imp('#ext'));
  await show('literal #ext', () => own.builtin());
  console.log(own.literals());

  await show('not there', () => import(late));
  fs.writeFileSync(late, 'export default 1');
  await show('there', () => import(late));
  fs.writeFileSync(late, 'export default 2');
  await show('changed', () => import(late));
  await show('another query', () => import(late + '?x'));
  fs.rmSync(folder, { recursive: true });
  await show('gone', () => import(late));

  for (const url of [
    'data:text/javascript,export default 5',
    'data:text/javascript;base64,ZXhwb3J0IGRlZmF1bHQgNg==',
    'data:text/javascript;charset=UTF-8,export default import.meta.url',
    'data:application/json,{"a":1}',
    'data:text/plain,x',
    'data:text/javascript,export default (',
    'data:text/javascript,import fs from "fs"; export default typeof fs.readFileSync',
    'data:nope',
    'data:text/javascript,throw 1',
    'http://x/y',
    'foo:bar',
  ]) {
    await show(url, () => import(url));
  }
  await show('file from data', () => import(`data:text/javascript,export { default } from "file://${__dirname}/from_data.mjs"`));
  const json = { with: { type: 'json' } };
  await show('data json', () => import('data:application/json,{"a":1}', json));
  await show('bad data json', () => import('data:application/json,{"a"', json));
  const once = await import('./j.json', json);
  console.log(once === (await import('./j.json', json)), once.default === require('./j.json'));
  const [first, second] = [await import('./j.json?a', json), await import('./j.json?b', json)];
  console.log(first.default === second.default, first.default === once.default, first === (await import('./j.json?a', json)));
  const both = await Promise.allSettled([
    import('./only.json'), import('./only.json', { with: { type: 'json' } }),
    import('./from_data.mjs'), import('./from_data.mjs', { with: { type: 'json' } }),
  ]);
  console.log(both.map(({ status, reason }) => reason?.code ?? status));
  await show('json without', () => import('./j.json'));
  await show('json as css', () => import('./j.json', { with: { type: 'css' } }));
  await show('code as json', () => import('./main.cjs', json));
  await show('unknown attribute', () => import('./j.json', { with: { a: 'b' } }));
  await show('static', () => import('./data.mjs'));
  await show('folder', () => import('./node_modules'));
  await show('text', () => import('./t.txt'));
  await show('no extension', () => import('./noext'));
  await show('static text', () => import('./text.mjs'));
  await show('unknown extension', () => require('./code.unknown'));
  await show('unknown in a module package', () => import('./node_modules/esm/code.unknown'));
  await show('no built-in', () => import('node:nope'));
  await show('no package', () => import('nopkg'));
  await show('no file', () => import('./main'));
})();
