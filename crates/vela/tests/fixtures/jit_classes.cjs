// As jit_loops.cjs, for what the second compiler takes for granted: classes whose methods are
// replaced while they run, objects of few structures that change, small functions that call small
// functions, numbers at the edges, closures, try, recursion and arrays with holes. The expected output
// is Node's. `node jit_classes.cjs [seed] [count]`; a third number prints that program and all it gave.
'use strict';
let seed = Number(process.argv[2] ?? 1);
const count = Number(process.argv[3] ?? 40);
const only = process.argv[4] === undefined ? -1 : Number(process.argv[4]);
const next = () => ((seed = (Math.imul(seed, 1103515245) + 12345) & 0x7fffffff) >> 8);
const pick = (list) => list[next() % list.length];
const chance = (n) => next() % n === 0;

const EDGES = ['0', '1', '-1', '2', '3', '7', '31', '32', '65536', '2147483647', '-2147483648', '2147483646', '4294967295', '1073741824', '-0', '0.5', '1.5', 'NaN', 'Infinity', '1e21', '9007199254740993'];
const OTHERS = ['"1"', '"s"', '""', 'true', 'false', 'null', 'undefined', '10n'];
const FIELDS = ['x', 'y', 'w'];
const value = () => (chance(6) ? pick(OTHERS) : pick(EDGES));
const usual = () => pick(['1', '2', '3', '7', '100', '5']);

// An expression of pure parts: what a function put in its caller may have.
function pure(vars, deep) {
  if (deep <= 0 || chance(3)) return chance(4) ? pick(chance(5) ? OTHERS : EDGES) : pick(vars);
  const inner = () => pure(vars, deep - 1);
  switch (next() % 14) {
    case 0: case 1: case 2: case 3: return `(${inner()} ${pick(['+', '+', '-', '*', '*', '/', '%'])} ${inner()})`;
    case 4: return `(${inner()} ${pick(['&', '|', '^', '<<', '>>', '>>>'])} ${inner()})`;
    case 5: return `(${inner()} ${pick(['<', '<=', '>', '>=', '===', '!==', '==', '!='])} ${inner()})`;
    case 6: return `(${inner()} ? ${inner()} : ${inner()})`;
    case 7: return `(${pick(['-', '+', '!', '~', 'typeof '])}${pick(vars)})`;
    case 8: return `(${inner()} ${pick(['&&', '||', '??'])} ${inner()})`;
    case 9: return pick(vars) === 'i' ? 'list[i]' : `list[${pick(['0', '1', '3', '9', '-1', '(' + inner() + ' & 7)', pick(vars), '(' + pick(vars) + ' / 2)'])}]`;
    case 10: return `Math.${pick(['abs', 'floor', 'ceil', 'sqrt', 'trunc'])}(${inner()})`;
    case 11: return chance(2) ? `Math.${pick(['min', 'max', 'imul'])}(${inner()}, ${inner()})` : `${pick(vars)}.length`;
    default: return pick(vars);
  }
}

const METHODS = ['m0', 'm1', 'm2', 'm3'];
const FUNCTIONS = ['f0', 'f1', 'f2'];
// A method: m0 and m1 are pure, the others write and call.
function method(at, owner) {
  const reads = ['a', 'b', 'this.x', 'this.y', 'this.w'];
  if (at === 0) return `m0(a, b) { return ${pure(reads, 2)}; }`;
  if (at === 1) {
    return pick([
      () => `m1(a, b) { return ${pure([...reads, 'this.m0(a, b)'], 2)}; }`,
      () => `m1(a, b) { if (${pure(reads, 1)}) return this.m0(b, a); return ${pure(reads, 2)}; }`,
      () => `m1(a, b) { a = ${pure(reads, 1)}; const t = g0(a, b); return ${pure([...reads, 't', 't'], 2)}; }`,
      () => (owner ? `m1(a, b) { return super.m1(a, b) + this.m0(b, a); }` : `m1(a, b) { return g1(this, a) + ${pick(reads)}; }`),
    ])();
  }
  const body = Array.from({ length: 1 + next() % 4 }, () => statement(1)).join('\n      ');
  return `m${at}(a, b) {
      let t = ${pick(['a', 'b', 'this.x', '0', '1', '0.5'])}, o = this;
      ${body}
      return ${pure(['a', 'b', 't', 'o.x', 'o.y', 'this.x'], 2)};
    }`;
}

