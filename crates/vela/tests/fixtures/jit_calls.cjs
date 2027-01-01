// As jit_loops.cjs, for functions that call each other: closures, methods, constructors, accessors,
// recursion, any number of arguments, and errors with where they were thrown. The expected output is
// Node's. `node jit_calls.cjs [seed] [count]`
'use strict';
let seed = Number(process.argv[2] ?? 1);
const count = Number(process.argv[3] ?? 60);
const next = () => ((seed = (Math.imul(seed, 1103515245) + 12345) & 0x7fffffff) >> 8);
const pick = (list) => list[next() % list.length];
const some = (most, make) => Array.from({ length: next() % (most + 1) }, make);

const FUNCTIONS = 5;
const NAMES = ['a', 'b', 'c'];
const CONSTANTS = ['0', '1', '-1', '2', '0.5', '-0', '2147483647', '1e10', 'NaN', '"s"', '"xyz"', '""', '"7"', 'true', 'false', 'null', 'undefined', 'text', '"longer than five"', 'named', 'valued'];

// What an expression in function `at` may be; `deep` limits how much is in it.
function expression(at, deep) {
  if (deep <= 0 || next() % 3 === 0) return pick([...NAMES, ...NAMES, 'x', 'y', 'total', 'shared', ...CONSTANTS.slice(next() % CONSTANTS.length)]);
  const inner = () => expression(at, deep - 1);
  switch (next() % 25) {
    case 0: case 1: case 2: return `(${inner()} ${pick(['+', '+', '-', '*', '/', '%', '&', '|', '^', '<<', '>>', '>>>'])} ${inner()})`;
    case 3: case 4: return `(${inner()} ${pick(['<', '<=', '>', '>=', '===', '!==', '==', '!='])} ${inner()})`;
    case 5: case 6: case 7: case 8: return call(at, deep - 1);
    case 9: return `(${inner()} ${pick(['&&', '||', '??'])} ${inner()})`;
    case 10: return `(${inner()} ? ${inner()} : ${inner()})`;
    case 11: return `${pick(['!', '-', '+', '~', 'typeof '])}${pick([...NAMES, 'x'])}`;
    case 12: return `text.${pick(['charCodeAt', 'codePointAt', 'charAt', 'slice', 'indexOf'])}(${inner()})`;
    case 13: return `point.${pick(['x', 'y', 'sum()', 'half', 'none', 'move(1).x', 'name'])}`;
    case 14: return `new ${pick(['Point', 'Sub', 'Plain', 'Maker'])}(${inner()}, ${inner()}).${pick(['x', 'y', 'sum()', 'half', 'kind'])}`;
    case 15: return `list${pick(['.length', '[x & 3]', '[a]', '.at(-1)', '.indexOf(b)', '.slice(1).length'])}`;
    case 16: return `(${pick(['shared++', 'x++', '++a', 'b--', 'shared--', '++total', 'shared = b', 'total += 1', 'x = c'])})`;
    case 17: return `[${inner()}, ${inner()}][${pick(['0', '1', 'x & 1'])}]`;
    case 18: return `{ v: ${inner()}, w: 1 }.v`.replace(/^/, '(').replace(/$/, ')');
    case 19: return `(() => ${inner()})()`;
    case 20: return `counter(${pick(['', '2'])})`;
    case 21: return pick([`[...gen(${inner()}, ${inner()})].length`, `gen(${inner()}, b).next().value`, `(gen(a, b), 1)`, `[...gen(a, ${inner()}), 0][1]`]);
    case 22: return pick([`new Secret(${inner()}).bump()`, 'secret.v', `(secret.v = ${inner()})`, 'secret.owns(point)', 'secret.owns(secret)']);
    case 23: return `(${pick(["'x' in point", "'z' in point", 'a in list', 'point instanceof Sub', 'point instanceof Point', 'list instanceof Array', 'a instanceof Point'])})`;
    default: return pick(['this === undefined', 'arguments.length', 'String(a)', 'Math.max(x | 0, 3)', 'Number.isInteger(a)', 'Array.isArray(list)', 'list.map((e) => e === a).length', 'JSON.stringify(b)']);
  }
}

