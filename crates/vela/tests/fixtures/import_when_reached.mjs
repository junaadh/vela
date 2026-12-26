// What an `import()` asks for is read when it runs: a file can be made, changed or broken before.
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';

const dir = mkdtempSync(join(tmpdir(), 'vela-reached-'));
const put = (name, text) => writeFileSync(join(dir, name), text);
try {
  // All that these ask for is there and compiles before they run.
  put('main.mjs', `
    import { writeFileSync } from 'node:fs';
    const put = (name, text) => writeFileSync(new URL(name, import.meta.url), text);
    put('./changed.mjs', 'export const value = "after";');
    put('./deep.mjs', 'export const value = "deep after";');
    export const changed = (await import('./changed.mjs')).value;
    export const through = (await import('./through.mjs')).value;
    const same = await import('./changed.mjs');
    export const once = same === await import('./changed.mjs') && same === await import('./' + 'changed.mjs');
  `);
  put('other.mjs', `
    import { writeFileSync } from 'node:fs';
    const early = () => import('./made.mjs').then((m) => m.value, (error) => error.code);
    export const missing = await early();
    writeFileSync(new URL('./made.mjs', import.meta.url), 'export const value = "made";');
    export const made = await early();
    export const broken = await import('./broken.mjs').catch((error) => error.name);
  `);
  put('changed.mjs', 'export const value = "before";');
  put('deep.mjs', 'export const value = "deep before";');
  put('through.mjs', 'export { value } from "./deep.mjs";');
  put('broken.mjs', 'export const = 1;');
  const load = (name) => import(pathToFileURL(join(dir, name)));
  const { changed, through, once } = await load('main.mjs');
  const { missing, made, broken } = await load('other.mjs');
  console.log(changed, '|', through, '|', once, '|', missing, '|', made, '|', broken);
} finally {
  rmSync(dir, { recursive: true });
}
