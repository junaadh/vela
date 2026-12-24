// Of several imports a module does not have, the error names the first by local name.
const sources = [
  'import { q, w, e, r, t } from "node:path";',
  'import { join, z9, a1, m5, sep, b2 } from "node:path";',
  'import { zz as a, yy as b, xx as c, ww as d } from "node:path";',
  'import { join } from "node:path"; import { n4, n3, n2, n1 } from "node:url";',
  'import * as os from "node:os"; import { v, u, s } from "node:os"; import { k } from "node:path";',
  'import { zz, abcd, b, Z, $x, _y } from "node:path";',
  'import { zz, abcd, b } from "node:path";',
  'import { ab, abc, B, é, ñ1 } from "node:path";',
  'import { é, ñ1, 名, z } from "node:path";',
  'import { é, 名 } from "node:path";',
  'import { zz as b, aa as c } from "node:path"; import { q as a } from "node:url";',
];
(async () => {
  for (let round = 0; round < 4; round++) {
    for (const source of sources) {
      try {
        await import('data:text/javascript,' + encodeURIComponent(source + '//' + round));
        console.log('loaded');
      } catch (error) {
        console.log(error.name, error.message);
      }
    }
  }
})();
