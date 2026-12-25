// `.wasm` files as ES modules: what they import and export, one instance however they are asked
// for, live globals between two of them, source phase imports, and what is refused.
import { mkdtempSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';

const I32 = 0x7f;
const EXTERN = 0x6f;
const list = (items) => [items.length, ...items.flat(Infinity)];
const name = (text) => list([...Buffer.from(text)]);
const section = (id, items) => [id, ...list(list(items).flat())];
const file = (...sections) => new Uint8Array([0, 0x61, 0x73, 0x6d, 1, 0, 0, 0, ...sections.flat()]);
const type = (given, results) => [0x60, list(given), list(results)].flat();
const code = (...body) => list([0, ...body, 0x0b]);

const folder = realpathSync(mkdtempSync(join(tmpdir(), 'vela-wasm-modules-')));
const url = pathToFileURL(folder).href;
const put = (path, content) => writeFileSync(join(folder, path), content);
const plain = (text) => String(text).replaceAll(url, '<url>').replaceAll(folder, '<dir>').replaceAll(import.meta.filename, '<main>');
const attempt = async (what, run) => {
  try {
    console.log(what, await run());
  } catch (error) {
    console.log(what, error.constructor === WebAssembly[error.name], error.name, plain(error.message), error.code);
  }
};

try {
  put('count.wasm', file(
    section(1, [type([], [I32])]),
    section(3, [[0]]),
    section(6, [[I32, 1, 0x41, 7, 0x0b]]),
    section(7, [[name('count'), 3, 0], [name('bump'), 0, 0]].map((each) => each.flat())),
    section(10, [code(0x23, 0, 0x41, 1, 0x6a, 0x24, 0, 0x23, 0)]),
  ));
  put('js.mjs', 'globalThis.order.push("js"); export const twice = (n) => n * 2;');
  put('all.wasm', file(
    section(1, [type([], [I32]), type([I32], [I32]), type([EXTERN], [I32])]),
    section(2, [
      [name('./count.wasm'), name('count'), 3, I32, 1],
      [name('./count.wasm'), name('bump'), 0, 0],
      [name('./js.mjs'), name('twice'), 0, 1],
      [name('wasm:js-string'), name('length'), 0, 2],
    ].map((each) => each.flat())),
    section(3, [[0], [1], [2]]),
    section(7, [[name('read'), 0, 3], [name('the name'), 0, 4], [name('size'), 0, 5]].map((each) => each.flat())),
    section(10, [code(0x23, 0), code(0x20, 0, 0x10, 1), code(0x20, 0, 0x10, 2)]),
  ));
  put('uses.mjs', 'import { read, "the name" as twice, size } from "./all.wasm";\n' +
    'import * as count from "./count.wasm";\nimport source all from "./all.wasm";\nexport { all, count, read, size, twice };');
  put('bad.wasm', 'not a module');
  put('reserved.wasm', file(section(1, [type([], [])]), section(3, [[0]]), section(7, [[name('wasm:x'), 0, 0].flat()]), section(10, [code()])));
  put('lost.wasm', file(section(1, [type([], [])]), section(2, [[name('./nowhere.mjs'), name('f'), 0, 0].flat()])));

  globalThis.order = [];
  const { all, count, read, size, twice } = await import(`${url}/uses.mjs`);
  console.log(globalThis.order, Object.keys(count), Object.keys(await import(`${url}/all.wasm`)));
  console.log(read(), count.bump(), read(), count.count, twice(21), size('four'));
  console.log(all instanceof WebAssembly.Module, all === await import.source(`${url}/all.wasm`), (await import(`${url}/count.wasm`)) === count);
  console.log(WebAssembly.Module.imports(all), WebAssembly.Module.exports(all));
  await attempt('size of a number', () => size(4));
  await attempt('import of bad', () => import(`${url}/bad.wasm`));
  await attempt('source of bad', () => import.source(`${url}/bad.wasm`));
  await attempt('import of reserved', () => import(`${url}/reserved.wasm`));
  await attempt('import of lost', () => import(`${url}/lost.wasm`));
  await attempt('source of lost', () => import.source(`${url}/lost.wasm`));
  await attempt('source of js', () => import.source(`${url}/js.mjs`));
  await attempt('source of a built-in', () => import.source('node:fs'));
  await attempt('source of nothing', () => import.source(`${url}/nothing.wasm`));
  const Source = Object.getPrototypeOf(WebAssembly.Module);
  console.log(Source.name, Source.length, Object.getOwnPropertyDescriptor(Source.prototype, Symbol.toStringTag).get.call({}));
  await attempt('new source', () => new Source());
} finally {
  rmSync(folder, { recursive: true });
}
