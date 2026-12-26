// Any word can be the name something is exported or imported by, but not that of a variable.
import { let as l, static as s, 'string name' as n, if as i } from './names.mjs';
import * as again from './again.mjs';
import * as names from './names.mjs';

console.log(l, s, n, i, Object.keys(names).join(), Object.keys(again).join(), again.interface.await, again.let);

const url = (text) => 'data:text/javascript,' + encodeURIComponent(text);
const from = url('const q = 7; export { q as let, q as static, q as yield };');
for (const text of [
  'export { let };',
  'export { let as x };',
  `import { let } from "${from}";`,
  `import * as static from "${from}";`,
  'const x = 1; export { x as let }; var yield = 1;',
  'export { if };',
  'export { default };',
  'export const static = 1;',
  `import { eval } from "${from}";`,
  `export { let as if } from "${from}";`,
]) {
  await import(url(text)).then((found) => console.log(Object.keys(found)), (error) => console.log(`${error.name}: ${error.message}`));
}
