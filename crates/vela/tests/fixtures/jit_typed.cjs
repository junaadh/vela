// Random functions with loops over typed arrays, Buffer and Math, over every kind, at the edges of
// their bounds and values, with buffers detached, resized and replaced between and inside loops:
// what they give must not depend on what runs them. The expected output is Node's.
// `node jit_typed.cjs [seed] [count]`
'use strict';
let seed = Number(process.argv[2] ?? 1);
const count = Number(process.argv[3] ?? 150);
const next = () => ((seed = (Math.imul(seed, 1103515245) + 12345) & 0x7fffffff) >> 8);
const pick = (list) => list[next() % list.length];

const KINDS = ['Int8Array', 'Uint8Array', 'Uint8ClampedArray', 'Int16Array', 'Uint16Array', 'Int32Array', 'Uint32Array', 'Float32Array', 'Float64Array'];
const NUMBERS = ['0', '-0', '1', '-1', '2', '0.5', '1.5', '2.5', '-0.5', '127', '128', '255', '256', '254.5', '255.5', '32767', '32768', '65535', '65536', '2147483647', '2147483648', '-2147483649', '4294967295', '4294967296', '1e9', '1e20', '-1e20', '1e300', '3.4e38', '3.5e38', '1e-46', 'NaN', '-NaN', 'Infinity', '-Infinity', '16777217', '0.1'];
const NAMES = ['s', 't'];
const ARRAYS = ['a', 'b'];

function index(depth) {
  switch (next() % 10) {
    case 0: return 'i - 1';
    case 1: return 'i + 1';
    case 2: return pick(['0', '1', '-1', '-0', '1.5', '100000', '4294967296', 'NaN', 'a.length', 'a.length - 1']);
    case 3: if (depth > 0) return `(${value(depth - 1)}) & 15`;
    // Falls through.
    case 4: return 'i >>> 1';
    default: return 'i';
  }
}

function value(depth) {
  if (depth === 0) return pick([...NUMBERS, 'i', 's', 't', 'i', 'i']);
  const sub = () => value(depth - 1);
  switch (next() % 14) {
    case 0: case 1: case 2: return `${pick(ARRAYS)}[${index(depth - 1)}]`;
    case 3: return `(${sub()} ${pick(['+', '-', '*', '/', '%'])} ${sub()})`;
    case 4: return `(${sub()} ${pick(['&', '|', '^', '<<', '>>', '>>>'])} ${sub()})`;
    case 5: return `Math.imul(${sub()}, ${sub()})`;
    case 6: return `Math.${pick(['fround', 'clz32', 'sqrt', 'abs', 'floor', 'ceil', 'trunc'])}(${sub()})`;
    case 7: return `Math.${pick(['min', 'max'])}(${sub()}, ${sub()})`;
    case 8: return `${pick(ARRAYS)}.length`;
    case 9: return `(- ${sub()})`;
    case 10: return `(${sub()} ${pick(['<', '===', '>='])} ${sub()} ? ${sub()} : ${sub()})`;
    case 11: return `f(${sub()}, ${sub()})`;
    default: return `${pick(ARRAYS)}[i]`;
  }
}

function statement(depth) {
  switch (next() % 12) {
    case 0: case 1: case 2: return `${pick(ARRAYS)}[${index(1)}] = ${value(2)};`;
    case 3: return `${pick(ARRAYS)}[i] ${pick(['+=', '-=', '*=', '^=', '|='])} ${value(1)};`;
    case 4: case 5: return `${pick(NAMES)} ${pick(['=', '+=', '+=', '^='])} ${value(2)};`;
    case 6: return `if (${value(1)}) { ${statement(0)} } else { ${statement(0)} }`;
    case 7: if (depth > 0) return `for (const x of ${pick(ARRAYS)}) { ${pick(NAMES)} = (${pick(NAMES)} + x) % 1000003; ${statement(0)} }`;
    // Falls through.
    case 8: if (depth > 0) return `for (let j = 0; j < ${pick(ARRAYS)}.length; j++) { ${pick(NAMES)} += ${pick(ARRAYS)}[j]; }`;
    // Falls through.
    case 9: return `s = Math.imul(s ^ ${pick(ARRAYS)}[i], 16777619);`;
    default: return `${pick(NAMES)} += ${pick(ARRAYS)}[${index(1)}];`;
  }
}

