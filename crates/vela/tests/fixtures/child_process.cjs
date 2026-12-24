// child_process: what it makes, sends, refuses and reports. child_process.txt is what Node 26 prints.
'use strict';
const cp = require('node:child_process');
const net = require('node:net');
const { getEventListeners, once } = require('node:events');
const { inspect, promisify } = require('node:util');

const write = (...values) => console.log(...values);

if (process.argv[2] === 'child') {
  process.on('message', (message, handle) => {
    if (message === 'server') {
      handle.on('connection', (socket) => socket.end(`from the child, a Server: ${handle instanceof net.Server}`));
      process.send('ready');
    } else if (message === 'socket') {
      handle.end(`the child has a ${handle.constructor.name}, readable: ${handle.readable}`);
    } else if (message === 'exit') {
      process.exit(4);
    } else {
      process.send({ back: message, connected: process.connected, argv: process.argv.slice(2), argv0: process.argv0 });
    }
  });
  return;
}

const attempt = (name, run) => {
  try {
    const result = run();
    write(name, 'gives', typeof result);
  } catch (error) {
    write(name, error.name, error.code, error.message.split('\n')[0]);
  }
};
const fetchFrom = (port) => new Promise((resolve) => {
  let text = '';
  const socket = net.connect(port, '127.0.0.1');
  socket.on('data', (data) => text += data);
  socket.on('close', () => resolve(text));
});
const listening = (server) => new Promise((resolve) => server.listen(0, '127.0.0.1', () => resolve(server.address().port)));
const done = (start) => new Promise((resolve) => start((...values) => resolve(values)));

