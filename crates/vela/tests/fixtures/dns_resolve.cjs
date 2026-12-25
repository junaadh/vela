// A name server of the test's own, so that no lookup leaves the machine.
const dns = require('dns');
const dgram = require('dgram');

const name = (text) => Buffer.concat([...text.split('.').map((l) => Buffer.from([l.length, ...Buffer.from(l)])), Buffer.alloc(1)]);
const u16 = (...n) => Buffer.from(n.flatMap((v) => [v >> 8, v & 0xff]));
const u32 = (...n) => Buffer.from(n.flatMap((v) => [v >>> 24, (v >> 16) & 0xff, (v >> 8) & 0xff, v & 0xff]));
const text = (s) => Buffer.from([s.length, ...Buffer.from(s)]);

const records = {
  1: Buffer.from([1, 2, 3, 4]),
  28: Buffer.from([0x20, 1, 0x0d, 0xb8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]),
  2: name('ns.example.org'),
  5: name('alias.example.org'),
  6: Buffer.concat([name('ns.example.org'), name('admin.example.org'), u32(2000000001, 7200, 3600, 1209600, 300)]),
  12: name('host.example.org'),
  15: Buffer.concat([u16(10), name('mx.example.org')]),
  16: Buffer.concat([text('v=spf1'), text('second')]),
  33: Buffer.concat([u16(1, 2, 8080), name('srv.example.org')]),
  35: Buffer.concat([u16(100, 50), text('s'), text('SIP+D2U'), text(''), name('_sip._udp.example.org')]),
  52: Buffer.from([3, 1, 1, 0xab, 0xcd]),
  257: Buffer.concat([Buffer.from([0]), text('issue'), Buffer.from('ca.example.net')]),
};
const all = [1, 28, 15, 2, 16, 33, 12, 35, 6, 52, 257];
const codes = { formerr: 1, servfail: 2, nxdomain: 3, notimp: 4, refused: 5 };

const seen = [];
const server = dgram.createSocket('udp4');
server.on('message', (query, from) => {
  let at = 12;
  const labels = [];
  while (query[at] !== 0) {
    labels.push(query.toString('latin1', at + 1, at + 1 + query[at]));
    at += 1 + query[at];
  }
  const asked = labels.join('.');
  const type = query.readUInt16BE(at + 1);
  const question = query.subarray(12, at + 5);
  const first = labels[0];
  seen.push(`${asked} ${type} ${query.readUInt16BE(2)} ${query.length - at - 5}`);
  if (first === 'silent') return;
  const answers = first === 'empty' || first in codes ? [] : type === 255 ? all : first === 'other' ? [2] : [type];
  const header = Buffer.concat([query.subarray(0, 2), u16(0x8180 | (codes[first] ?? 0), 1, answers.length, 0, 0)]);
  const body = answers.map((t) => Buffer.concat([u16(0xc00c, t, 1), u32(t === 1 ? 300 : 600), u16(records[t].length), records[t]]));
  const reply = first === 'garbled' ? Buffer.from([query[0], query[1], 1]) : Buffer.concat([header, question, ...body]);
  server.send(reply, from.port, from.address);
});

const show = (label, value) => console.log(label, JSON.stringify(value, (k, v) => (v instanceof ArrayBuffer ? [...new Uint8Array(v)] : v === undefined ? 'undefined' : v)));
const failure = (e) => ({ name: e.name, message: e.message, code: e.code, errno: e.errno, syscall: e.syscall, hostname: e.hostname, keys: Object.keys(e), ctor: e.constructor.name });

server.bind(0, '127.0.0.1', async () => {
  const address = `127.0.0.1:${server.address().port}`;
  const resolver = new dns.promises.Resolver();
  resolver.setServers([address]);
  show('servers', resolver.getServers().map((s) => s.replace(/\d+$/, 'PORT')));
  for (const method of ['resolve4', 'resolve6', 'resolveAny', 'resolveCaa', 'resolveCname', 'resolveMx', 'resolveNaptr', 'resolveNs', 'resolvePtr', 'resolveSoa', 'resolveSrv', 'resolveTlsa', 'resolveTxt']) {
    show(method, await resolver[method]('Example.ORG'));
  }
  show('ttl4', await resolver.resolve4('example.org', { ttl: true }));
  show('ttl6', await resolver.resolve6('example.org', { ttl: true }));
  show('resolve', await resolver.resolve('example.org'));
  show('resolve MX', await resolver.resolve('example.org', 'MX'));
  show('idna', await resolver.resolve4('bücher.example'));
  show('reverse', await resolver.reverse('10.1.2.3'));
  show('reverse6', await resolver.reverse('2001:db8::2'));
  for (const first of ['empty', 'other', 'formerr', 'servfail', 'nxdomain', 'notimp', 'refused', 'garbled']) {
    await resolver.resolve4(`${first}.example.org`).then((v) => show(first, v), (e) => show(first, failure(e)));
  }
  await resolver.reverse('nonsense').catch((e) => show('reverse nonsense', failure(e)));
  await resolver.resolve4('a..b').catch((e) => show('bad name', failure(e)));

  const quick = new dns.Resolver({ timeout: 100, tries: 2 });
  quick.setServers([address]);
  quick.resolve4('silent.example.org', (err) => {
    show('timeout', failure(err));
    const patient = new dns.Resolver();
    patient.setServers([address]);
    patient.resolve4('silent.example.org', (err) => {
      show('cancel', failure(err));
      closed();
    });
    try {
      patient.setServers([address]);
    } catch (e) {
      show('while pending', [e.code, e.message.replace(/\d{4,5}/, 'PORT')]);
    }
    setTimeout(() => patient.cancel(), 20);
  });

  function closed() {
    show('seen', seen);
    server.close(() => {
      quick.resolve4('example.org', (err) => {
        show('refused', failure(err));
        lookups();
      });
    });
  }
});

const own = new dns.Resolver();
for (const bad of [['x'], 'x', [1], ['1.2.3.4:99999']]) {
  try {
    own.setServers(bad);
  } catch (e) {
    show('set', [e.code, e.message]);
  }
}
own.setServers(['8.8.8.8', '[0:0:0::1]:5353', '2001:DB8::0:1', '::ffff:1.2.3.4', '[::1]']);
show('get', own.getServers());
for (const bad of [['x'], ['1.1.1.1', '2.2.2.2']]) {
  try {
    own.setLocalAddress(...bad);
  } catch (e) {
    show('local', [e.name, e.code, e.message]);
  }
}
for (const options of [{ timeout: -2 }, { tries: 0 }, { timeout: '1' }]) {
  try {
    new dns.Resolver(options);
  } catch (e) {
    show('options', [e.code, e.message]);
  }
}
show('flags', [dns.ADDRCONFIG, dns.ALL, dns.V4MAPPED, Object.keys(dns), Object.keys(dns.promises)]);

// One after the other: the order of lookups on the thread pool is not told.
function lookups() {
  dns.lookup('127.0.0.1', (...a) => {
    show('lookup ip', a);
    dns.lookup('localhost', 4, (...b) => {
      show('lookup localhost', b);
      dns.lookup('localhost', { family: 4, all: true }, (...c) => {
        show('lookup all', c);
        dns.lookupService('127.0.0.1', 22, (...d) => show('service', d));
      });
    });
  });
}
