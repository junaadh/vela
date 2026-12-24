'use strict';
// node:dgram over its handle: the order of events, errors and sizes.
const dgram = require('node:dgram');
const dns = require('node:dns');

const shape = (e) => `${e.name} ${e.code} ${e.message}`;
const thrown = (label, f) => {
  try {
    console.log(label, 'gave', f());
  } catch (e) {
    console.log(label, shape(e));
  }
};

function arguments_() {
  thrown('type', () => dgram.createSocket('udp5'));
  const s = dgram.createSocket('udp4');
  thrown('address', () => s.address());
  thrown('remoteAddress', () => s.remoteAddress());
  thrown('broadcast', () => s.setBroadcast(true));
  thrown('ttl', () => s.setTTL(16));
  thrown('ttl string', () => s.setTTL('16'));
  thrown('multicast ttl', () => s.setMulticastTTL(16));
  thrown('loopback', () => s.setMulticastLoopback(true));
  thrown('send buffer', () => s.getSendBufferSize());
  thrown('recv buffer', () => s.setRecvBufferSize(-1));
  thrown('interface', () => s.setMulticastInterface(3));
  thrown('membership', () => s.addMembership());
  thrown('send', () => s.send(5, 1, '127.0.0.1'));
  thrown('port', () => s.send('x', 0, '127.0.0.1'));
  thrown('range', () => s.send(Buffer.from('ab'), 1, 4, 80, '127.0.0.1'));
  thrown('disconnect', () => s.disconnect());
  s.close();
  thrown('closed', () => s.close());
  thrown('closed send', () => s.send('x', 80));
}

function options(next) {
  const s = dgram.createSocket({ type: 'udp4', recvBufferSize: 4096, sendBufferSize: 2048 });
  s.bindSync();
  console.log('sizes', s.getRecvBufferSize(), s.getSendBufferSize());
  thrown('ttl range', () => s.setTTL(1000));
  console.log('ttl', s.setTTL(16), s.setMulticastTTL(0), s.setMulticastLoopback(false));
  thrown('bad group', () => s.addMembership('256.0.0.1'));
  thrown('not joined', () => s.dropMembership('224.0.0.114'));
  thrown('bad interface', () => s.setMulticastInterface('nope'));
  thrown('again', () => s.bindSync());
  s.close(next);
}

function talk(next) {
  const server = dgram.createSocket('udp4');
  const client = dgram.createSocket('udp4');
  server.on('message', (message, info) => {
    console.log('server got', message.toString(), info.family, info.size, info.address);
    server.send(['re: ', message], info.port, info.address);
  });
  let replies = 0;
  client.on('message', (message) => {
    console.log('client got', message.toString());
    if (++replies < 2) return;
    client.disconnect();
    client.close();
    server.close(next);
  });
  server.bind(0, '127.0.0.1', () => {
    const { port } = server.address();
    client.connect(port, () => {
      console.log('connected', client.remoteAddress().port === port);
      process.nextTick(() => console.log('tick after connect'));
      thrown('connected again', () => client.connect(port));
      thrown('connected send', () => client.send('x', port, '127.0.0.1'));
      client.send('one', (error, bytes) => console.log('sent', error, bytes));
      client.send(Buffer.from('xtwox'), 1, 3, (error, bytes) => console.log('sent', error, bytes));
    });
  });
  client.on('listening', () => console.log('client listening'));
}

function errors(next) {
  const first = dgram.createSocket('udp4');
  first.bind(0, '127.0.0.1', () => {
    const { port } = first.address();
    const second = dgram.createSocket('udp4');
    second.on('error', (e) => {
      console.log('second', e.code, e.syscall, e.message.replace(String(port), 'PORT'));
      second.send(Buffer.alloc(70000), port, '127.0.0.1', (error) => {
        console.log('too long', error.code, error.syscall);
        second.close();
        first.close(next);
      });
    });
    second.bind(port, '127.0.0.1');
  });
}

function lookups(next) {
  const failing = new Error('no such name');
  const s = dgram.createSocket({ type: 'udp4', lookup: (name, family, callback) => {
    console.log('lookup', name, family);
    if (name === 'bad') process.nextTick(callback, failing);
    else dns.lookup('127.0.0.1', family, callback);
  } });
  s.bind(0, () => {
    s.send('x', 9, 'bad', (error) => {
      console.log('failed', error === failing);
      s.close(next);
    });
  });
}

async function disposal() {
  const s = dgram.createSocket('udp4');
  s.on('close', () => console.log('close event'));
  await s[Symbol.asyncDispose]();
  await s[Symbol.asyncDispose]();
  console.log('disposed');
}

arguments_();
options(() => talk(() => errors(() => lookups(disposal))));