(async () => {
  write(Object.keys(cp));

  // Streams, exit and close.
  const shell = cp.spawn('sh', ['-c', 'cat; echo err >&2; exit 3']);
  const heard = { out: '', err: '' };
  shell.stdout.on('data', (data) => heard.out += data);
  shell.stderr.on('data', (data) => heard.err += data);
  shell.stdin.end('hi\n');
  const closed = once(shell, 'close');
  write('exit', await once(shell, 'exit'), 'close', await closed);
  write(heard, shell.constructor.name, shell.stdout.constructor.name, shell.spawnargs, shell.exitCode, shell.killed);
  write(inspect(shell, { depth: 0 }).replace(/pid: \d+/, 'pid: N'));

  // exec, execFile and what they reject with.
  await done((next) => cp.exec('echo a; echo b >&2; exit 2', (error, out, err) => {
    write(error.message, error.code, error.killed, error.signal, error.cmd, [out, err], Object.keys(error));
    next();
  }));
  for (const [file, args, options] of [
    ['no-such-file', ['1'], {}],
    ['sh', ['-c', 'yes'], { maxBuffer: 100 }],
    ['sleep', ['5'], { timeout: 30 }],
    ['sleep', ['5'], { timeout: 30, killSignal: 'SIGKILL' }],
  ]) {
    try {
      await promisify(cp.execFile)(file, args, options);
    } catch (error) {
      write(error.name, error.message, error.code, error.errno, error.syscall, error.path, error.spawnargs, error.killed,
        error.signal, error.stdout.length, error.stderr.length, Object.keys(error));
    }
  }
  write(await done((next) => cp.execFile('printf', ['é'], { encoding: 'latin1' }, next)));
  write(await done((next) => cp.execFile('echo', ['b'], { encoding: 'buffer' }, next)));

  // The synchronous ones.
  const sync = (file, args, options) => {
    const result = cp.spawnSync(file, args, options);
    write(Object.keys(result).join(), result.error?.message, result.error?.code, result.status, result.signal,
      result.output?.length, String(result.stdout).slice(0, 20), String(result.stdout).length);
  };
  sync('sh', ['-c', 'cat; exit 4'], { input: 'abc' });
  sync('no-such-file');
  sync('true', [], { cwd: '/no/such' });
  sync('sleep', ['5'], { timeout: 50 });
  sync('sh', ['-c', 'echo $A $B'], { env: { A: '1', B: undefined } });
  sync('sh', ['-c', 'echo $0'], { argv0: 'zed' });
  sync('echo $((1+2))', { shell: true });
  sync('echo', [1, null, { toString: () => 'text' }]);
  const over = cp.spawnSync('sh', ['-c', 'yes | head -c 200000'], { maxBuffer: 10 });
  write(over.error.code, over.status, over.signal, over.stdout.length >= 10);
  try {
    cp.execSync('echo x; echo bad >&2; exit 9', { stdio: 'pipe' });
  } catch (error) {
    write(error.message, error.status, error.signal, String(error.stdout), Object.keys(error));
  }
  write(cp.execFileSync('echo', ['q'], { encoding: 'utf8' }));

  // Messages, in both formats, and handles.
  for (const serialization of ['json', 'advanced']) {
    const child = cp.fork(__filename, ['child', 'z'], { serialization, argv0: 'named' });
    child.send({ list: [1, 'é', null], when: new Date(0), missing: undefined, map: new Map([[1, 2]]) });
    write(serialization, (await once(child, 'message'))[0]);
    const long = 'long '.repeat(100_000);
    write(child.send(long));
    write((await once(child, 'message'))[0].back === long);
    child.disconnect();
    write(child.connected, await once(child, 'exit'));
  }
  const child = cp.fork(__filename, ['child']);
  const shared = net.createServer();
  const port = await listening(shared);
  write(child.send('server', shared));
  await once(child, 'message');
  shared.close();
  write(await fetchFrom(port));
  const paused = net.createServer({ pauseOnConnect: true }, (socket) => child.send('socket', socket));
  write(await fetchFrom(await listening(paused)));
  paused.close();
  attempt('a handle', () => child.send('x', {}));
  attempt('no message', () => child.send());
  attempt('options', () => child.send('x', undefined, 5));
  attempt('a symbol', () => child.send(Symbol('a')));
  child.send('exit');
  write(await once(child, 'exit'));
  if (child.connected) await once(child, 'disconnect');
  child.on('error', (error) => write('error event', error.code));
  write(child.send('late', (error) => write('callback', error.code, error.message)));
  write(child.disconnect());
  await new Promise((resolve) => setTimeout(resolve, 10));

  // What is refused.
  attempt('spawn no file', () => cp.spawn(''));
  attempt('spawn num', () => cp.spawn(5));
  attempt('nul', () => cp.spawn('a\0'));
  attempt('args', () => cp.spawn('a', 5));
  attempt('cwd', () => cp.spawn('a', {cwd:5}));
  attempt('stdio', () => cp.spawn('a', {stdio:'x'}));
  attempt('stdio2', () => cp.spawn('a', {stdio:[{}]}));
  attempt('ipc2', () => cp.spawn('a', {stdio:['ipc','ipc']}));
  attempt('sync ipc', () => cp.spawnSync('a', {stdio:['ipc']}));
  attempt('uid', () => cp.spawn('a', {uid:'x'}));
  attempt('timeout', () => cp.spawnSync('a', {timeout:-1}));
  attempt('maxb', () => cp.spawnSync('a', {maxBuffer:'x'}));
  attempt('sig', () => cp.spawnSync('a', {killSignal:'SIGX'}));
  attempt('sig2', () => cp.spawnSync('a', {killSignal:500}));
  attempt('input', () => cp.spawnSync('a', {input:5}));
  attempt('fork ipc', () => cp.fork('a', {stdio:['pipe']}));
  attempt('fork args', () => cp.fork('a', 5));
  attempt('exec cb', () => cp.exec('a', {},5));
  attempt('execfile', () => cp.execFile('a', 'b'));
  attempt('env nul', () => cp.spawn('a', {env:{a:'b\0'}}));
  attempt('serialization', () => cp.spawn('a', {serialization:'x'}));

  // Ends that are asked for.
  const controller = new AbortController();
  const aborted = cp.spawn('sleep', ['5'], { signal: controller.signal });
  aborted.on('error', (error) => write(error.name, error.code, error.message, error.cause.name));
  controller.abort();
  write(await once(aborted, 'exit').catch((error) => error.name));
  write(getEventListeners(controller.signal, 'abort').length);
  const late = cp.spawn('sleep', ['5'], { timeout: 30, killSignal: 'SIGKILL' });
  write(await once(late, 'exit'), late.killed);
  const missing = cp.spawn('no-such-file', ['w']);
  write(await done((next) => missing.on('error', (error) => next(error.message, error.code, missing.pid))));
  const four = cp.spawn('cat', { stdio: ['pipe', 'pipe', 'inherit', 'pipe'] });
  write(four.stdio.length, four.stdio[2], four.stdio[3].constructor.name);
  four.stdin.end();
  await once(four, 'close');
  {
    using disposed = cp.spawn('sleep', ['5']);
    disposed.on('exit', (...values) => write('disposed', values));
  }
})();