function call(at, deep) {
  const args = some(4, () => expression(at, deep)).join(', ');
  // Those further on, or itself with less to go: it ends.
  if (at + 1 < FUNCTIONS && next() % 4 !== 0) {
    const to = `f${at + 1 + next() % (FUNCTIONS - at - 1)}`;
    return pick([`${to}(${args})`, `${to}(${args})`, `${to}(${args})`, `all.${to}(${args})`, `${to}.call(${args || 'null'})`, `${to}.apply(null, [${args}])`, `(0, ${to})(${args})`]);
  }
  return `(fuel-- > 0 ? f${at}(${args}) : ${expression(at, 0)})`;
}

function statement(at, deep) {
  const inner = () => (deep > 0 ? some(2, () => statement(at, deep - 1)).join(' ') : `y = ${expression(at, 1)};`);
  switch (next() % 21) {
    case 0: case 1: case 2: return `x = ${expression(at, 2)};`;
    case 3: case 4: return `y = ${call(at, 1)};`;
    case 5: case 6: return `if (${expression(at, 2)}) { ${inner()} } else { ${inner()} }`;
    case 7: return `for (let i = 0; i < ${pick(['2', '5', '9'])}; i++) { ${inner()} ${pick(['', 'if (i === 3) break;', 'if (x === i) continue;', 'total += i;'])} }`;
    case 8: return `switch (${pick(['x', 'a', 'b & 3', 'typeof a'])}) { case 0: ${inner()} break; case 1: case 2: ${inner()} break; case 'string': y = 1; break; default: ${inner()} }`;
    case 9: return `try { ${inner()} ${pick(['', 'throw new Error("e" + x);', 'null.x;', 'missing();'])} } catch (error) { y = error.name; } ${pick(['', `finally { total++; }`])}`;
    case 10: return `if (fuel < ${pick(['3', '20'])}) return ${expression(at, 1)};`;
    case 11: return pick(['point.x = b;', 'point.y += 1;', 'point.half = x;', 'point = new Point(a, b);', 'point = new Sub(b, a);', 'point.extra = a;', 'point = { x: 1, y: c, sum() { return this.y; } };']);
    case 12: return pick(['list.push(a);', 'list.pop();', 'list[1] = c;', 'list = [a, b];', 'list.v = 1;', 'list = [1, , 3];']);
    case 13: return `for (const e of ${pick(['list', '[1, 2]', '"ab"'])}) { if (--budget < 0) break; x = e; ${inner()} }`;
    case 14: return `text = ${pick(['`<${a}|${x}>`', 'String(b)', 'text + "q"', '"héllo" + a', '"" + b', '"plain ascii text"', 'text.slice(0, 40)'])};`;
    case 15: return `return ${expression(at, 2)};`;
    case 16: return `for (const e of gen(${expression(at, 1)}, x)) { x = e; ${inner()} ${pick(['', 'if (e === a) break;'])} }`;
    case 17: return `try { ${inner()} ${pick(['return x;', 'y = x;', 'throw a;'])} } ${pick(['catch { x = 1; }', ''])} finally { total++; ${pick(['', 'y = 2;', 'shared = x;'])} }`;
    case 18: return `switch (${pick(['a', 'text', 'typeof x', 'b'])}) { case 'x': ${inner()} break; case 'number': case '5': x = 2; case 'some text': y = 3; break; case 1: y = 4; break; case undefined: y = 5; }`;
    case 19: return pick(['secret = new Secret(x);', 'point = { ...point, y: a };', 'list = [...list, a];', 'x = { v: a, ["w" + b]: 1, v2() { return 1; } }.v;']);
    default: return `shared = ${expression(at, 1)};`;
  }
}

