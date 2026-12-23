'use strict';
// The frames of built-ins in stacks: which there are, and what they are called.
const path = require('path');
const lines = [];
const show = (name, run) => {
  let error;
  try {
    run();
  } catch (e) {
    error = e;
  }
  if (error === undefined) return lines.push(name + ': no error');
  const frames = String(error.stack).split('\n').filter((line) => /^    at /.test(line));
  const end = frames.findIndex((line) => line.includes('at show '));
  lines.push(name + ': ' + frames.slice(0, end).map((line) => line.slice(7)
    .replace(__filename, path.basename(__filename)).replace(/:\d+:\d+/, '')).join(' | '));
};
const fail = () => { throw new Error('x'); };
const bad = { valueOf: fail, toString: fail };
const cases = {
  // What a callback of theirs throws.
  map: () => [1].map(fail),
  sort: () => [1, 2].sort(fail),
  toSorted: () => [1, 2].toSorted(fail),
  flatMap: () => [1].flatMap(fail),
  findLast: () => [1].findLast(fail),
  reduce: () => [1, 2].reduce(fail),
  from: () => Array.from([1], fail),
  like: () => Array.prototype.map.call({ length: 1, 0: 1 }, fail),
  typed: () => new Uint8Array(1).map(fail),
  typedFrom: () => Uint8Array.from([1], fail),
  mapForEach: () => new Map([[1, 1]]).forEach(fail),
  setForEach: () => new Set([1]).forEach(fail),
  groupBy: () => Object.groupBy([1], fail),
  mapGroupBy: () => Map.groupBy([1], fail),
  reviver: () => JSON.parse('[1]', fail),
  replacer: () => JSON.stringify([1], fail),
  toJSON: () => JSON.stringify({ toJSON: fail }),
  replace: () => 'a'.replace(/a/, fail),
  replaceAll: () => 'a'.replaceAll('a', fail),
  promise: () => { let error; new Promise(() => { error = new Error('x'); }); throw error; },
  iterator: () => [1].values().map(fail).next(),
  iteratorForEach: () => [1].values().forEach(fail),
  generator: () => (function* gen() { fail(); })().next(),
  generatorThrow: () => (function* gen() { yield 1; })().throw(new Error('x')),
  call: () => fail.call(),
  apply: () => fail.apply(null, []),
  bound: () => fail.bind(null)(),
  reflectApply: () => Reflect.apply(fail, null, []),
  reflectConstruct: () => Reflect.construct(function F() { fail(); }, []),
  reflectGet: () => Reflect.get({ get a() { return fail(); } }, 'a'),
  assign: () => Object.assign({}, { get a() { return fail(); } }),
  entries: () => Object.entries({ get a() { return fail(); } }),
  fromEntries: () => Object.fromEntries({ [Symbol.iterator]: fail }),
  newMap: () => new Map({ [Symbol.iterator]: fail }),
  newSet: () => new Set({ [Symbol.iterator]: fail }),
  proxy: () => new Proxy({}, { get: fail }).a,
  has: () => 'a' in new Proxy({}, { has: fail }),
  max: () => Math.max(bad),
  number: () => Number(bad),
  newNumber: () => new Number(bad),
  string: () => String(bad),
  stringStatic: () => String.raw({ raw: bad }),
  template: () => `${bad}`,
  add: () => 1 + bad,
  parseInt: () => parseInt(bad),
  isNaN: () => isNaN(bad),
  join: () => [bad].join(),
  arrayToString: () => String([bad]),
  concat: () => ''.concat(bad),
  dateOf: () => new Date(bad),
  primitive: () => new Date(0)[Symbol.toPrimitive]('x'),
  spread: () => [...{ [Symbol.iterator]: fail }],
  destructure: () => { const [a] = { [Symbol.iterator]: fail }; return a; },
  // What they throw themselves.
  json: () => JSON.parse('x'),
  cycle: () => { const a = {}; a.a = a; JSON.stringify(a); },
  bigint: () => BigInt('x'),
  asIntN: () => BigInt.asIntN(-1, 1n),
  keyFor: () => Symbol.keyFor(1),
  symbol: () => new Symbol(),
  repeat: () => 'a'.repeat(-1),
  normalize: () => 'a'.normalize('x'),
  codePoint: () => String.fromCodePoint(-1),
  array: () => new Array(-1),
  arrayCall: () => Array(-1),
  buffer: () => new ArrayBuffer(-1),
  typedLength: () => new Uint8Array(-1),
  typedOffset: () => new Uint16Array(new ArrayBuffer(2), 1),
  view: () => new DataView(new ArrayBuffer(1), 2),
  getInt8: () => new DataView(new ArrayBuffer(1)).getInt8(2),
  set: () => new Uint8Array(1).set([1, 2]),
  defineProperty: () => Object.defineProperty(1),
  create: () => Object.create(1),
  setPrototypeOf: () => Object.setPrototypeOf({}, 1),
  reduceEmpty: () => [].reduce(() => 1),
  mapNoFunction: () => [].map(1),
  toFixed: () => (1).toFixed(1000),
  toString: () => (1).toString(99),
  toPrecision: () => (1).toPrecision(1000),
  toISOString: () => new Date(NaN).toISOString(),
  receiver: () => Map.prototype.get.call({}, 1),
  size: () => Object.create(Map.prototype).size,
  byteLength: () => Object.create(DataView.prototype).byteLength,
  setSize: () => { const map = new Map(); map.forEach.call({ size: 1 }, fail); },
  forOf: () => { for (const x of (function* gen() { fail(); })()) return x; },
  anonymousGenerator: () => (function* () { fail(); })().next(),
  generatorSpread: () => [...(function* gen() { fail(); })()],
  generatorTwice: () => { const it = (function* gen() { yield 1; fail(); })(); it.next(); it.next(); },
  generatorReturn: () => (function* gen() { try { yield 1; } finally { fail(); } })().return(1),
  generatorFrom: () => Array.from((function* gen() { fail(); })()),
  yieldDelegate: () => { const inner = function* () { fail(); }; (function* gen() { yield* inner(); })().next(); },
  tagged: () => { class A { run() { fail(); } } A.prototype[Symbol.toStringTag] = 'Tag'; new A().run(); },
  taggedPlain: () => ({ [Symbol.toStringTag]: 'Tag', run() { fail(); } }).run(),
  exported: () => { const { from } = Array; from.call(undefined, [1], fail); },
  evalled: () => (0, eval)('('),
  evalledDirectly: () => eval('('),
  bareStatic: () => { class A { static run() { fail(); } } const { run } = A; run(); },
  bareMethod: () => { class A { run() { fail(); } } const { run } = A.prototype; run(); },
  nextTick: () => process.nextTick(1),
  setTimeout: () => setTimeout(1),
  setImmediate: () => setImmediate(1),
  functionNew: () => new Function('('),
  setterOf: () => { const o = { set a(v) { fail(); } }; o.a = 1; },
  errorToString: () => Error.prototype.toString.call(1),
  capture: () => { const o = {}; Error.captureStackTrace(o); throw o; },
  queueMicrotask: () => queueMicrotask(1),
  mapCall: () => Map(),
  weakMap: () => new WeakMap().set(1, 1),
  weakRef: () => new WeakRef(1),
  registry: () => new FinalizationRegistry(1),
  proxyNew: () => new Proxy(1, 1),
  regexp: () => new RegExp('('),
  exec: () => RegExp.prototype.exec.call(1),
  promiseCall: () => Promise(),
  promiseNew: () => new Promise(1),
  resolveCall: () => Promise.resolve.call(1),
  atomics: () => Atomics.load([1], 0),
  decode: () => decodeURIComponent('%'),
  encode: () => encodeURI(String.fromCharCode(0xd800)),
  reflect: () => Reflect.ownKeys(1),
  plain: () => { const { parse } = JSON; parse('x'); },
  structured: () => [1].map(() => JSON.parse('x')),
  nested: () => [1].map(() => [2].forEach(() => 'a'.replace('a', fail))),
  // Intl.
  numberFormat: () => new Intl.NumberFormat('zz-'),
  numberFormatCall: () => Intl.NumberFormat('zz-'),
  numberFormatOption: () => new Intl.NumberFormat('en', { get style() { return fail(); } }),
  formatRange: () => new Intl.NumberFormat('en').formatRange(NaN, 1),
  dateFormat: () => new Intl.DateTimeFormat('en', { timeZone: 'x' }),
  dateFormatParts: () => new Intl.DateTimeFormat('en').formatToParts(NaN),
  dateFormatBad: () => new Intl.DateTimeFormat('en').format(NaN),
  compareBad: () => new Intl.Collator('en').compare(Symbol(), 1),
  numberFormatBad: () => new Intl.NumberFormat('en').format(Symbol()),
  collator: () => new Intl.Collator('en', { usage: 'x' }),
  pluralRules: () => new Intl.PluralRules('en', { type: 'x' }),
  listFormat: () => new Intl.ListFormat('en').format([1]),
  relative: () => new Intl.RelativeTimeFormat('en').format(1, 'x'),
  displayNames: () => new Intl.DisplayNames('en', {}),
  locale: () => new Intl.Locale('x-'),
  segmenter: () => new Intl.Segmenter('en', { granularity: 'x' }),
  canonical: () => Intl.getCanonicalLocales('x-'),
  supported: () => Intl.supportedValuesOf('x'),
  toLocaleString: () => (1).toLocaleString('x-'),
  localeCompare: () => 'a'.localeCompare('b', 'x-'),
  dateToLocale: () => new Date(0).toLocaleDateString('x-'),
  // Temporal.
  plainDate: () => new Temporal.PlainDate(1, 13, 1),
  plainDateFrom: () => Temporal.PlainDate.from('x'),
  plainDateAdd: () => Temporal.PlainDate.from('2020-01-01').add('x'),
  duration: () => new Temporal.Duration(1.5),
  instant: () => Temporal.Instant.from('x'),
  now: () => Temporal.Now.zonedDateTimeISO('x'),
  // WebAssembly, whose functions have no frames.
  module: () => new WebAssembly.Module(1),
  instance: () => new WebAssembly.Instance(1),
  memory: () => new WebAssembly.Memory(1),
  validate: () => WebAssembly.validate(1),
};
for (const name of Object.keys(cases)) show(name, cases[name]);

