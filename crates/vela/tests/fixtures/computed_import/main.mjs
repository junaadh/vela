// import() of what only running tells: one registry of modules, by URL.
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';
import * as early from './shared.mjs';
import './order.cjs';
import './ring_a.mjs';
import { late } from './late.mjs';
import { value as waited } from './waits.mjs';

const here = fileURLToPath(new URL('.', import.meta.url)).slice(0, -1);
const strip = (text) => String(text).split(here).join('DIR');
const id = (text) => [text].join('');
const require = createRequire(import.meta.url);
const log = (...args) => console.log(...args.map((arg) => (typeof arg === 'string' ? strip(arg) : arg)));
async function go(label, load) {
  try {
    const ns = await load();
    log(label, 'ok', Object.keys(ns).join(), JSON.stringify(ns.default));
    return ns;
  } catch (error) {
    // V8's wording of a syntax error is its own.
    log(label, error?.name, error?.code, error?.code === undefined && error instanceof SyntaxError ? '' : error?.message ?? error);
  }
}

// What is loaded is the one there is.
log('static', (await import(id('./shared.mjs'))) === early, early.runs());
early.bump();
log('live', (await import(id('./shared.mjs'))).count, early.count);
log('literal', (await import('./shared.mjs')) === (await import(id('./shared.mjs'))));
log('late', (await import(id('./late.mjs'))).late === late, globalThis.lateRuns);
log('waits', (await import(id('./waits.mjs'))).value === waited, globalThis.waitsRuns);
export const own = 1;
// It is there once this module is done.
import(id('./main.mjs')).then((ns) => log('itself', Object.keys(ns).join()));
const link = await import(id('./links.mjs'));
log('linked', link.count === early.count, link.shared === early, link.again === late, early.runs());
link.bump();
log('linked live', link.count, early.count);
log('required', require(id('./shared.mjs')) === early, require(id('./links.mjs')).bump === early.bump);
const fresh = require(id('./fresh.mjs'));
log('required first', (await import(id('./fresh.mjs'))).default === fresh.default, globalThis.freshRuns);
const commonjs = await import(id('./common.cjs'));
log('commonjs', commonjs.default === require('./common.cjs'), commonjs.named, globalThis.commonRuns);
log('builtin', (await import(id('node:fs'))) === (await import(id('fs'))), (await import(id('fs'))).default === require('fs'));
const both = await Promise.all([import(id('./slow.mjs')), import(id('./slow.mjs')), import(id('./slowly.mjs'))]);
log('together', both[0] === both[1], both[2].slow === both[0].slow, globalThis.slowRuns);
const cycle = await import(id('./cycle_a.mjs'));
log('cycle', cycle.a, cycle.fromB());
await go('ring', () => import(id('./ring_d.mjs')));
await go('loop', () => import(id('./loop_a.mjs')));

// URLs.
const [one, two, again] = [await import(id('./count.mjs?1')), await import(id('./count.mjs?2')), await import(id('./count.mjs?1'))];
log('query', one === two, one === again, one.url, two.url, globalThis.counted);
log('query static', one.plain === (await import(id('./count_dep.mjs?x'))), globalThis.countedDep);
await go('percent', () => import(id('./sp%20ace.mjs')));
await go('space', () => import(id('./sp ace.mjs')));
await go('absolute', () => import(here + '/' + id('late.mjs')));
await go('file url', () => import(new URL(id('late.mjs'), import.meta.url).href));
await go('data', () => import(id('data:text/javascript,export default 1; export const url = import.meta.url')));
await go('data base64', () => import(id('data:text/javascript;base64,ZXhwb3J0IGRlZmF1bHQgMg==')));

// Whose import() it is.
const inner = await import(id('./sub/inner.mjs'));
log('place', inner.place());
await go('from sub', () => inner.load('../late.mjs'));
await go('from sub missing', () => inner.load('./late.mjs'));
await go('from commonjs', () => require('./sub/loader.cjs')('../late.mjs'));
await go('from commonjs missing', () => require('./sub/loader.cjs')('./late.mjs'));
await go('from Function', () => new Function('name', 'return import(name)')('./late.mjs'));
await go('from Function in sub', () => inner.make()('../late.mjs'));
await go('from eval', () => (0, eval)("import('./late.mjs')"));

// Options.
const file = './late.mjs';
await go('number', () => import(file, 1));
await go('null', () => import(file, null));
await go('undefined', () => import(file, undefined));
await go('no with', () => import(file, {}));
await go('with number', () => import(file, { with: 1 }));
await go('with undefined', () => import(file, { with: undefined }));
await go('value', () => import(file, { with: { type: 1 } }));
await go('unknown attribute', () => import(file, { with: { other: 'x' } }));
await go('unknown type', () => import(file, { with: { type: 'css' } }));
await go('not json', () => import(file, { with: { type: 'json' } }));
await go('json', () => import(id('./data.json'), { with: { type: 'json' } }));
await go('json literal', () => import('./data.json', { with: { type: 'json' } }));
await go('json without', () => import(id('./data.json')));
await go('json literal without', () => import('./data.json'));
await go('bad json', () => import(id('./bad.json'), { with: { type: 'json' } }));
await go('getter', () => import(file, { get with() { throw new Error('read'); } }));
await go('no string', () => import({ toString() { throw new Error('asked'); } }));
await go('symbol', () => import(Symbol()));
let asked = 0;
const pending = import({ toString() { asked++; return file; } });
log('asked at once', asked);
await pending;

// What fails.
await go('no extension', () => import(id('./late')));
await go('no extension literal', () => import('./late'));
await go('directory', () => import(id('./sub')));
await go('directory slash', () => import('./sub/'));
await go('dot', () => import(id('.')));
await go('missing', () => import(id('./nope.mjs')));
await go('missing literal', () => import('./nope.mjs'));
await go('missing package', () => import(id('nope-package')));
await go('empty', () => import(id('')));
await go('hash', () => import(id('#x')));
await go('builtin name', () => import(id('node:nope')));
await go('scheme', () => import(id('foo:bar')));
await go('https', () => import(id('https://example.invalid/x.mjs')));
await go('encoded slash', () => import(id('./a%2fb.mjs')));
await go('extension', () => import(id('./file.txt')));
await go('syntax', () => import(id('./syntax.mjs')));
await go('syntax literal', () => import('./syntax.mjs'));
await go('no export', () => import(id('./no_export.mjs')));
await go('nested missing', () => import(id('./nested_missing.mjs')));
await go('nested missing literal', () => import('./nested_missing.mjs'));
await go('throws', () => import(id('./throws.mjs')));
await go('throws again', () => import(id('./throws.mjs')));
await go('imports what threw', () => import(id('./imports_throws.mjs')));
await go('rejects', () => import(id('./rejects.mjs')));
await go('rejects again', () => import(id('./rejects.mjs')));

// What a module loaded so imports: itself, and what it has a static import of.
const inside = await import(id('./inside.mjs'));
log('inside', inside.isPromise, ...(await inside.look()));
