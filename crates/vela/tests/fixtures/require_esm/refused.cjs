// With `--no-require-module`.
const here = (text) => String(text).replaceAll(__dirname, '.');
console.log(process.features.require_module);
for (const name of ['./waits.mjs', './scope/uses_module.js', './scope/has_import.js']) {
  try {
    console.log(require(name));
  } catch (error) {
    console.log(here(error), error.code);
  }
}
import('./own_require.js').then((ns) => console.log(ns));