function statement(deep) {
  const vars = ['a', 'b', 't', 'o.x', 'o.y', 'this.x', 'this.w'];
  const e = () => pure(vars, 2);
  const inner = () => (deep > 0 ? statement(deep - 1) : `t = ${e()};`);
  switch (next() % 22) {
    case 16: return `{ let k = ${e()} / ${e()}; t = k; k = ${pick(['1', '0', '2', 'b & 3'])}; t = list[k]; }`;
    case 17: return `list[${pick(['0', '1', '3', 'a & 7', 'list.length', 't & 3', 'b / 2'])}] = ${e()};`;
    case 18: return `t = ${e()}; ${pick(['', 'o.x = t;'])} t = ${pick(['0', '1', '2', '3'])}; t = list[t];`;
    case 19: return `if (list.length < 20) list.push(${e()});`;
    case 20: return `for (const v of list) t ${pick(['+=', '^=', '*='])} v;`;
    case 21: return `{ const s = [${e()}, , ${e()}]; s[${pick(['1', '3', 'a & 3'])}] = t; t = s[${pick(['0', '1', '2', 'b & 3'])}] ?? s.length; }`;
    case 0: return `t = ${e()};`;
    case 1: return `${pick(['a', 'b'])} = ${e()};`;
    case 2: return `t ${pick(['+=', '-=', '*=', '|=', '^=', '>>>=', '<<=', '%='])} ${e()};`;
    case 3: return pick(['t++;', '++a;', 't--;', 'b--;', 'o.x++;', 'this.w--;']);
    case 4: return `${pick(['this', 'o'])}.${pick(FIELDS)} = ${e()};`;
    case 5: return `for (let i = 0; i < ${1 + next() % 5}; i++) { t ${pick(['+=', '^=', '-=', '*='])} ${pure([...vars, 'i'], 2)}; ${inner()} }`;
    case 6: return `if (${e()}) { ${inner()} } else { ${inner()} }`;
    case 7: return `t = ${pick(['this', 'o'])}.${pick(['m0', 'm1'])}(${e()}, ${e()});`;
    case 8: return `t = ${pick(['g0', 'g1', 'g2'])}(${pick(['o', 'this', 'other', 'a'])}, ${e()}${pick(['', ', t', ', t, b'])});`;
    case 9: return `o = ${pick(['this', 'other', 'spare'])};`;
    // What changes objects while their code runs.
    case 10: return 'poke(o);';
    case 11: return `t = [o.x, t, , b][${pick(['0', '1', '2', 'a & 3', 'b'])}];`;
    case 12: return `t = made(${e()})(${e()});`;
    case 13: return `if (t === ${pick(EDGES)} || o.x > ${pick(EDGES)}) return t;`;
    case 14: return `try { t = ${pick(['this', 'o'])}.${pick(['m0', 'm1'])}(a, t); ${inner()} } catch (error) { t = error.name; }`;
    default: return `t = (() => ${e()})();`;
  }
}

// What poke does at the times it does anything.
function change() {
  const target = pick(['A.prototype', 'B.prototype', 'C.prototype']);
  const field = pick(FIELDS);
  const m = pick(['m0', 'm1']);
  switch (next() % 16) {
    case 0: return `${target}.${m} = function (a, b) { return ${pure(['a', 'b', 'this.x', 'this.y'], 2)}; };`;
    case 1: return `delete ${target}.${m};`;
    case 2: return `${target}.${m} = saved.${m};`;
    case 3: return `o.${field} = ${value()};`;
    case 4: return `delete o.${field};`;
    case 5: return `o.extra${next() % 3} = 1;`;
    case 6: return `if (!Object.isFrozen(o)) Object.defineProperty(o, '${field}', { get() { return ${value()}; }, set(v) { this.seen = v; }, configurable: true });`;
    case 7: return 'Object.freeze(o);';
    case 8: return `if (Object.isExtensible(o)) Object.setPrototypeOf(o, ${target});`;
    case 9: return `o.${m} = ${pick(['(a, b) => a', 'saved.m0', 'g2', '5', 'Math.max'])};`;
    case 10: return `${target}.${field} = ${value()};`;
    case 11: return `g${next() % 3} = (p, q) => ${pure(['q', 'p.x'], 2)};`;
    case 12: return `objects[${next() % 4}] = new ${pick(['A', 'B', 'C'])}(${value()}, ${value()});`;
    case 13: return 'spare = { y: o.y, x: o.x, w: 1, m0: saved.m0, m1: saved.m1 };';
    case 14: return `made = (k) => (v) => ${pure(['k', 'v'], 2)};`;
    default: return `for (let i = 0; i < 300; i++) garbage = { i, s: 'x'.repeat(40), a: [i] };`;
  }
}

