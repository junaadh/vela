// Ports, channels and the surface of Worker.
const {
  BroadcastChannel, MessageChannel, MessagePort, moveMessagePortToContext, receiveMessageOnPort, Worker,
} = require('node:worker_threads');
const { createHook, executionAsyncResource } = require('node:async_hooks');

const attempt = (name, run) => {
  try {
    console.log(name, run());
  } catch (error) {
    console.log(name, error.name, error.code, error.message);
  }
};

const steps = [
  function constructors(done) {
    attempt('MessagePort()', () => MessagePort());
    attempt('new MessagePort()', () => new MessagePort());
    attempt('MessageChannel()', () => MessageChannel());
    const { port1 } = new MessageChannel();
    console.log(port1 instanceof MessagePort, port1.constructor === MessagePort, MessagePort.name);
    port1.close(done);
  },
  function closedPorts(done) {
    const { port1, port2 } = new MessageChannel();
    const bytes = new ArrayBuffer(4);
    port1.close(() => {
      console.log('closed', port1.hasRef());
      done();
    });
    attempt('transfer closed', () => port2.postMessage(null, [bytes, port1]));
    console.log(bytes.byteLength);
    attempt('move closed', () => moveMessagePortToContext(port1, {}));
    attempt('post on closed', () => port1.postMessage(1));
    attempt('post what cannot be cloned on closed', () => port1.postMessage(() => {}));
  },
  function closeWhileReceiving(done) {
    const { port1, port2 } = new MessageChannel();
    port1.on('message', (message) => {
      console.log('got', message);
      process.nextTick(() => console.log('tick', message));
      port1.close();
    });
    port1.on('close', done);
    port2.postMessage('one');
    port2.postMessage('two');
    port2.postMessage('three');
  },
  function portsOfAnEvent(done) {
    const outer = new MessageChannel();
    const inner = new MessageChannel();
    outer.port2.onmessage = ({ data, ports, type, target }) => {
      console.log(type, target === outer.port2, ports.length, ports[0] === data.port);
      outer.port1.close(done);
      inner.port1.close();
    };
    outer.port1.postMessage({ port: inner.port2 }, [inner.port2]);
  },
  function order(done) {
    const [a, b, c] = ['a', 'b', 'c'].map(() => new BroadcastChannel('order'));
    const seen = [];
    for (const channel of [c, b, a]) {
      channel.onmessage = ({ data, target }) => {
        seen.push(`${data} at ${target === a ? 'a' : target === b ? 'b' : 'c'}`);
        if (seen.length === 6) {
          console.log(seen.join(', '));
          for (const each of [a, b, c]) each.close();
          done();
        }
      };
    }
    c.postMessage('c');
    b.postMessage('b');
    a.postMessage('a');
  },
  function broadcast(done) {
    attempt('symbol name', () => new BroadcastChannel(Symbol('x')));
    attempt('no name', () => new BroadcastChannel());
    const channel = new BroadcastChannel(1);
    const other = new BroadcastChannel('1');
    attempt('nothing', () => channel.postMessage());
    attempt('a channel', () => channel.postMessage(new MessageChannel()));
    channel.postMessage({ value: 1 });
    console.log(receiveMessageOnPort(other), receiveMessageOnPort(other));
    console.log(channel);
    channel.close();
    other.close();
    console.log(channel);
    attempt('after close', () => channel.postMessage(1));
    attempt('of another', () => BroadcastChannel.prototype.close.call({}));
    done();
  },
  function hooks(done) {
    const events = [];
    const hook = createHook({
      init(id, type, trigger, resource) {
        if (type === 'MESSAGEPORT') events.push(resource);
      },
    }).enable();
    const { port1, port2 } = new MessageChannel();
    hook.disable();
    console.log(events.length, events[0] === port1, events[1] === port2);
    port2.on('message', () => {
      console.log('resource', executionAsyncResource() === port2);
      port2.close(done);
    });
    port1.postMessage(0);
  },
  function workerEvent(done) {
    process.once('worker', (worker) => console.log('worker', worker instanceof Worker));
    const worker = new Worker('console.log(process.argv.slice(1), __filename, typeof require)', { eval: true, argv: ['a', 1], stdout: true });
    worker.stdout.on('data', (chunk) => console.log('out', `${chunk}`.trim()));
    worker.on('message', () => {});
    worker.on('exit', (code) => {
      console.log(code, worker.listenerCount('message'), worker.threadId);
      done();
    });
  },
  function evalError(done) {
    const worker = new Worker('Error.prepareStackTrace = () => { throw new Error("no"); };\nthrow new Error("said");', { eval: true });
    worker.on('error', (error) => console.log(error.message, error.stack));
    worker.on('exit', () => done());
  },
  function threadIds(done) {
    new Worker(`const { Worker, threadId, parentPort } = require('worker_threads');
      const inner = new Worker('require("worker_threads").parentPort.postMessage(require("worker_threads").threadId)', { eval: true });
      inner.on('message', (id) => parentPort.postMessage(id > threadId));`, { eval: true }).on('message', (above) => console.log('above', above)).on('exit', () => done());
  },
  function terminated(done) {
    const worker = new Worker('setInterval(() => {}, 1000)', { eval: true });
    worker.once('online', () => {
      worker.unref();
      worker.terminate().then((code) => {
        console.log('terminated', code);
        done();
      });
    });
  },
];
(function next() {
  const step = steps.shift();
  if (step === undefined) return;
  console.log(`-- ${step.name}`);
  step(() => setImmediate(next));
})();
