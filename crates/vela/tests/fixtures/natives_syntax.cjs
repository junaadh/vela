// --allow-natives-syntax: `%Name(…)` calls of the engine's functions, in evaluated code, in `vm` scripts
// and in this file.
const v8 = require('node:v8');
const vm = require('node:vm');
const { Worker } = require('node:worker_threads');

function shown(code, run = eval) {
  try {
    console.log('%s => %s', code, run(code));
  } catch ({ name, message }) {
    console.log('%s ! %s: %s', code, name, message);
  }
}

function add(a, b) { return a + b; }
%PrepareFunctionForOptimization(add);
add(1, 2);
%OptimizeFunctionOnNextCall(add);
console.log(add(1, 2), %IsSmi(add(1, 2)), (() => %IsSmi(1.5))(), String(() => %IsSmi(1)));

for (const code of [
  '%IsSmi(1)', '%IsSmi(1.5)', '%IsSmi(2 ** 31 - 1)', '%IsSmi(2 ** 31)', '%IsSmi(-0)', '%IsSmi("1")', '%IsSmi(1) + %IsSmi(2)',
  '%IsSmi(%IsSmi(1))', '%HaveSameMap({}, {})', '%HaveSameMap({ a: 1 }, { a: "b" })', '%HaveSameMap({ a: 1 }, { b: 1 })',
  '%HaveSameMap({ a: 1, b: 2 }, { b: 1, a: 2 })', '%HaveSameMap(new Date(), new Date())', '%HaveSameMap(new Date(), {})',
  '%CollectGarbage(0)', '%NeverOptimizeFunction(() => {})',
  // Not one of them.
  'var Foo = 3; 5 %Foo', '5 % (3)', '"%IsSmi(1)"', '`%IsSmi(1) ${%IsSmi(1)}`', '/%IsSmi(1)/.source', '// %IsSmi(1)',
  // Errors, before anything runs.
  '%NoSuchFunction()', 'if (false) %NoSuchFunction()', '%IsSmi()', '%IsSmi(1, 2)', '%IsSmi(...[1])', '%HaveSameMap({})', '%CollectGarbage()',]) shown(code);

shown('%IsSmi(1)', vm.runInThisContext);
shown('%IsSmi(1)', vm.runInNewContext);
shown('%IsSmi(x)', (code) => new Function('x', 'return ' + code)(3));
for (const flag of ['--no-allow-natives-syntax', '--allow_natives_syntax', '--noallow_natives_syntax', '--allow-natives-syntax']) {
  v8.setFlagsFromString(flag);
  shown('%IsSmi(' + flag.length + ')');
}
// The flag is the process's.
new Worker('console.log("worker", %IsSmi(1))', { eval: true, execArgv: [] });