function definition(at) {
  const params = pick([NAMES, NAMES, NAMES, ['a', 'b = 3', 'c'], ['a', 'b', '...c']]).join(', ');
  const body = Array.from({ length: 1 + next() % 4 }, () => statement(at, 1)).join('\n    ');
  return `function f${at}(${params}) {
    if (--budget < 0) return a;
    let x = ${pick([...NAMES, ...CONSTANTS])}, y = 0;
    ${body}
    return ${expression(at, 2)};
  }`;
}

const PRELUDE = `
  class Point {
    constructor(x, y) { this.x = x; this.y = y; }
    sum() { return this.x + this.y; }
    get half() { return this.x / 2; }
    set half(value) { this.x = value; }
    move(by) { this.x += by; return this; }
    get kind() { return new.target === undefined; }
  }
  class Sub extends Point {
    constructor(x, y) { super(y, x); this.z = 3; }
    sum() { return super.sum() + this.z; }
  }
  class Plain extends Point {}
  function Maker(x, y) { this.y = y; if (x === 2) return { x: 'made', y: 0, sum() { return 'own'; } }; this.x = x; }
  Maker.prototype.sum = function () { return this.x; };
  class Secret {
    #v; #n = 1;
    constructor(v) { this.#v = v; }
    get v() { return this.#v; }
    set v(value) { this.#v = value; this.#n++; }
    owns(o) { return #v in o; }
    bump() { return this.#v++; }
  }`;

const shown = (value, depth = 0) => {
  if (Object.is(value, -0)) return '-0';
  if (typeof value === 'string') return JSON.stringify(value.length > 24 ? value.length + ':' + value.slice(0, 24) : value);
  if (typeof value === 'function') return 'function';
  if (typeof value !== 'object' || value === null) return String(value);
  if (depth > 1) return '...';
  return `{${Object.keys(value).slice(0, 6).map((key) => key + ':' + shown(value[key], depth + 1)).join()}}`;
};

/** The functions and lines an error came through. */
const trace = (error) => String(error.stack).split('\n').filter((line) => /^ +at /.test(line)).map((line) => /at (?:new )?([\w.<>]*)/.exec(line)[1] + (/(:\d+:\d+)\)?$/.exec(line)?.[1] ?? '')).filter((line) => /^f\d|^Point|^Sub|^Maker/.test(line)).slice(0, 5).join('<');

for (let at = 0; at < count; at++) {
  const functions = Array.from({ length: FUNCTIONS }, (_, at) => definition(at)).join('\n  ');
  const source = `'use strict';${PRELUDE}
  let shared = 0, total = 0, text = 'some text', fuel = 0, budget = 0, held = 0, list = [1, 2, 3], point = new Point(1, 2), secret = new Secret(1), ended = 0;
  function* gen(a, b) { try { const c = yield a; yield c; yield* [b]; } finally { ended++; } }
  const named = { toString() { total++; return 'n'; } }, valued = { valueOf() { total++; return 2; } };
  const counter = (by = 1) => (held += by);
  ${functions}
  const all = { f0, f1, f2, f3, f4 };
  return (first, second, third) => { fuel = 25; budget = 200; text = text.slice(0, 200); if (list.length > 50) list = [1]; const result = f0(first, second, third); return ended % 7 === 6 ? [result, ended] : result; };`;
  const rounds = at % 10 === 0 ? 6000 : 400;
  if (process.argv[4] === String(at)) console.log(source);
  const given = [0, 1, 2, -1, 0.5, 'x', '5', undefined, null, true];
  const lines = [];
  let hash = 0, thrown = 0;
  try {
    const run = new Function(source)();
    for (let i = 0; i < rounds; i++) {
      let result;
      try {
        result = shown(run(given[i % 3], given[(i >> 4) % given.length], i));
      } catch (error) {
        thrown++;
        result = `${error.name}: ${error.message} ${trace(error)}`;
      }
      for (let j = 0; j < result.length; j++) hash = (Math.imul(hash, 31) + result.charCodeAt(j)) | 0;
      if (i < 3 || i === rounds - 1) lines.push(result);
    }
  } catch (error) {
    lines.push(`${error.name}: ${error.message}`);
  }
  console.log(`${at} ${hash} ${thrown} ${lines.join(' ')}`);
}
