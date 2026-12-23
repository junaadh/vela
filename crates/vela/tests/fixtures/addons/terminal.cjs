// `tty` on terminals that are not the program's own: what the constructors refuse, raw mode,
// reading without holding a thread, and which descriptors a stream closes. terminal.txt is what
// Node 26 prints.
'use strict';
const fs = require('node:fs');
const tty = require('node:tty');
const { spawnSync } = require('node:child_process');
const addon = require('./terminal.node');

const attempt = (make) => {
  try {
    make();
    console.log('made');
  } catch (error) {
    console.log(error.name, error.code, error.message, error.info);
  }
};
const file = fs.openSync(__filename);
for (const Stream of [tty.ReadStream, tty.WriteStream]) {
  for (const fd of [-1, 1.5, 'x', undefined, NaN, file, 9999]) attempt(() => new Stream(fd));
}
const isOpen = (fd) => {
  try {
    fs.fstatSync(fd);
    return true;
  } catch (error) {
    return error.code;
  }
};

const [controlling, program, watching] = addon.open();
console.log(tty.isatty(controlling), tty.isatty(program), tty.isatty(file), tty.isatty(-1));
console.log('for a child', spawnSync('test', ['-t', '0'], { stdio: [program, 'ignore', 'ignore'] }).status);

const input = new tty.ReadStream(program);
const output = new tty.ReadStream(controlling);
input.setEncoding('utf8');
output.setEncoding('utf8');
console.log(input.isTTY, input.isRaw, input.fd, addon.cooked(watching));
console.log(input.setRawMode(true) === input, input.isRaw, addon.cooked(watching));
input.on('data', (text) => {
  console.log('typed', JSON.stringify(text));
  if (text === 'one') {
    fs.writeSync(watching, 'shown');
  } else {
    input.destroy();
  }
});
output.on('data', (text) => {
  console.log('shown', JSON.stringify(text));
  fs.writeSync(controlling, 'two');
});
input.on('close', () => {
  // A stream has a descriptor of its own for the program's end.
  console.log('closed', isOpen(program), addon.cooked(watching));
  output.destroy();
});
output.on('close', () => console.log('closed', isOpen(controlling)));
// Nothing is there yet: the reads wait, and say so to nobody.
setTimeout(() => fs.writeSync(controlling, 'one'), 20);