// What happens to a buffer in the middle of a loop, by a call that most rounds do not make.
const EVENTS = [
  'a.buffer.transfer()', 'b.buffer.transfer()', 'a.buffer.resizable && a.buffer.resize(8)', 'a.buffer.resizable && a.buffer.resize(a.buffer.maxByteLength)',
  'b.buffer.resizable && b.buffer.resize(0)', 'swap()', 'a = b', 'b = made(3)', 'a = [1, 2.5, 3]', 'a = a.subarray(1)',
];

function made() {
  const body = Array.from({ length: 1 + next() % 4 }, () => statement(1)).join('\n    ');
  const event = next() % 3 === 0 ? `if (i === ${pick(['0', '3', '17', '200'])}) { ${pick(EVENTS)}; }` : '';
  const first = next() % 2 === 0;
  return `const f = (x, y) => ${pick(['x + y', 'Math.imul(x, y)', 'Math.imul(x + 1, y) + Math.clz32(x)', 'Math.fround(x * y)', 'x < y ? a[0] : b[1]', 'a.length + x', 'Math.max(x, Math.floor(y / 3))'])};
  return function (n) {
    let s = ${pick(['0', '5', '2166136261'])}, t = 0;
    const swap = () => { const c = a; a = b; b = c; };
    for (let i = 0; i < n; i++) {
      ${first ? event : ''}
      ${body}
      ${first ? '' : event}
    }
    return [s, t];
  };`;
}

const shown = (value) => (Object.is(value, -0) ? '-0' : String(value));
const contents = (array) => {
  let hash = 0;
  let text = '';
  for (let i = 0; i < array.length; i++) {
    const element = shown(array[i]);
    for (let j = 0; j < element.length; j++) hash = (Math.imul(hash, 31) + element.charCodeAt(j)) | 0;
    if (i < 6) text += element + ',';
  }
  return `${array.constructor.name}(${array.length}) ${text}#${hash}`;
};

function array() {
  const kind = pick([...KINDS, ...KINDS, ...KINDS, 'Buffer', 'Float16Array', 'BigInt64Array']);
  const length = pick([0, 1, 7, 16, 16, 100, 300]);
  const source = pick(['own', 'own', 'own', 'offset', 'resizable', 'tracking', 'shared']);
  return { kind, length, source, fill: Array.from({ length: 12 }, () => pick(NUMBERS)) };
}

function build({ kind, length, source, fill }) {
  let result;
  if (kind === 'Buffer') {
    result = Buffer.from(Array.from({ length }, (_, i) => i * 37));
  } else {
    const C = globalThis[kind];
    const bytes = length * C.BYTES_PER_ELEMENT;
    if (source === 'offset') result = new C(new ArrayBuffer(bytes + 16), 8, length);
    else if (source === 'resizable') result = new C(new ArrayBuffer(bytes, { maxByteLength: bytes * 2 + 16 }), 0, length);
    else if (source === 'tracking') result = new C(new ArrayBuffer(bytes, { maxByteLength: bytes * 2 + 16 }));
    else if (source === 'shared') result = new C(new SharedArrayBuffer(bytes));
    else result = new C(length);
  }
  for (let i = 0; i < result.length; i++) {
    const number = Number(fill[i % fill.length]);
    result[i] = kind === 'BigInt64Array' ? BigInt(i) : number;
  }
  return result;
}

for (let at = 0; at < count; at++) {
  const source = made();
  const given = [array(), array()];
  // Some with two of a kind, as most programs have.
  if (next() % 2 === 0) given[1] = { ...given[0] };
  const rounds = pick([3, 20, 100, 100, 300, at % 10 === 0 ? 10000 : 500]);
  let result;
  let held;
  try {
    const run = new Function('a', 'b', 'made', `${source.replace('return function (n) {', 'const run = function (n) {')}
  return (n) => [run(n), a, b];`)(build(given[0]), build(given[1]), (n) => new Int32Array(n).fill(at));
    const [values, a, b] = run(rounds);
    result = values.map(shown).join(' ');
    held = `${contents(a)} ${contents(b)}`;
  } catch (error) {
    result = error.name;
    held = '';
  }
  console.log(`${at} ${result} ${held}`);
  if (process.argv[4] === String(at)) console.log(source, given, rounds);
}
