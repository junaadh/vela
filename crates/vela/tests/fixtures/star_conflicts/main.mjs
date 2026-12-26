// Two `export *` that have different bindings of a name: the name is not exported.
import * as stars from './stars.mjs';
console.log(Object.keys(stars), stars.both);
for (const file of ['./imports.mjs', './passes_on.mjs', './writes.mjs']) {
  await import(file).catch((error) => console.log(error.name, error.message));
}
