'use strict';
// Modules that each import the next, as many as the argument says.
const { mkdtempSync, writeFileSync, rmSync } = require('node:fs');
const { spawnSync } = require('node:child_process');
const { join } = require('node:path');
const { tmpdir } = require('node:os');

const count = Number(process.argv[2]);
const links = {
  plain: (next) => `import { v as w } from '${next}'; export const v = w + 1;`,
  namespace: (next) => `import * as w from '${next}'; export const v = w.v + 1;`,
  passed: (next) => `import { v } from '${next}'; export { v };`,
  star: (next) => `export * from '${next}';`,
};
const run = (name, link, last, entries, length = count) => {
  const folder = mkdtempSync(join(tmpdir(), 'import-chain-'));
  try {
    for (let i = 0; i < length; i++) writeFileSync(join(folder, `m${i}.mjs`), i < length - 1 ? link(`./m${i + 1}.mjs`) : last);
    for (const [kind, extension, text] of entries) {
      const file = join(folder, `${kind}.${extension}`);
      writeFileSync(file, text);
      const { status, signal, stdout } = spawnSync(process.execPath, ['--no-warnings', file], { encoding: 'utf8', env: { ...process.env, LENGTH: length } });
      console.log(name, kind, status, signal, stdout.trim());
    }
  } finally {
    rmSync(folder, { recursive: true });
  }
};
const shown = 'console.log(m.v === process.env.LENGTH - 1 || m.v)';
const failed = 'console.log(e.name, e.message)';
const all = [
  ['static', 'mjs', `import * as m from './m0.mjs'; ${shown};`],
  ['import', 'mjs', `import('./m0.mjs').then((m) => ${shown}, (e) => ${failed});`],
  ['computed', 'cjs', `const name = './m0.mjs'; import(name).then((m) => ${shown}, (e) => ${failed});`],
  ['require', 'cjs', `try { const m = require('./m0.mjs'); ${shown}; } catch (e) { ${failed}; }`],
];
run('plain', links.plain, 'export const v = 0;', all);
run('namespace', links.namespace, 'export const v = 0;', all.slice(0, 1));
run('cycle', links.plain, "import './m0.mjs'; export const v = 0;", all);
run('awaits', links.plain, 'export const v = await 0;', all.slice(0, 3));
run('throws', links.plain, "export const v = 0; throw new RangeError('the last one');", all.slice(1));
// What a name leads to is looked for from each of them.
const some = Math.min(count, 1500);
run('passed', links.passed, 'export const v = 0;', all.slice(0, 1), some);
run('star', links.star, 'export const v = 0;', all.slice(0, 1), some);
