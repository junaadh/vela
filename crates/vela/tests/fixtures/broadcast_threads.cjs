// BroadcastChannel between the main thread, a worker and a worker of that one.
const { Worker, BroadcastChannel, workerData, parentPort, receiveMessageOnPort } = require('worker_threads');
const role = workerData ?? 'main';
const channel = (name = 'all') => new BroadcastChannel(name);

// What a thread hears it keeps, and tells when the main thread says the end.
function listen(heard, done) {
  const all = channel();
  all.onmessage = ({ data }) => {
    if (data !== 'end') return void heard.push(data);
    done();
    all.close();
  };
  return all;
}

// A channel keeps its thread running until closed.
function say(name, data) {
  const once = channel(name);
  once.postMessage(data);
  once.close();
}

const start = (name) => new Promise((resolve) => {
  const worker = new Worker(__filename, { workerData: name });
  worker.once('message', () => resolve(worker));
});
const exited = (worker) => new Promise((resolve) => worker.once('exit', resolve));
const reported = new Promise((resolve) => {
  if (role !== 'main') return;
  const reports = channel('reports');
  const got = [];
  reports.onmessage = ({ data }) => {
    got.push(data);
    if (got.length === 2) resolve(got.sort()), reports.close();
  };
});

if (role === 'main') {
  (async () => {
    const early = channel();
    early.postMessage('before any thread');
    const child = await start('child');
    const all = channel();
    const own = [];
    early.onmessage = ({ data }) => own.push(data);
    for (let i = 0; i < 3; i++) all.postMessage({ n: i });
    all.postMessage(new Map([['k', new Set([1])]]));
    try { all.postMessage(() => {}); } catch (error) { console.log(error.name); }
    all.postMessage('end');
    all.close();
    for (const line of await reported) console.log(line);
    console.log('main heard', own.length);
    early.close();
    await exited(child);
    // A worker that posts and ends at once.
    const last = channel('last');
    const words = new Promise((resolve) => { last.onmessage = resolve; });
    new Worker(__filename, { workerData: 'brief' });
    console.log('last words', (await words).data);
    last.close();
    // One that only listens ends when its channel closes, and one that unrefs it at once.
    const listener = await start('listener');
    say('stop', 1);
    console.log('listener', await exited(listener));
    console.log('unref', await exited(new Worker(__filename, { workerData: 'unref' })));
    // What is posted while a worker ends is dropped.
    const ending = await start('listener');
    const gone = ending.terminate();
    for (let i = 0; i < 100; i++) say('stop', i);
    await gone;
    say('stop', 'after');
    console.log('terminated');
  })().then(() => process.exit());
  // Kept open, so that `process.exit` above is what ends it once all is said.
} else if (role === 'child') {
  const heard = [];
  listen(heard, async () => {
    const grand = await exitedGrand;
    say('reports', `child heard ${require('util').inspect(heard)}`);
    void grand;
  });
  let exitedGrand;
  start('grandchild').then((grand) => {
    exitedGrand = exited(grand);
    parentPort.postMessage('ready');
  });
} else if (role === 'grandchild') {
  const heard = [];
  listen(heard, () => say('reports', `grandchild heard ${heard.length}`));
  parentPort.postMessage('ready');
} else if (role === 'brief') {
  say('last', 'bye');
} else if (role === 'listener') {
  const stop = channel('stop');
  stop.onmessage = () => stop.close();
  parentPort.postMessage('ready');
} else {
  channel('stop').unref();
}
