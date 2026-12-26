// Each of these on a deferred namespace of its own: some run the module.
import { t } from './log.mjs';
import defer * as a0 from './a.mjs?0';
import defer * as a1 from './a.mjs?1';
import defer * as a2 from './a.mjs?2';
import defer * as a3 from './a.mjs?3';
import defer * as a4 from './a.mjs?4';
import defer * as a5 from './a.mjs?5';
import defer * as a6 from './a.mjs?6';
import defer * as a7 from './a.mjs?7';
import defer * as a8 from './a.mjs?8';
import defer * as a9 from './a.mjs?9';
import defer * as a10 from './a.mjs?10';
import defer * as a11 from './a.mjs?11';
import defer * as a12 from './a.mjs?12';
import defer * as a13 from './a.mjs?13';
import defer * as a14 from './a.mjs?14';
import defer * as a15 from './a.mjs?15';
import defer * as a16 from './a.mjs?16';
import defer * as a17 from './a.mjs?17';
import defer * as a18 from './a.mjs?18';
import defer * as a19 from './a.mjs?19';
import defer * as a20 from './a.mjs?20';
const operations = [
  [a0, 'get', (a) => a.zz],
  [a1, 'index', (a) => a[0]],
  [a2, 'in', (a) => 'zz' in a],
  [a3, 'in own', (a) => 'n' in a],
  [a4, 'descriptor', (a) => Object.getOwnPropertyDescriptor(a, 'n')],
  [a5, 'hasOwn', (a) => Object.hasOwn(a, 'n')],
  [a6, 'delete', (a) => Reflect.deleteProperty(a, 'zz')],
  [a7, 'delete own', (a) => delete a.n],
  [a8, 'keys', (a) => Object.keys(a)],
  [a9, 'for in', (a) => { const keys = []; for (const key in a) { keys.push(key); } return keys; }],
  [a10, 'spread', (a) => ({ ...a }).n],
  [a11, 'JSON', (a) => JSON.stringify(a)],
  [a12, 'frozen', (a) => Object.isFrozen(a)],
  [a13, 'sealed', (a) => Object.isSealed(a)],
  [a14, 'inherited', (a) => Object.create(a).n],
  [a15, 'inherited tag', (a) => Object.create(a)[Symbol.toStringTag]],
  [a16, 'destructured', (a) => { const { n } = a; return n; }],
  [a17, 'call', (a) => a.f()],
  [a18, 'optional', (a) => a?.n],
  [a19, 'typeof', (a) => typeof a.n],
  [a20, 'same', (a) => a === a],
];
for (const [namespace, name, operation] of operations) { t(name, () => operation(namespace)); }
