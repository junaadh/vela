// NODE_OPTIONS: the expected output is Node's.
const { spawnSync } = require('child_process');
const path = require('path');
const dir = path.join(__dirname, 'node_options');

function run(value, args = ['-e', '0']) {
  const env = { ...process.env, NODE_OPTIONS: value };
  const r = spawnSync(process.execPath, args, { cwd: dir, env, encoding: 'utf8', timeout: 20000 });
  // Only the message of an early refusal: its prefix is the program's own path.
  const err = r.status === 9 ? r.stderr.trim().replace(/^.*?: /, '') : '';
  console.log(JSON.stringify(value), JSON.stringify(args), r.status, JSON.stringify(r.stdout), err);
}

// Splitting.
for (const v of ['', '   ', '""', '-r ./a.cjs', '  --require   "./c d.cjs" ', '--require "./c\\ d.cjs"',
  '"--require=./c d.cjs"', '--require "./a.cjs', '--require "./a.cjs\\', '--require\n./a.cjs']) run(v);
// Refused.
for (const v of ['--bogus', '--bogus=1', '-z', '-Cfoo', '-r./a.cjs', '--', '--eval=1', '-e 1', '-p', '--check', '-c',
  '--version', '-v', '--help', '--interactive', '-i', '--test', '--stack-size=900', '--env-file=x',
  '--env-file-if-exists=x', '--expose-internals', '--no-expose-internals', '--experimental-test-tag-filter=a', '"" --bogus']) run(v);
run('--bogus', ['--version']);
// Where reading stops.
for (const v of ['x.js --bogus', '- --bogus', '--require ./a.cjs x.js --require ./b.cjs']) run(v);
// Missing and bad values.
for (const v of ['--require', '-r', '--require=', '--require ""', '--require -x', '--require --no-warnings',
  '--conditions', '--unhandled-rejections=bad', '--unhandled-rejections bad']) run(v);
// Node's, which Vela accepts and does nothing with.
for (const v of ['--title=zz', '--title zz', '--trace-uncaught', '--no-trace-uncaught', '--trace_uncaught', '--inspect=0',
  '--frozen-intrinsics', '--dns-result-order ipv4first', '--redirect-warnings=w.log -r ./a.cjs',
  '--title zz -r ./a.cjs', '--report-on-signal', '--max-semi-space-size=4']) run(v);
for (const v of ['--title', '--title -x', '--no-title', '--prof-process', '--trace_bogus']) run(v);
// Accepted.
for (const v of ['--no-warnings', '--no_warnings', '--no-deprecation', '--throw-deprecation', '--expose-gc', '--expose_gc',
  '--max-old-space-size=100', '--max_old_space_size=100', '--stack-trace-limit=3', '--preserve-symlinks-main',
  '--no-addons', '--input-type=module', '--test-reporter=spec', '--test-isolation=none', '--no-node-snapshot', '--max-http-header-size 100',
  '--unhandled-rejections warn', '-C foo']) run(v);
// Order: the environment's preloads first, --require before --import.
run('--require ./a.cjs --require=./b.cjs');
run('--require ./b.cjs', ['-r', './a.cjs', '-e', 'console.log(process.execArgv)']);
run('--import ./b.cjs', ['--require', './a.cjs', '-e', '0']);
run('--require ./b.cjs', ['a.cjs']);
// The command line wins.
run('--unhandled-rejections=none', ['--unhandled-rejections=strict', '-e', 'Promise.reject(1)']);
run('--unhandled-rejections=none', ['-e', 'Promise.reject(1); console.log("ok")']);
run('--stack-trace-limit=1', ['--stack-trace-limit=4', '-p', 'Error.stackTraceLimit']);
run('--no-warnings', ['--warnings', '-e', 'process.emitWarning("x")']);
// process.env keeps it; process.execArgv does not list it.
run('--no-warnings', ['-p', '[process.env.NODE_OPTIONS, process.execArgv.length]']);
// Children and workers.
run('--require ./b.cjs', ['child.cjs']);
run('--require ./a.cjs', ['w.cjs']);
