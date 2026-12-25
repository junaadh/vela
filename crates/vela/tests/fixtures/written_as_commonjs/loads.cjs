// Each by `require` and twice by `import()`, none of them known before the program runs.
const attempt = async (how, name, load) => {
  try {
    console.log(how, name, Object.keys(await load('./' + name)));
  } catch (error) {
    console.log(how, name, error?.code, error?.message, Object.keys(Object(error)), error?.requireStack);
  }
};
(async () => {
  for (const name of ['typed/requires.js', 'typed/exports.js', 'requires.mjs', 'exports.mjs', 'imports.mjs', 'other.mjs', 'throws.mjs', 'waits.mjs']) {
    await attempt('require', name, (path) => require(path));
    await attempt('import', name, (path) => import(path));
    await attempt('import', name, (path) => import(path));
    await attempt('require', name, (path) => require(path));
  }
  for (const name of ['awaits_requires.mjs', 'awaits_exports.mjs']) {
    await attempt('import', name, (path) => import(path));
  }
})();
