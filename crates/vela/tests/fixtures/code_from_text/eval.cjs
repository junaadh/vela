// Run with `--disallow-code-generation-from-strings`: what is refused, and what still runs.
const vm = require('node:vm');
const { Worker, isMainThread } = require('node:worker_threads');
const thread = isMainThread ? 'main' : 'worker';
function show(name, run) {
  try {
    console.log(thread, name, 'ran', String(run()));
  } catch (error) {
    console.log(thread, name, 'threw', error.name, error.message, error instanceof EvalError);
  }
}
show('indirect eval', () => (0, eval)('1 + 1'));
show('direct eval', () => eval('1 + 1'));
show('eval of a number', () => eval(5));
show('eval of require', () => (0, eval)('require'));
show('new Function', () => new Function('return 1')());
show('Function', () => Function('a', 'return a')(1));
show('Reflect.construct', () => Reflect.construct(Function, ['return 1']));
show('async', () => (async () => {}).constructor('return 1'));
show('generator', () => (function* () {}).constructor('yield 1'));
show('async generator', () => (async function* () {}).constructor('yield 1'));
show('require .cjs', () => require('./required.cjs').b);
show('require .json', () => require('./data.json').a);
show('vm.runInThisContext', () => vm.runInThisContext('1 + 1'));
show('eval in this context', () => vm.runInThisContext('eval("1")'));
show('vm.runInNewContext', () => vm.runInNewContext('eval("1 + 1")'));
show('Function in a new context', () => vm.runInNewContext('Function("return 1")()'));
show('vm.Script', () => new vm.Script('1 + 1').runInThisContext());
show('vm.compileFunction', () => vm.compileFunction('return 1')());
try {
  vm.runInNewContext('eval(5)', {}, { contextCodeGeneration: { strings: false } });
} catch (error) {
  // The error is the context's own in Node, so no `instanceof` here.
  console.log(thread, 'a context without strings', error.name, error.message);
}
show('setTimeout of text', () => setTimeout('1', 1));
if (isMainThread) {
  new Worker(__filename).on('exit', (code) => console.log('worker exit', code));
}
