// What `options.paths` is not a list of is refused, and an empty file is a CommonJS module.
const Module = require('node:module');
const { mkdtempSync, rmSync, writeFileSync } = require('node:fs');
const { join } = require('node:path');
for (const paths of ['foo', {}, 5, null]) {
  for (const run of [() => require.resolve('./x', { paths }), () => Module._resolveFilename('./x', module, false, { paths })]) {
    try { console.log(run()); } catch (error) { console.log(error.name, error.code, error.message); }
  }
}
const folder = mkdtempSync(join(require('node:os').tmpdir(), 'vela-require-'));
const empty = join(folder, 'empty.js');
writeFileSync(empty, '');
const hooks = Module.registerHooks({ load(url, context, next) {
  const result = next(url, context);
  if (url.endsWith('empty.js')) console.log(result.format, result.source?.length);
  return result;
} });
import(empty).then((namespace) => {
  console.log(namespace.default);
  hooks.deregister();
  rmSync(folder, { recursive: true });
});
