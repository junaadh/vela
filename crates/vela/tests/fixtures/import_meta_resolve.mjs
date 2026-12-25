// `import.meta.resolve`: what it gives and what it throws; the second argument counts with
// --experimental-import-meta-resolve only.
import { spawnSync } from 'node:child_process';
import { registerHooks } from 'node:module';

const here = new URL('.', import.meta.url).href;
const show = (value) => String(value).replaceAll(here, 'HERE/').replaceAll(new URL(here).pathname, 'HERE/');
const { resolve } = import.meta;
const told = (label, f) => {
  try {
    console.log(label, show(f()));
  } catch (error) {
    console.log(label, 'throws', error.name, error.code, show(error.message), show(error.url));
  }
};
const flagged = process.argv[2] === 'flagged';
if (!flagged) {
  console.log(resolve.name, resolve.length, Object.getOwnPropertyDescriptor(import.meta, 'resolve').writable, Object.keys(import.meta).join());
  for (const specifier of ['./a', './', '.', '/q', 'fs', 'node:fs', 'node:nope', 'nope', 'nope/x', '@a', '', 'http://a b', 'http://a/../b',
    'some://weird/protocol', 'file:///x/../y', 'data:text/javascript,1', '#x', undefined, 5, './a%2fb', './%', './é ü', './x?y#z', ' ./a']) {
    told(JSON.stringify(specifier), () => resolve(specifier));
  }
  told('nothing', () => resolve());
  told('symbol', () => resolve(Symbol('s')));
  told('object', () => resolve({ toString: () => './o' }));
  told('URL', () => resolve(new URL('http://example.com')));
  for (const specifier of ['fs', 'nope', './relative', 'http://a/b']) {
    const module = await import(`data:text/javascript,export default import.meta.resolve`);
    told(`data: ${specifier}`, () => module.default(specifier));
  }
}
if (!flagged) {
  for (const specifier of ['./%', './%zz.mjs?%', 'file:///%', 'some://x', 'http://a/b']) {
    await import(specifier).catch((error) => console.log('import', specifier, error.name, error.code, show(error.message)));
  }
  // Hooks see what the load refuses.
  const hooks = registerHooks({
    resolve(specifier, context, next) {
      const found = next(specifier, context);
      console.log('hook', specifier, found.url, found.format);
      return found;
    },
  });
  for (const specifier of ['http://a/b', 'some://x', './%']) {
    await import(specifier).catch((error) => console.log('import', specifier, error.name, error.code, show(error.message)));
    told(`hooked ${specifier}`, () => resolve(specifier));
  }
  hooks.deregister();
}
for (const parent of ['file:///elsewhere/x.mjs', new URL('file:///elsewhere/y/'), 'http://example.com/a/b', undefined, null, 'no url', [], {}, 0, true, Symbol('p')]) {
  told(`from ${typeof parent === 'object' ? JSON.stringify(parent) : String(parent)}`, () => resolve('./a', parent));
}
told('package from', () => resolve('nope', 'file:///elsewhere/x.mjs'));
for (const [specifier, parent] of [['nope', 'http://example.com/b.js'], ['', 'some://x/y'], ['#a', 'http://example.com/b.js'], ['fs', 'http://example.com/b.js'], ['nope', '']]) {
  told(`${JSON.stringify(specifier)} from ${parent}`, () => resolve(specifier, parent));
}
if (!flagged) {
  const child = spawnSync(process.execPath, ['--experimental-import-meta-resolve', import.meta.filename, 'flagged'], { encoding: 'utf8' });
  console.log(child.stdout, child.stderr);
}
