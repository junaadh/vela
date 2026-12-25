import { createRequire } from 'node:module';
import one, { sub } from 'one';
import scoped from '@s/two/part';

const require = createRequire(import.meta.url);
console.log(one, sub, scoped, require('one').default, require('@s/two/part'));
console.log(import.meta.resolve('one').split('/').slice(-3).join('/'), require.resolve('one').split('/').slice(-3).join('/'));

const root = new URL('..', import.meta.url).pathname;
const show = (error) => console.log(error.name, error.code, error.message.split('\n')[0].replaceAll(root, ''));
for (const name of ['two', 'gone', 'one/hidden', '@s/two/none', 'unlisted']) {
  await import(name).catch(show);
  try { require(name); } catch (error) { show(error); }
}
await import('../outside.mjs').catch(show);
try { require('../outside.cjs'); } catch (error) { show(error); }
