// Scripts `vm` stops, and that the program goes on as if they had thrown.
const vm = require('node:vm');

const tried = (name, f) => {
  try {
    console.log(name, 'returned', f());
  } catch (e) {
    console.log(name, e.name, e.code, e.message, Object.keys(e));
  }
};

tried('loop', () => vm.runInThisContext('while (true) {}', { timeout: 20 }));
tried('context', () => vm.runInContext('for (;;);', vm.createContext({}), { timeout: 20 }));
tried('function', () => new vm.Script('(function f() { while (true) f.x = 1; })()').runInNewContext({}, { timeout: 20 }));
tried('in time', () => vm.runInNewContext('1 + 1', {}, { timeout: 5000 }));
tried('throws', () => vm.runInNewContext('throw new RangeError("own")', { RangeError }, { timeout: 5000 }));

// No `catch` or `finally` inside sees it.
const seen = [];
tried('uncatchable', () => vm.runInNewContext(
  'try { while (true); } catch (e) { seen.push("catch"); } finally { seen.push("finally"); }',
  { seen }, { timeout: 20 }));
console.log('seen', seen);

// The shorter of two limits says so, wherever it is.
const nested = (inner, outer) => {
  const context = { run: (timeout) => vm.runInNewContext('while (true) {}', context, { timeout }) };
  return vm.runInNewContext(`run(${inner})`, context, { timeout: outer });
};
tried('inner', () => nested(20, 60000));
tried('outer', () => nested(60000, 20));
tried('inner caught', () => vm.runInNewContext(
  'try { run() } catch (e) { e.code }',
  { run: () => vm.runInNewContext('while (true);', {}, { timeout: 20 }) }, { timeout: 60000 }));

// Stopped inside generators and async functions, with others waiting.
function* count() { let n = 0; while (true) yield n++; }
const counter = count();
counter.next();
tried('generator', () => {
  function* stuck() { yield 1; vm.runInThisContext('while (true);', { timeout: 20 }); }
  const it = stuck();
  return [it.next().value, it.next().value];
});
tried('inside generator', () => vm.runInNewContext(
  'function* g() { yield 1; while (true); } function* h() { yield* g(); } const it = h(); it.next(); it.next()',
  {}, { timeout: 20 }));
tried('inside async', () => vm.runInNewContext(
  'async function f() { while (true); } async function g() { await f(); } g()', {}, { timeout: 20 }));
console.log('still counting', counter.next().value, counter.next().value);

// Back in this program's own context.
globalThis.mark = 'main';
tried('after', () => [typeof secret, mark, vm.runInNewContext('typeof mark', {})].join());

// `afterEvaluate`: the script's jobs run before the call returns, within its limit.
const log = [];
Promise.resolve().then(() => log.push('outer job'));
vm.runInNewContext('Promise.resolve().then(() => log.push("inner job"))', { log }, { microtaskMode: 'afterEvaluate' });
log.push('returned');
tried('job', () => vm.runInNewContext(
  'Promise.resolve().then(() => { while (true); })', {}, { timeout: 20, microtaskMode: 'afterEvaluate' }));

// The value of a script whose last statement holds others.
for (const code of [
  'try { throw 1 } catch (e) { 5 }', 'try { 4 } finally { 6 }', 'if (1) { 7 }', '1; if (0) 2', '1; {}', '1; var v = 3',
  'for (var i = 0; i < 3; i++) i', 'for (const x of [1, 2]) x * 10', 'do { 3; continue } while (0)', 'while (true) { 8; break }',
  'switch (1) { case 1: 9 }', 'l: { 5; break l }', 'for (;;) { try { 1; break } finally { 2 } }', 'var f = function () { 1 }; { f() }',
]) console.log(code, '=>', vm.runInThisContext(code), (0, eval)(code));

// Built-ins a context calls use the program's globals, not the context's.
console.log(vm.runInNewContext('inspect(new URL("http://a/b").pathname) + typeof Buffer', { inspect: require('node:util').inspect, URL }));
console.log(vm.runInNewContext('encode("hi")', { encode: (text) => require('node:querystring').escape(text) }));
for (const f of [() => null.x, () => new Array(-1), () => (0, eval)('{')]) {
  try { f(); } catch (e) { console.log(e.name, Object.keys(e), Object.getOwnPropertyDescriptor(e, 'message').enumerable); }
}

// SIGINT ends the script, and no listener hears it.
let heard = 0;
const listener = () => { heard++; };
process.on('SIGINT', listener);
const interrupt = () => process.kill(process.pid, 'SIGINT');
tried('sigint', () => vm.runInNewContext('interrupt(); while (true);', { interrupt }, { breakOnSigint: true, timeout: 30000 }));
tried('sigint again', () => vm.runInThisContext('1', { breakOnSigint: true }));

(async () => {
  const f = async () => { await null; return 'awaited'; };
  console.log(await f(), log, 'heard', heard);
  const alive = setTimeout(() => {}, 30000);
  await new Promise((resolve) => { process.once('SIGINT', resolve); interrupt(); });
  clearTimeout(alive);
  console.log('heard', heard);
  process.off('SIGINT', listener);
})();
