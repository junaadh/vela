// A cluster: its events, how connections are shared, and how workers end. cluster.txt is what Node 26 prints.
'use strict';
const cluster = require('node:cluster');
const net = require('node:net');
const { once } = require('node:events');

if (cluster.isWorker) {
  const { worker } = cluster;
  const servers = [];
  worker.on('message', async (message) => {
    if (message.listen) {
      const server = net.createServer((socket) => socket.end(`worker ${worker.id}`));
      servers.push(server);
      server.on('error', (error) => process.send({ error: [error.name, error.code, error.syscall] }));
      server.listen(message.listen, () => process.send({ address: server.address()?.family ?? typeof server.address() }));
    } else if (message.end === 'own') {
      worker.disconnect();
    } else if (message.end === 'destroy') {
      worker.destroy();
    } else {
      process.send({
        id: worker.id, state: worker.state, connected: worker.isConnected(), dead: worker.isDead(), same: worker.process === process,
        variable: process.env.NODE_UNIQUE_ID, own: process.env.OWN, args: process.argv.slice(2), keys: Object.keys(cluster).filter((key) => !/^_[em]/.test(key)),
      });
    }
  });
  return;
}

const connect = (port) => new Promise((resolve) => {
  let text = '';
  const socket = net.connect(port, '127.0.0.1');
  socket.on('data', (data) => text += data);
  socket.on('error', (error) => resolve(error.code));
  socket.on('close', () => resolve(text));
});
const answer = async (worker, message) => {
  worker.send(message);
  return (await once(worker, 'message'))[0];
};

(async () => {
  const events = [];
  for (const name of ['setup', 'fork', 'online', 'listening', 'disconnect', 'exit']) {
    cluster.on(name, (worker, ...values) => events.push([name, worker.id ?? worker.args, ...values.map((value) => value?.port ? { ...value, port: 'N' } : value)]));
  }
  console.log(Object.keys(cluster), cluster.schedulingPolicy === cluster.SCHED_RR);
  cluster.setupPrimary({ args: ['given'] });
  const workers = [cluster.fork({ OWN: 1 }), cluster.fork({ OWN: 2 })];
  await Promise.all(workers.map((worker) => once(worker, 'online')));
  console.log(await answer(workers[0], {}), Object.keys(cluster.workers));

  // One port for both, whose connections take turns; a server of no one else's is in the way.
  const other = net.createServer().listen(0, '127.0.0.1');
  await once(other, 'listening');
  const { port } = other.address();
  console.log(await answer(workers[0], { listen: { port, host: '127.0.0.1' } }));
  other.close();
  await once(other, 'close');
  for (const worker of workers) {
    const listening = once(cluster, 'listening');
    console.log(await answer(worker, { listen: { port, host: '127.0.0.1' } }));
    await listening;
  }
  console.log([await connect(port), await connect(port), await connect(port), await connect(port)].sort());

  // The ends: asked for by the worker, by the primary, and a signal.
  workers[0].send({ end: 'own' });
  console.log(await once(workers[0], 'exit'), workers[0].exitedAfterDisconnect, workers[0].state, workers[0].isDead());
  const killed = cluster.fork();
  await once(killed, 'online');
  killed.process.kill('SIGKILL');
  console.log(await once(killed, 'exit'), killed.exitedAfterDisconnect);
  const destroyed = cluster.fork();
  await once(destroyed, 'online');
  destroyed.send({ end: 'destroy' });
  console.log(await once(destroyed, 'exit'), destroyed.exitedAfterDisconnect);
  await new Promise((resolve) => cluster.disconnect(resolve));
  if (!workers[1].isDead()) await once(workers[1], 'exit');
  console.log(Object.keys(cluster.workers));
  for (const id of [1, 2, 3, 4]) console.log(events.filter((event) => event[1] === id).sort((a, b) => a[0] < b[0] ? -1 : 1));
  console.log(events.filter((event) => event[0] === 'setup').length);

  const plain = cluster.Worker({ id: 7 });
  console.log(plain instanceof cluster.Worker, plain.id, plain.state, plain.process);
  try {
    cluster.setupPrimary({ inspectPort: null });
    cluster.fork();
  } catch (error) {
    console.log(error.name, error.code, error.message);
  }
})();
