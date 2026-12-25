// What `exports` and `imports` name is a URL: its query and fragment make a module of its own.
import { createRequire } from 'node:module';
import * as a from 'q/a';
import * as b from 'q/b';
import * as c from 'q/c';
import * as plain from 'q/plain';
import * as own from '#own';

console.log(a.url, b.url, c.url, plain.url, own.url, a === plain);
for (const name of ['a', 'b', 'c', 'plain']) {
  const made = await import(`q/${name}`);
  console.log(name, made.url, made === { a, b, c, plain }[name]);
}
console.log(import.meta.resolve('q/c').replace(/.*\//, ''), import.meta.resolve('#own').replace(/.*\//, ''));
const require = createRequire(import.meta.url);
console.log(require('q/cjs'), require.resolve('q/cjs').replace(/.*[\\/]/, ''));
await import('q/gone').catch((error) => console.log(error.code, error.url.replace(/.*\//, '')));