// A function of locals and an array only, which the second compiler can have in registers all through.
function kernel(name) {
  const vars = ['p', 'q', 'u', 'v', 'w'];
  const any = () => pick(vars);
  const atom = () => (chance(3) ? pick(chance(4) ? OTHERS : EDGES) : any());
  const index = () => pick(['0', '1', '2', '3', any(), `(${any()} & 3)`, `(${any()} / 2)`, `(${any()} % 4)`, 'a.length - 1', 'i']);
  const line = (deep) => {
    switch (next() % 14) {
      case 0: case 1: return `${any()} = ${atom()} ${pick(['+', '-', '*', '/', '%', '&', '|', '^', '<<', '>>', '>>>'])} ${atom()};`;
      case 2: return `${any()} ${pick(['+=', '-=', '*=', '/=', '%=', '&=', '|=', '^=', '>>>='])} ${atom()};`;
      case 3: return `${any()} = a[${index()}];`;
      case 4: return `a[${index()}] = ${any()};`;
      case 5: return `${any()} = ${pick(['-', '+', '!', '~', 'typeof ', ''])}${atom()};`;
      case 6: return pick([`${any()}++;`, `${any()}--;`, `++${any()};`]);
      case 7: return `${any()} = ${atom()} ${pick(['<', '<=', '>', '>=', '===', '!==', '==', '!='])} ${atom()};`;
      case 8: return deep > 0 ? `if (${atom()} ${pick(['<', '>=', '===', '!=', '&&', '||'])} ${atom()}) { ${line(deep - 1)} ${line(deep - 1)} } else { ${line(deep - 1)} }` : `${any()} = ${any()};`;
      case 9: return deep > 0 ? `for (let j = 0; j < ${1 + next() % 5}; j++) { ${line(deep - 1)} ${line(deep - 1)} }` : `${any()} = ${atom()};`;
      case 10: return `${any()} = a.length;`;
      case 11: return `${any()} = Math.${pick(['floor', 'abs', 'sqrt', 'trunc', 'ceil'])}(${atom()});`;
      case 12: return `${any()} = g0(${atom()}, ${atom()}, ${atom()});`;
      default: return `${any()} = ${atom()};`;
    }
  };
  const body = Array.from({ length: 3 + next() % 8 }, () => line(2)).join('\n      ');
  const text = `function ${name}(a, p, q) {
    let u = ${pick(['0', 'p', '1.5', 'a[0]'])}, v = ${pick(['1', 'q', '0', 'a[1]'])}, w = ${pick(['2', '0.5', 'p', 'true'])};
    for (let i = 0; i < ${1 + next() % 4}; i++) {
      ${body}
    }
    return [u, v, w, p, q];
  }`;
  return text;
}

