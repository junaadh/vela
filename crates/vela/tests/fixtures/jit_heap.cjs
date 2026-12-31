// As jit_loops.cjs, for loops that read and write arrays and objects of every kind. The expected
// output is Node's. `node jit_heap.cjs [seed] [count]`
'use strict';
let seed = Number(process.argv[2] ?? 1);
const count = Number(process.argv[3] ?? 150);
const next = () => ((seed = (Math.imul(seed, 1103515245) + 12345) & 0x7fffffff) >> 8);
const pick = (list) => list[next() % list.length];

let calls = 0;
const ARRAYS = [
  '[1, 2, 3, 4, 5, 6, 7, 8]', '[0.5, 1.5, -0, NaN, 1e10, 3]', '[1, 0.5, 2, "x", 4, null, undefined, true]', '[1, , 3, , 5]', '[]', '[true, false, true]',
  'Object.freeze([1, 2, 3, 4])', 'Object.seal([4, 3, 2, 1])', 'Object.preventExtensions([7, 8, 9])', '(() => { const a = [1, 2, 3]; a[5000] = 9; return a; })()',
  'new Array(6)', 'new Array(20).fill(7)', 'new Uint8Array([250, 251, 252, 1, 2])', 'new Float64Array([0.5, 1, 2])', '"a string"', '({ 0: 5, 1: 6, length: 2 })',
  '(() => { const a = [1, 2, 3, 4]; Object.defineProperty(a, 1, { get() { calls++; return 9; }, set(v) { calls += 100; }, configurable: true }); return a; })()',
  'new (class extends Array {})(1, 2, 3, 4)', '[[1], [2], [3]]', '[{ v: 1 }, { v: 2 }]', '[2147483647, -2147483648, 5]', 'new Proxy([1, 2, 3], {})', '(() => { const a = [1, 2, 3]; a.v = 4; return a; })()',
];
const OBJECTS = [
  '({ v: 1, w: 2 })', '({ w: 0.5, v: -0 })', '({ v: "s", w: null })', '({ get v() { calls++; return 3; }, set v(x) { calls += 10; }, w: 1 })', '({ w: 1 })',
  'Object.create({ v: 5, w: 6 })', 'Object.freeze({ v: 1, w: 2 })', 'new (class { v = 1; w = 2; #x = 3; })()', '[1, 2, 3]', '({ v: undefined, w: true })',
  'Object.defineProperty({ w: 1 }, "v", { value: 8 })', '({ v: 2147483647, w: 1 })', 'new Proxy({ v: 1, w: 2 }, {})', 'Object.create({ set v(x) { calls += 1000; }, get v() { return 1; } }, { w: { value: 3, writable: true } })',
];
const KEYS = ['i', 'i', 'i', 'i', 'i % 4', 'i - 1', 'i + 1', 'n - i', 'i & 3', '0', 'a.length - 1', 'i / 2', '-0', '"1"', 'x'];

const value = () => pick(['x', 'y', 'i', 'i * 0.5', 'x + 1', 'y * 2', '-1', '0.25', 'true', 'undefined', 'x + y', 'a.length', 'o.v', 'a[i]', '(x | 0)', '"t"']);
const array = () => pick(['a', 'a', 'a', 'b']);
const object = () => pick(['o', 'o', 'o', 'p', 'list[i % list.length]']);
const field = () => pick(['v', 'v', 'w']);
function statement() {
  switch (next() % 19) {
    case 0: case 1: case 2: return `x = ${array()}[${pick(KEYS)}];`;
    case 3: return `x += ${array()}[${pick(KEYS)}];`;
    case 4: case 5: return `${array()}[${pick(KEYS)}] = ${value()};`;
    case 6: return `${array()}[${pick(KEYS)}]${pick(['++', ' += 1', ' -= y', ' *= 2'])};`;
    case 7: case 8: return `y = ${object()}.${field()};`;
    case 9: case 10: return `${object()}.${field()} = ${value()};`;
    case 11: return `${object()}.${field()}${pick(['++', ' += 1', ' += x'])};`;
    case 12: return `x = ${array()}.length;`;
    case 13: return `if (x ${pick(['===', '!==', '==', '!='])} ${pick(['undefined', 'null', 'true', 'false', '""', '3'])}) y = ${value()}; else x = ${value()};`;
    case 14: return `for (const e of ${pick(['a', 'b', 'list'])}) { ${pick(['x = e;', 'y += e === x ? 1 : 0;', 'if (e === y) break;', 'x = typeof e === "object" ? 1 : e;'])} if (++turns > 400) break; }`;
    case 15: return `if (i === ${pick(['2', '5'])}) ${pick(['o.extra = 1', 'delete o.w', 'a.length = 2', 'a[a.length + 3] = 1', 'Object.freeze(b)', 'b = a', 'o = p', 'Object.setPrototypeOf(o, { v: 77 })', 'a = [i, 0.5, "z"]', 'delete a[1]'])};`;
    case 16: return `for (let j = 0; j < ${pick(['3', 'a.length', 'b.length'])} && j < 9; j++) { x = a[j]; b[j] = ${value()}; }`;
    case 17: return `held = o.w; o.w = x;`;
    default: return `x = ${value()};`;
  }
}

const shown = (value, depth = 0) => {
  if (Object.is(value, -0)) return '-0';
  if (typeof value === 'string') return JSON.stringify(value.length > 30 ? value.length + ':' + value.slice(0, 30) : value);
  if (typeof value !== 'object' || value === null) return String(value);
  if (depth > 2) return '...';
  const keys = Object.keys(value);
  return `${Array.isArray(value) ? 'A' + value.length : 'O'}{${keys.slice(0, 12).map((key) => key + ':' + shown(value[key], depth + 1)).join()}${keys.length > 12 ? ',+' + (keys.length - 12) : ''}}`;
};

for (let at = 0; at < count; at++) {
  const body = Array.from({ length: 1 + next() % 4 }, statement).join('\n    ');
  const source = `'use strict'; return function (a, b, o, p, n) {
  let x = ${pick(['0', '0.5', '1', '"s"', 'undefined'])}, y = 0, turns = 0, held;
  const list = [o, p, o];
  for (let i = ${pick(['0', '0', '0', '-1', '1'])}; i < n; i++) {
    ${body}
  }
  return [x, y, held, a, b, o, p];
};`;
  const given = [pick(ARRAYS), pick(ARRAYS), pick(OBJECTS), pick(OBJECTS)];
  const setter = at % 9 === 0;
  if (setter) Object.defineProperty(Array.prototype, 9, { set(v) { calls += 7; }, get() { return 'inherited'; }, configurable: true });
  const same = next() % 5 === 0;
  const rounds = pick([6, 12, 60, at % 12 === 0 ? 110000 : 200]);
  calls = 0;
  let result, values;
  const [a, b, o, p] = given.map((text) => (0, eval)(text.replace(/calls/g, 'globalThis.calls')));
  globalThis.calls = 0;
  const now = process.argv[4] === String(at);
  if (now) console.log(source, given, rounds, same, setter);
  try {
    values = new Function(source)()(a, same ? a : b, o, same ? o : p, rounds);
    result = '';
  } catch (error) {
    values = [a, b, o, p];
    result = `${error.name}: ${error.message} `;
  }
  if (setter) delete Array.prototype[9];
  result += values.map((value) => shown(value)).join(' ');
  console.log(`${at} ${globalThis.calls} ${result}`);
}
