// Node's REPL and the vm rules under it. `repl.txt` is what Node 26.12.1 prints.
// The asynchronous parts run one after another, so the order of the output does not
// depend on timing. The immediates go first: a REPL captures uncaught exceptions.
const vm = require('vm');
const net = require('net');
const repl = require('repl');
const { PassThrough } = require('stream');

// A lexical declaration against earlier declarations and restricted global properties.
function redeclare(kind, setup, code) {
  const ctx = vm.createContext(kind === 'plain' ? {} : vm.constants.DONT_CONTEXTIFY);
  setup(ctx);
  try {
    vm.runInContext(code, ctx);
    return 'ok';
  } catch (e) {
    return e.name;
  }
}
for (const kind of ['plain', 'uncontextified']) {
  console.log(kind, [
    redeclare(kind, (c) => vm.runInContext("Object.defineProperty(this, 'foo', { value: 1 })", c), 'let foo = 2'),
    redeclare(kind, (c) => Object.defineProperty(c, 'foo', { value: 1, configurable: true }), 'let foo = 2'),
    redeclare(kind, (c) => { c.foo = 1; }, 'let foo = 2'),
    redeclare(kind, (c) => vm.runInContext('var foo = 1', c), 'let foo = 2'),
    redeclare(kind, (c) => vm.runInContext('let foo = 1', c), 'var foo = 2'),
    redeclare(kind, () => {}, 'let Array = 2'),
    redeclare(kind, () => {}, 'let undefined = 2'),
  ].join(' '));
}

// An uncontextified global has the built-ins as its own, hidden properties.
{
  const ctx = vm.createContext(vm.constants.DONT_CONTEXTIFY);
  const own = Object.getOwnPropertyNames(ctx);
  const fixed = Object.getOwnPropertyDescriptor(ctx, 'undefined');
  console.log('builtins', Object.keys(ctx).length, own.includes('Array'), own.includes('globalThis'),
    Object.getOwnPropertyDescriptor(ctx, 'globalThis').value === ctx, fixed.configurable, fixed.writable,
    vm.runInContext('this === globalThis && Array === globalThis.Array', ctx));
}

// After an immediate throws, the immediates queued behind it still run.
function immediates(next) {
  const seen = [];
  process.once('uncaughtException', (err) => seen.push('caught ' + err.message));
  setImmediate(() => { seen.push(1); throw new Error('boom'); });
  setImmediate(() => seen.push(2));
  setImmediate(() => seen.push(3));
  setImmediate(() => setImmediate(() => {
    console.log('immediates', seen.join(' '));
    next();
  }));
}

// Writes the kernel takes at once are sent before a `destroy()` right after them.
function writeThenDestroy(next) {
  const server = net.createServer((conn) => {
    conn.write('a\n');
    conn.write('b\n');
    console.log('pending', conn.writableLength);
    conn.destroy();
    server.close();
  });
  server.listen(0, '127.0.0.1', () => {
    let got = '';
    const client = net.connect(server.address().port, '127.0.0.1');
    client.setEncoding('utf8');
    client.on('data', (d) => got += d);
    client.on('close', () => {
      console.log('socket', JSON.stringify(got));
      next();
    });
  });
}

function startRepl() {
  const input = new PassThrough();
  const output = new PassThrough();
  let text = '';
  output.setEncoding('utf8');
  output.on('data', (d) => text += d);
  const server = repl.start({ input, output, prompt: '', terminal: false });
  return { server, input, output, read: () => text };
}

// The REPL's own context: `this` and `globalThis` are the context, not the main global.
function context(next) {
  const { server, input, read } = startRepl();
  for (const line of ['globalThis.counter = 0;', 'this.other = 1', 'var third = 1', 'globalThis === this']) {
    input.write(line + '\n');
  }
  console.log('context', server.context.counter, server.context.other, server.context.third,
    typeof globalThis.counter, typeof globalThis.other, JSON.stringify(read()));
  server.close();
  next();
}

// SyntaxErrors with V8's wording.
function syntaxErrors(next) {
  const { server, input, read } = startRepl();
  for (const line of ['let x y;', 'a = 1 2', 'x "str"', '}', 'var 1a', '@', 'if (a) else']) {
    input.write(line + '\n');
  }
  console.log(read().split('\n').filter((l) => l.startsWith('Uncaught')).join('\n'));
  server.close();
  next();
}

// Completion evaluates nothing with side effects.
function completion(next) {
  const { server, input } = startRepl();
  input.write('globalThis.calls = 0;\nfunction bump() { return calls++; }\n');
  server.complete('bump().', (err, data) => {
    console.log('complete', err, JSON.stringify(data), server.context.calls);
    server.close();
    next();
  });
}

// Top-level await, with arrow functions and methods inside.
function topLevelAwait(next) {
  const { server, input, output } = startRepl();
  let results = '';
  const onData = (d) => {
    results += d;
    if (results.split('\n').length > 2) {
      output.off('data', onData);
      console.log('await', JSON.stringify(results));
      server.close();
      next();
    }
  };
  output.on('data', onData);
  input.write('await (async () => { let p = await 20; return p + 1; })()\n');
  input.write('class A { async m() { await 0 } }; await 1\n');
}

const steps = [immediates, writeThenDestroy, context, syntaxErrors, completion, topLevelAwait];
(function step(i) {
  if (i < steps.length) steps[i](() => step(i + 1));
})(0);
