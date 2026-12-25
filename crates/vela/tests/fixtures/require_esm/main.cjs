// `require` of ES modules: what it finds, what it refuses, and what a failure leaves behind.
const here = (text) => String(text).replaceAll(__dirname, '.');
const attempt = (label, run) => {
  try {
    console.log(label, run());
  } catch (error) {
    console.log(label, here(error), Object.keys(error), error.requireStack?.map(here));
    return error;
  }
};
const computed = (name) => require('./' + name);
console.log(process.features.require_module);

// Only its own `require`, `module` or `exports` makes these ES modules.
attempt('own require', () => require('./own_require.js'));
attempt('own require, computed', () => computed('own_require.js'));
attempt('neither kind', () => computed('neither.js'));
// What the package says goes before the syntax.
for (const name of ['scope/uses_module.js', 'commonjs/has_import.js']) {
  try {
    console.log(name, computed(name));
  } catch (error) {
    console.log(name, error.name);
  }
}

// What a package does not export, and what is not there.
attempt('not exported', () => require('only/x'));
attempt('not exported, computed', () => require(['only', 'y'].join('/')));
attempt('resolve', () => require.resolve(['only', 'z'].join('/')));
for (const name of ['only', 'only/bad']) attempt(name, () => require(name));
for (const name of ['#gone', '#other']) attempt(name, () => require('only/own').get(name));
try { require('on' + 'ly'); } catch (error) { console.log(here(error.path)); }
attempt('no imports', () => require('#no' + 'pe'));
attempt('no guess of .mjs', () => computed('waits'));
attempt('waits', () => require('./waits.mjs'));
attempt('waits, computed', () => computed('waits.mjs'));

// A module that threw throws the same again, whoever asks.
const first = attempt('throws', () => require('./throws.mjs'));
console.log(attempt('again', () => require('./throws.mjs')) === first);
const other = attempt('throws, computed', () => computed('throws_too.mjs'));
console.log(attempt('again, computed', () => computed('throws_too.mjs')) === other);
(async () => {
  for (const name of ['throws.mjs', 'imports_throws.mjs', 'throws_too.mjs']) {
    await import('./' + name).then(
      (ns) => console.log(name, ns),
      (error) => console.log(name, error === first, error === other, error.message),
    );
  }
  await import('./throws.mjs').catch((error) => console.log(error === first));
})();
