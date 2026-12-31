// Random functions with loops, over values at the edges of what machine code holds: what they
// give must not depend on what runs them. The expected output is Node's. `node jit_loops.cjs [seed] [count]`
'use strict';
let seed = Number(process.argv[2] ?? 1);
const count = Number(process.argv[3] ?? 150);
const next = () => ((seed = (Math.imul(seed, 1103515245) + 12345) & 0x7fffffff) >> 8);
const pick = (list) => list[next() % list.length];

const NAMES = ['a', 'b', 'c', 'd'];
const NUMBERS = ['0', '-0', '1', '-1', '2', '3', '7', '31', '32', '0.5', '-1.5', '1e9', '2147483647', '-2147483648', '4294967295', '1e300', '1e-320', 'NaN', 'Infinity', '9007199254740993'];
const VALUES = [...NUMBERS, 'true', 'false', 'null', 'undefined', '"5"', '"x"', '""', '({ valueOf() { calls++; return 3; } })', '[4]', '5n'];

function expression(depth) {
  if (depth === 0) return next() % 3 === 0 ? pick(NUMBERS) : pick([...NAMES, ...NAMES, 'i', 'shared', 'kept']);
  const sub = () => expression(depth - 1);
  switch (next() % 14) {
    case 0: case 1: case 2: return `(${sub()} ${pick(['+', '-', '*'])} ${sub()})`;
    case 3: return `(${sub()} ${pick(['/', '%'])} ${sub()})`;
    case 4: case 5: return `(${sub()} ${pick(['&', '|', '^', '<<', '>>', '>>>'])} ${sub()})`;
    case 6: return `(${sub()} ${pick(['<', '<=', '>', '>=', '===', '!==', '==', '!='])} ${sub()})`;
    case 7: return `(${sub()} ? ${sub()} : ${sub()})`;
    case 8: return `(${pick(['-', '+', '~', '!'])}${sub()})`;
    case 9: return `(${sub()} ${pick(['&&', '||', '??'])} ${sub()})`;
    case 10: return `(${sub()} % ${pick(['2', '3', '-2', '0', '10', '1.5'])})`;
    default: return `(${sub()} ${pick(['+', '-', '*', '&', '|'])} ${pick(['1', '2', '3', '255'])})`;
  }
}

function statement(depth) {
  switch (next() % 11) {
    case 0: return `if (${expression(1)}) { ${statement(0)} } else { ${statement(0)} }`;
    case 1: return `${pick(NAMES)}${pick(['++', '--'])};`;
    case 2: return `shared = ${expression(1)};`;
    case 3: return `kept = ${expression(1)};`;
    case 4: return `if (${expression(1)}) ${pick(['break', 'continue'])};`;
    case 5: if (depth > 0) return `for (let j = 0; j < ${pick(['3', '5', 'i % 4'])}; j++) { ${pick(NAMES)} = ${expression(1)} + j; ${statement(0)} }`;
    // Falls through.
    case 6: return `{ let t = ${expression(1)}; ${pick(NAMES)} = t; last = t; }`;
    default: return `${pick(NAMES)} ${pick(['=', '=', '+=', '-=', '*=', '^=', '|=', '>>>='])} ${expression(2)};`;
  }
}

function made() {
  const body = Array.from({ length: 1 + next() % 5 }, () => statement(1)).join('\n    ');
  return `let calls = 0, shared = ${pick(NUMBERS)};
return function (a, b, c, d, n) {
  let last, kept = ${pick(NUMBERS)};
  const keep = () => kept;
  let i = ${pick(['0', '0', '0', '-3', '2147483600', '0.5'])};
  const end = i + n;
  for (; i < end; i${pick(['++', '++', '++', ' += 2', ' += 0.5'])}) {
    ${body}
  }
  return [a, b, c, d, i, last, shared, keep(), calls];
};`;
}

const shown = (value) => {
  if (Object.is(value, -0)) return '-0';
  if (typeof value === 'bigint') return value + 'n';
  if (typeof value === 'string') return JSON.stringify(value.length > 40 ? value.length + ':' + value.slice(0, 40) : value);
  return typeof value === 'object' && value !== null ? (Array.isArray(value) ? 'array' : 'object') : String(value);
};

for (let at = 0; at < count; at++) {
  const source = made();
  const plain = next() % 3 !== 0;
  const given = Array.from({ length: 4 }, () => pick(plain ? NUMBERS : VALUES));
  // Strings grow without end: not for long loops.
  const rounds = plain ? pick([5, 80, 80, at % 10 === 0 ? 120000 : 300]) : pick([3, 12]);
  let result;
  try {
    const [a, b, c, d] = given.map((text) => (0, eval)(text));
    result = new Function(source)()(a, b, c, d, rounds).map(shown).join(' ');
  } catch (error) {
    result = `${error.name}: ${error.message}`;
  }
  console.log(`${at} ${result}`);
  if (process.argv[4] === String(at)) console.log(source, given, rounds);
}
