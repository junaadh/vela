// What a module that cannot be linked throws, to import() and as an uncaught error.
import { spawnSync } from 'node:child_process';

const here = import.meta.url.slice(0, import.meta.url.lastIndexOf('/'));
const plain = (text) => text.replaceAll(here, '<url>').replaceAll(import.meta.dirname, '<dir>');
/** Without the frames, which name the inside of the loader. */
const head = (text) => plain(text).split('\n').filter((line) => !line.startsWith('    at ')).join('\n');

const names = ['named', 'default', 'commonjs', 'reexport', 'builtin', 'json', 'syntax', 'missing', 'package', 'twice', 'deep', 'broken'];
for (const name of names) {
  console.log(`== ${name}`);
  await import(`./${name}.mjs`).catch((error) => {
    console.log(head(error.stack));
    console.log(Object.getOwnPropertyNames(error).sort(), error.name, plain(error.message), error.code, plain(`${error.url}`));
  });
  const { status, stderr } = spawnSync(process.execPath, [`${name}.mjs`], {
    cwd: import.meta.dirname, encoding: 'utf8', env: { ...process.env, VELA_ERRORS: 'node' },
  });
  // Node shows a line of its own library above an error with a code.
  const from = stderr.search(/^\w*Error \[/m);
  console.log(status, head(from < 0 ? stderr : stderr.slice(from)).replace(/ \{$/m, '').replace(/Node\.js v.*/, 'Node.js').trimEnd());
}
