// `mock.module` of node:test (`--experimental-test-module-mocks`), for `import` and `require`.
import { createRequire } from 'node:module';
import { mock } from 'node:test';

const require = createRequire(import.meta.url);
if (mock.module === undefined) {
  console.log('no mock.module');
} else {
  const show = async (title) => {
    const { default: whole, ...names } = await import('./real.mjs');
    console.log(title, whole, names, require('./real.cjs'), (await import('node:os')).hostname?.(), require('node:os').hostname?.());
  };
  console.log((await import('./real.mjs')).default, require('./real.cjs'));
  const mocks = [
    mock.module('./real.mjs', { exports: { default: 'mocked', name: 1 } }),
    mock.module('./real.cjs', { exports: { default: { own: 1 }, name: 2 }, cache: true }),
    mock.module('node:os', { exports: { hostname: () => 'here' } }),
  ];
  await show('mocked');
  console.log(require('./real.cjs') === require('./real.cjs'));
  for (const [specifier, options] of [
    ['./real.mjs', undefined], [1, undefined], ['./real.mjs', { cache: 1 }],
    ['./other.mjs', { exports: {}, namedExports: {} }], ['./other.mjs', { exports: 1 }], ['./none.mjs', {}],
  ]) {
    try {
      mock.module(specifier, options);
    } catch (error) {
      console.log(error.name, error.code, error.message.replace(/'\/.*\//g, "'"));
    }
  }
  mocks[0].restore();
  mocks[2].restore();
  console.log((await import('./real.mjs')).default, require('./real.cjs'), require('node:os').hostname() === 'here');
  mock.reset();
  console.log(require('./real.cjs'));
}
