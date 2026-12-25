'use strict';
// A listener of 'exit' that throws: who hears of it, what is not called again, and the exit code.
const { spawnSync } = require('node:child_process');

if (process.argv.length > 2) {
  const [, , handler, how] = process.argv;
  if (handler === 'listener') process.on('uncaughtException', (error, origin) => console.log('handled', error.message, origin));
  else if (handler === 'capture') process.setUncaughtExceptionCaptureCallback((error) => console.log('captured', error.message));
  else if (handler === 'throws') process.on('uncaughtException', () => { throw new Error('again'); });
  process.on('exit', (code) => {
    console.log('exit', code, process.exitCode);
    throw new Error('while it exits');
  });
  process.on('exit', () => console.log('not reached'));
  process.on('beforeExit', () => console.log('beforeExit'));
  if (how === 'code') process.exitCode = 3;
  else if (how === 'exit') process.exit(4);
  else if (how === 'throw') throw new Error('first');
} else {
  for (const handler of ['none', 'listener', 'capture', 'throws']) {
    for (const how of ['ends', 'code', 'exit', 'throw']) {
      const { status, stdout } = spawnSync(process.execPath, [__filename, handler, how], { encoding: 'utf8' });
      console.log(`== ${handler} ${how}: ${status}\n${stdout}`);
    }
  }
}
