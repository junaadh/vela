'use strict';
// The smaller members of `process`, against Node.
const { spawnSync } = require('child_process');
const fs = require('fs');
const path = require('path');
process.removeAllListeners('warning');
process.on('warning', (w) => console.log('warning', w.name, w.code ?? ''));

const role = process.argv[2];
if (role === 'replaced') {
  console.log('replaced', process.argv[3], process.env.FROM, process.env.HOME === undefined);
} else if (role === 'replace') {
  process.execve(process.execPath, [process.execPath, __filename, 'replaced', 'arg'], { FROM: 'execve' });
  console.log('not reached');
} else if (role === 'throws') {
  process.on('uncaughtException', () => { undefined_name(); });
  throw new Error('first');
} else {
  main();
}

function caught(label, run) {
  try {
    console.log(label, run());
  } catch (e) {
    console.log(label, e.constructor.name, e.code ?? '', e.syscall ?? '', e.errno > 0);
  }
}

function main() {
  console.log(process.constructor.name, process instanceof process.constructor, String(Object.keys(Object.getPrototypeOf(process))));
  caught('delete', () => delete process.exitCode);
  caught('builtin', () => process.getBuiltinModule(1));
  console.log(process.getBuiltinModule('nothing'), typeof process.getBuiltinModule('node:fs').readFile);

  const symbol = Symbol('s');
  caught('set symbol key', () => { process.env[symbol] = 1; });
  caught('set symbol value', () => { process.env.S = symbol; });
  console.log(process.env[symbol], symbol in process.env, delete process.env[symbol]);
  process.env.U = undefined;
  process.env.N = null;
  console.log(process.env.U, process.env.N);

  const calls = [];
  process.ref({ [Symbol.for('nodejs.ref')]() { calls.push('symbol ref'); }, ref() { calls.push('ref'); } });
  process.unref({ unref() { calls.push('unref'); } });
  process.ref(null);
  console.log(String(calls));

  const flags = process.allowedNodeEnvironmentFlags;
  console.log(flags.size > 100, flags instanceof Set, Object.isFrozen(flags), flags === process.allowedNodeEnvironmentFlags);
  for (const flag of ['--perf_basic_prof', 'perf-basic-prof', '-r', 'r', '--stack-trace-limit=100', '--r', '-R', '--cheeseburgers']) {
    console.log(flag, flags.has(flag));
  }
  flags.add('--nope');
  console.log(flags.has('--nope'), flags.delete('-r'), flags.has('-r'));

  const file = path.join(require('os').tmpdir(), `vela-env-${process.pid}`);
  fs.writeFileSync(file, 'LOADED=yes\nHOME=other\n');
  process.loadEnvFile(file);
  console.log(process.env.LOADED, process.env.HOME === 'other');
  fs.unlinkSync(file);
  caught('missing', () => process.loadEnvFile(file));

  process.finalization.register({ kept: 1 }, () => {});
  console.log(Object.keys(process.finalization));

  caught('execve number', () => process.execve(123));
  caught('execve args', () => process.execve(process.execPath, [1]));
  caught('execve env', () => process.execve(process.execPath, [], { a: 1 }));
  caught('execve missing', () => process.execve(`${process.execPath}-not-there`, ['x']));

  const replaced = spawnSync(process.execPath, [__filename, 'replace'], { encoding: 'utf8' });
  console.log(replaced.status, replaced.stdout.trim());
  const fatal = spawnSync(process.execPath, [__filename, 'throws'], { encoding: 'utf8' });
  console.log(fatal.status, /^ReferenceError/m.test(fatal.stderr));

  const warned = 'process.emitWarning("a", "DeprecationWarning", "DEP1"); process.emitWarning("b", "DeprecationWarning", "DEP2")';
  const quiet = spawnSync(process.execPath, ['--disable-warning=DEP1', '-e', warned], { encoding: 'utf8' });
  console.log(/DEP1/.test(quiet.stderr), /DEP2/.test(quiet.stderr));
  const log = path.join(require('os').tmpdir(), `vela-warnings-${process.pid}`);
  const redirected = spawnSync(process.execPath, [`--redirect-warnings=${log}`, '-e', warned], { encoding: 'utf8' });
  console.log(redirected.stderr === '', /DEP2/.test(fs.readFileSync(log, 'utf8')));
  fs.unlinkSync(log);
}
