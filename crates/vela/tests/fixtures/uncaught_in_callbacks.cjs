// The order of what follows a throw of an immediate or a timer that a listener handles.
const { execFileSync } = require('child_process');

const prelude = `const log = [];
const L = (x) => log.push(x);
process.on('uncaughtException', (e) => { L('caught ' + e.message); process.nextTick(() => L('tick-of-handler ' + e.message)); });
process.on('exit', () => console.log(log.join(' | ')));
const wait = () => { const t = Date.now(); while (Date.now() - t < 5); };
`;
const programs = [
  // Among others of the check phase.
  `setImmediate(() => L('a'));
setImmediate(() => { process.nextTick(() => L('tick-of-thrower')); Promise.resolve().then(() => L('micro-of-thrower')); setImmediate(() => L('queued-by-thrower')); setTimeout(() => L('timer'), 0); wait(); throw new Error('one'); });
setImmediate(() => { L('b'); process.nextTick(() => L('tick-b')); });
setImmediate(() => { L('c'); throw new Error('two'); });
setImmediate(() => { L('d'); throw new Error('three'); });
setImmediate(() => L('e'));`,
  // The last of it.
  `setImmediate(() => { process.nextTick(() => L('tick-of-thrower')); setTimeout(() => L('timer'), 0); setImmediate(() => L('next')); wait(); throw new Error('only'); });`,
  // A timer, with others due.
  `setTimeout(() => {
  setTimeout(() => { L('a'); process.nextTick(() => L('tick-a')); setImmediate(() => L('immediate')); throw new Error('one'); }, 1);
  setTimeout(() => { L('b'); process.nextTick(() => L('tick-b')); }, 1);
  setTimeout(() => L('c'), 1);
  wait();
}, 1);`,
];
for (const program of programs) console.log(execFileSync(process.execPath, ['-e', prelude + program], { encoding: 'utf8' }).trim());