class Sub extends Array {
  constructor(...args) {
    super(...args);
    fail();
  }
}
show('subclass', () => Sub.from([1]));
show('subclassNew', () => new Sub());

// How a program that reads call sites sees them.
const { prepareStackTrace } = Error;
Error.prepareStackTrace = (error, sites) => sites.slice(0, 2).map((site) => [
  site.getFunctionName(), site.getTypeName(), site.getMethodName(), typeof site.getFileName(), site.getLineNumber() === null,
  site.isNative(), site.isToplevel(), site.isConstructor(), site.isEval(), String(site).replace(/\/.*\//, '').replace(/:\d+:\d+/, ''),
].join()).join(' | ');
for (const name of ['json', 'plain', 'map', 'keyFor', 'buffer', 'bigint', 'newMap', 'numberFormat']) {
  try {
    cases[name]();
  } catch (error) {
    lines.push('sites of ' + name + ': ' + error.stack);
  }
}
Error.prepareStackTrace = prepareStackTrace;

// A proxy's trap is its handler's method. What converts an object, and the object, stay while memory is collected.
const garbage = () => { const kept = []; for (let i = 0; i < 3e5; i++) kept.push([i]); throw new Error('x'); };
class Traps { get() { throw new Error('x'); } }
const trapped = new Proxy({}, new Traps());
show('trap', () => trapped.a);
show('trap of a call', () => trapped.a());
show('trap of an index', () => { const key = 'a'; return trapped[key]; });
show('trap with garbage', () => new Proxy({}, { get: garbage }).a);
show('conversion with garbage', () => 1 + { get [Symbol.toPrimitive]() { return () => garbage(); } });
// Jobs.
const later = (name, promise) => promise.then(() => lines.push(name + ': no error'), (error) => lines.push(name + ': ' +
  error.stack.split('\n').slice(1).map((line) => line.trim().replace(/\(?\/.*\//, '')).join(' | ')));
(async () => {
  await later('then', Promise.resolve('x').then(JSON.parse));
  await later('all', Promise.all({ [Symbol.iterator]: fail }));
  await later('async', (async () => { await 1; JSON.parse('x'); })());
  process.nextTick(() => {
    show('tick', () => JSON.parse('x'));
    console.log(lines.join('\n'));
  });
})();
