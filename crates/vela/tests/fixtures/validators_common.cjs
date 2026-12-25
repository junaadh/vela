// The validators nearly every operation calls: which errors they throw and whose frames are shown.
const EventEmitter = require('events');
const http = require('http');
const net = require('net');

function tell(name, run) {
  try {
    run();
    console.log(name, 'fine');
  } catch (error) {
    const at = [];
    for (const line of (error.stack ?? '').split('\n')) {
      // Where in the file is the only thing that is not Node's.
      if (line.startsWith('    at ')) at.push(line.trim().replace(/ \(?[^ ]*$/, ''));
    }
    console.log(name, error.name, error.code, error.message, at.slice(0, 2));
  }
}

const emitter = new EventEmitter();
tell('on', () => emitter.on('x', 1));
tell('once', () => emitter.once('x'));
tell('off', () => emitter.off('x', {}));
tell('on, a function', () => emitter.on('x', () => {}));
tell('getHeader', () => new http.OutgoingMessage().getHeader(3));
tell('setTimeout of a socket', () => new net.Socket().setTimeout('q'));
tell('setTimeout, negative', () => new net.Socket().setTimeout(-4));
tell('nextTick', () => process.nextTick(3));
tell('join', () => require('path').join(3));
tell('createServer, an array', () => http.createServer([1]));
tell('createServer, a number', () => http.createServer(1));
tell('randomInt', () => require('crypto').randomInt(1, 2, 3));
tell('setMaxListeners', () => emitter.setMaxListeners(-1));
tell('setMaxListeners, a string', () => emitter.setMaxListeners('1'));
tell('setMaxListeners, NaN', () => emitter.setMaxListeners(NaN));
tell('execFile', () => require('child_process').execFile('x', [], { cwd: 1 }));
tell('parseArgs', () => require('util').parseArgs(1));

Error.stackTraceLimit = 0;
tell('no frames', () => emitter.on('x', 1));