function program() {
  const classes = ['A', 'B', 'C'].map((name, n) => {
    const base = n === 0 || (n === 2 && chance(3)) ? '' : ' extends A';
    const own = n === 0 ? METHODS : METHODS.filter(() => chance(3));
    const build = base
      ? `constructor(x, y) { super(${pick(['x, y', 'y, x', 'x'])}); ${chance(2) ? 'this.z = this.x;' : ''} }`
      : `constructor(x, y) { this.x = x; this.y = y; this.w = ${usual()}; }`;
    return `class ${name}${base} {
    ${build}
    ${own.map((m) => method(METHODS.indexOf(m), base !== '')).join('\n    ')}
  }`;
  });
  const functions = [
    `function g0(p, q, r) { return ${pure(['p', 'q', 'r'], 2)}; }`,
    `function g1(p, q) { return ${pick(['p.x', 'p.y', 'p.w'])} ${pick(['+', '*', '-', '<', '|', '>>>'])} ${pick(['q', 'g0(q, p.x)', 'p.m0(q, q)'])}; }`,
    `function g2(p, q) { ${pick([
      'return q <= 0 || q > 12 || q !== (q | 0) ? q : g2(p, q - 1) + 1;',
      'return p === undefined ? q : g0(p, q, g1(p, q));',
      'q = q + 1; return arguments.length + q;',
      'let s = q; for (let i = 0; i < 4; i++) s = (s + i * q) | 0; return s;',
      'return p.m0(q, g0(q, q)) + p.m1(q, 1);',
    ])} }`,
  ];
  const kernels = [kernel('k0'), kernel('k1')];
  const changes = Array.from({ length: 2 + next() % 6 }, change);
  const calls = Array.from({ length: 3 + next() % 4 }, () =>
    pick([
      () => `o.${pick(METHODS)}(a, b)`,
      () => `o.${pick(METHODS)}(a)`,
      () => `g${next() % 3}(o, a, b)`,
      () => `o.${pick(['m2', 'm3'])}(b, i)`,
      () => `k${next() % 2}([a, b, i, 3, ${value()}, , 7], a, b)`,
      () => `k${next() % 2}([i & 3, ${usual()}, 2, 1], ${pick(['a', 'i & 7', 'b'])}, ${pick(['b', '2', '0.5'])})`,
      () => `[a, b, , i].${pick(['map((v) => g0(v, a, b))', 'reduce((s, v) => g0(s, v, a), 0)', 'filter((v) => v > a).length', 'indexOf(b)', 'join()', 'sort((x, y) => x - y)', 'slice(1).concat(a)', 'findIndex((v) => v === b)', 'some((v) => v < a)'])}`,
      () => `String(${pick(['a', 'b', 'o.x'])}).${pick(['charCodeAt(i & 3)', 'slice(1)', 'indexOf("1")', 'padStart(6, "0")', 'split(".")', 'toUpperCase()'])}`,
    ])(),
  );
  const ticks = 5 + next() % 400;
  return `'use strict';
  ${classes.join('\n  ')}
  ${kernels.join('\n  ')}
  let ${functions.map((text, n) => `g${n} = ${text}`).join(', ')};
  const saved = { m0: A.prototype.m0, m1: A.prototype.m1 };
  const objects = [new A(1, 2), new B(3, 4), new C(${value()}, ${usual()}), new A(0.5, -0)];
  let list = [${value()}, ${usual()}, 3, 4], other = objects[1], spare = { x: 1, y: 2, w: 3, m0: saved.m0, m1: saved.m1 }, made = (k) => (v) => k + v, garbage, ticks = 0, changed = 0;
  const changes = [${changes.map((text) => `(o) => { ${text} }`).join(',\n    ')}];
  function poke(o) {
    if (++ticks % ${ticks} === 0 && changed < changes.length) changes[changed++](o);
    other = objects[ticks & 3];
  }
  function step(o, a, b, i) {
    return [${calls.join(', ')}];
  }
  return (i) => {
    const o = objects[i % ${pick([1, 2, 4])}];
    const odd = i % ${40 + next() % 300} === 39;
    poke(o);
    return step(o, odd ? ${value()} : i & 15, odd ? ${value()} : ${usual()}, i);
  };`;
}

const shown = (value) => {
  if (Object.is(value, -0)) return '-0';
  if (typeof value === 'string') return value.length > 30 ? value.length + ':' + value.slice(0, 30) : JSON.stringify(value);
  if (Array.isArray(value)) return '[' + value.map(shown).join() + ']';
  if (typeof value === 'object' && value !== null) return 'object';
  return typeof value === 'function' ? 'function' : typeof value === 'bigint' ? value + 'n' : String(value);
};
/** The lines an error came through. Neither columns nor the names of callers are compared: V8 and the
 *  interpreter differ in some of both. */
const trace = (error) => String(error.stack).split('\n').filter((line) => /^ +at .*(anonymous|eval)/.test(line)).map((line) => /(\d+):\d+\)*$/.exec(line)[1]).slice(0, 4).join('<');

for (let at = 0; at < count; at++) {
  const source = program();
  const rounds = at % 8 === 0 ? 5000 : 700;
  if (only >= 0 && at !== only) continue;
  if (only >= 0) console.log(source);
  const lines = [];
  let hash = 0, thrown = 0;
  try {
    const run = new Function(source)();
    for (let i = 0; i < rounds; i++) {
      let result;
      try {
        result = shown(run(i));
      } catch (error) {
        thrown++;
        result = `${error.name}: ${error.name === 'RangeError' ? '' : error.message.replace(/^.*(is not a (function|constructor))$/, '$1')} ${error.name === 'RangeError' ? '' : trace(error)}`;
      }
      for (let j = 0; j < result.length; j++) hash = (Math.imul(hash, 31) + result.charCodeAt(j)) | 0;
      if (only >= 0) console.log(i, result);
      else if (i < 2 || i === rounds - 1) lines.push(result.slice(0, 80));
    }
  } catch (error) {
    lines.push(`${error.name}: ${error.message}`);
  }
  console.log(`${at} ${hash} ${thrown} ${lines.join(' ')}`);
}
