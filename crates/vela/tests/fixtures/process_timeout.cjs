// --process-timeout: what it prints of a program that is stopped, its exit code, its report, and the
// values and combinations that are refused.
const { spawnSync } = require('node:child_process');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');

const folder = fs.mkdtempSync(path.join(fs.realpathSync(os.tmpdir()), 'process-timeout-'));
process.on('exit', () => fs.rmSync(folder, { recursive: true }));

function run(flags, program, options) {
  const start = performance.now();
  const child = spawnSync(process.execPath, [...flags, '-e', program], { cwd: folder, encoding: 'utf8', ...options });
  const took = performance.now() - start;
  const text = child.stderr
    .replaceAll(process.execPath, '<node>')
    .replace(/\(node:\d+\)/g, '(node:N)')
    .replace(/\b(pid|fd) \d+/g, '$1 N')
    .replace(/:\d{4,5}\b/g, ':PORT')
    .replace(/due in \d+ms/g, 'due in Nms')
    .replace(/report\.\d+\.\d+\.\d+\.0\.001/, 'report.N')
    // The library's own frames, and the order of what is alike in both: no program sees them.
    .replace(/^ {4}at .*(?:node:internal|eval\]-wrapper).*\n/gm, '')
    .replace(/(?<=event loop alive:\n)(?: {4}.*\n)+/, (lines) => lines.split(/(?<=\n)/).sort().join(''));
  console.log(flags.join(' '), child.status, child.signal, JSON.stringify(child.stdout));
  console.log(text.replace(/^(?=.)/gm, '  | ').replace(/(eval\]:\d+):\d+/g, '$1:C'));
  return took;
}

const timeout = '--process-timeout=900ms';
const took = run([timeout], `process.on('exit', () => console.log('exit')); console.log('ready');
  function spin() { for (;;); }
  try { spin(); } finally { console.log('finally'); }`);
console.log(took >= 900);
run([timeout], `process.on('beforeExit', () => console.log('beforeExit')); process.on('exit', () => console.log('exit'));
  setTimeout(() => {}, 60000); setTimeout(() => {}, 90000); setTimeout(() => {}, 60000).unref();`);
run([timeout], `const net = require('net');
  const server = net.createServer().listen(0, '127.0.0.1', () => {
    net.connect(server.address().port, '127.0.0.1');
    require('dgram').createSocket('udp4').bind(0, '127.0.0.1');
    net.createServer().listen(0, '127.0.0.1').unref();
  });`);
run([timeout], `new (require('worker_threads').Worker)('setInterval(() => {}, 60000)', { eval: true, name: 'poller' });`);
run([timeout], `require('child_process').execFileSync('/bin/sleep', ['5']);`);
run([timeout, '--report-on-process-timeout'], 'function spin() { for (;;); } spin();');
for (const name of fs.readdirSync(folder)) {
  const { header, javascriptStack } = JSON.parse(fs.readFileSync(path.join(folder, name), 'utf8'));
  console.log(header.event, header.trigger, javascriptStack.stack[0].replace(/\d+\)$/, 'C)'));
}
// Those that end by themselves.
run(['--process-timeout', '1h'], 'console.log(1)');
run(['--process-timeout=30m'], 'setTimeout(() => process.exit(3), 1)');
run(['--process-timeout=9999999h'], '');
for (const value of ['30', '0s', '1.5s', '-1s', '1d', 'abc', ' 1s', '99999999999999999999h']) run([`--process-timeout=${value}`], '');
run(['--report-on-process-timeout'], '');
for (const option of [timeout, '--report-on-process-timeout']) run([], '', { env: { ...process.env, NODE_OPTIONS: option } });
