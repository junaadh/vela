// What an HTTP/2 server makes of frames written by hand: its events, and the frames it answers with.
const http2 = require('http2');
const net = require('net');

const F = (type, flags, id, payload = Buffer.alloc(0)) => {
  const head = Buffer.alloc(9);
  head.writeUIntBE(payload.length, 0, 3);
  head[3] = type;
  head[4] = flags;
  head.writeUInt32BE(id, 5);
  return Buffer.concat([head, payload]);
};
const S = (s) => Buffer.concat([Buffer.from([s.length]), Buffer.from(s, 'latin1')]);
const lit = (n, v) => Buffer.concat([Buffer.from([0]), S(n), S(v)]);
const M = [':method', 'GET'], P = [':path', '/'], Sc = [':scheme', 'http'], A = [':authority', 'a'];
const block = (...pairs) => Buffer.concat(pairs.map(([n, v]) => lit(n, v)));
const req = (method = 'GET', ...more) => block([':method', method], P, Sc, A, ...more);
const R = (...pairs) => [F(1, 5, 1, block(...pairs))];
const PRE = Buffer.from('PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n');
const SET = F(4, 0, 0);
const cases = {
  priority:[F(2,0,1,Buffer.from([0,0,0,0,9]))], priority0:[F(2,0,0,Buffer.from([0,0,0,0,9]))],prioritylen:[F(2,0,1,Buffer.from([0,0,0,0]))],
  ok:[F(1,5,1,req())], upper:[F(1,5,1,req('GET',['Foo','x']))], badchar:[F(1,5,1,req('GET',['f oo','x'],['ok','y']))], badval:[F(1,5,1,req('GET',['foo','x\x01'],['ok','y']))], ws:[F(1,5,1,req('GET',['foo',' x'],['ok','y']))], conn:[F(1,5,1,req('GET',['connection','close']))],
  cl:[F(1,4,1,req('POST',['content-length','3'])),F(0,1,1,Buffer.from('ab'))], clover:[F(1,4,1,req('POST',['content-length','1'])),F(0,1,1,Buffer.from('ab'))],
  nopath:[F(1,5,1,Buffer.concat([lit(':method','GET'),lit(':scheme','http')]))],
  even:[F(1,5,2,req())], data0:[F(0,0,0)], dataidle:[F(0,0,1,Buffer.from('a'))], rst0:[F(3,0,0,Buffer.alloc(4))], rstidle:[F(3,0,1,Buffer.alloc(4))],
  ping:[F(6,0,0,Buffer.from('12345678'))],pingack:[F(6,1,0,Buffer.from('12345678'))],pinglen:[F(6,0,0,Buffer.from('1234567'))],ping1:[F(6,0,1,Buffer.from('12345678'))],
  cont:[F(9,4,1,req())], contmid:[F(1,1,1,req()),F(6,0,0,Buffer.from('12345678'))], big:[F(0,0,1,Buffer.alloc(16385))], comp:[F(1,5,1,Buffer.from([0xff,0xff,0xff,0xff,0xff,0xff]))], comp2:[F(1,5,1,Buffer.from([0xfe]))],
  wu0:[F(8,0,0,Buffer.alloc(4))], wuidle:[F(8,0,1,Buffer.from([0,0,0,1]))], wuover:[F(8,0,0,Buffer.from([0x7f,255,255,255]))], push:[F(5,4,1,Buffer.concat([Buffer.from([0,0,0,2]),req()]))],
  goaway:[F(7,0,0,Buffer.concat([Buffer.from([0,0,0,0,0,0,0,2]),Buffer.from('hey')]))], goawaybad:[F(7,0,0,Buffer.from([0,0,0,1,0,0,0,2]))],
  setack:[F(4,1,0),F(4,1,0)], setpush:[F(4,0,0,Buffer.from([0,2,0,0,0,2]))], setwin:[F(4,0,0,Buffer.from([0,4,0xff,0,0,2]))], setlen:[F(4,0,0,Buffer.from([0,4,0xff,0,0]))],
  trail:[F(1,4,1,req('POST')),F(0,0,1,Buffer.from('ab')),F(1,5,1,lit('t','v'))], trailne:[F(1,4,1,req('POST')),F(1,4,1,lit('t','v'))], trailps:[F(1,4,1,req('POST')),F(1,5,1,lit(':path','v'))],
  afterend:[F(1,5,1,req('POST')),F(0,0,1,Buffer.from('ab'))], hafterend:[F(1,5,1,req('POST')),F(1,5,1,req('POST'))], lower:[F(1,5,3,req()),F(1,5,1,req())], pad:[F(1,4,1,req('POST')),F(8|0,0,1,Buffer.from([0,0,0,5])),F(0,9,1,Buffer.from([2,65,66,0,0]))], padbad:[F(1,4,1,req('POST')),F(0,9,1,Buffer.from([5,65,66,0,0]))],
  connect:[F(1,4,1,Buffer.concat([lit(':method','CONNECT'),lit(':authority','a')]))], self:[F(1,0x25,1,Buffer.concat([Buffer.from([0,0,0,1,5]),req()]))], te:[F(1,5,1,req('GET',['te','gzip']))], host:[F(1,5,1,Buffer.concat([lit(':method','GET'),lit(':path','/'),lit(':scheme','http'),lit('host','h')]))], empty:[F(1,4,1,req('POST')),F(0,0,1),F(0,1,1)], never:[F(1,5,1,Buffer.concat([req(),Buffer.from([0x10]),S('sec'),S('ret')]))], ext:[F(0x42,0,0,Buffer.from('abc'))],
  emptypath:R(M,[':path',''],Sc,A), emptyauth:R(M,P,Sc,[':authority','']), emptyscheme:R(M,P,[':scheme',''],A), emptymethod:R([':method',''],P,Sc,A), emptyhost:R(M,P,Sc,['host','']), noauth:R(M,P,Sc), pathspace:R(M,[':path','/a b'],Sc,A), relpath:R(M,[':path','a'],Sc,A), relpathx:R(M,[':path','a'],[':scheme','foo'],A), badauth:R(M,P,Sc,[':authority','a/b']), badhost:R(M,P,Sc,A,['host','a/b']), dup:R(M,M,P,Sc,A), unk:R(M,P,Sc,A,[':foo','x']), proto:R(['b','c'],M,P,Sc,A), badthenpseudo:R(M,P,Sc,['foo','x\x01'],A), clbad:R(M,P,Sc,A,['content-length','x']), cldup:R(M,P,Sc,A,['content-length','0'],['content-length','0']), emptyname:R(M,P,Sc,A,['','x']), protocol:R([':method','CONNECT'],P,Sc,A,[':protocol','ws']), star:R([':method','OPTIONS'],[':path','*'],Sc,A), stargetx:R(M,[':path','*'],Sc,A), emptyval:R(M,P,Sc,A,['foo','']), te:R(M,P,Sc,A,['te','Trailers']),
  cltrail:[F(1,4,1,req('POST',['content-length','2'])),F(0,0,1,Buffer.from('ab')),F(1,5,1,lit('t','v'))], clendh:[F(1,5,1,req('POST',['content-length','3']))], many:[F(1,5,1,req('GET',...Array.from({length:130},(_, i)=>['x'+i,'y'])))], manycont:[F(1,1,1,req()),...Array.from({length:9},()=>F(9,0,1,Buffer.alloc(0)))], setmany:[F(4,0,0,Buffer.alloc(6*33))], setstream:[F(4,0,1)], goaway1:[F(7,0,1,Buffer.alloc(8))], wustr0:[F(1,4,1,req('POST')),F(8,0,1,Buffer.alloc(4))], wustrover:[F(1,4,1,req('POST')),F(8,0,1,Buffer.from([0x7f,255,255,255]))], rstthen:[F(1,4,1,req('POST')),F(3,0,1,Buffer.from([0,0,0,8])),F(0,0,1,Buffer.from('a')),F(1,5,3,req())], hafterrst:[F(1,4,1,req('POST')),F(3,0,1,Buffer.from([0,0,0,8])),F(1,5,1,req())], altsvc:[F(10,0,0,Buffer.from('0001'))],origin:[F(12,0,0,Buffer.from('0001'))], pinghalf:[F(1,5,1,req()),F(6,0,0,Buffer.from('12345678'))],
  // Headers count as soon as they are there, before the block is whole.
  cut:[F(1,0,1,req().subarray(0,9)),F(9,0,1,req().subarray(9,11)),F(9,4,1,req().subarray(11))], cutend:[F(1,0,1,req().subarray(0,9)),F(9,4,1)], cutwrong:[F(1,1,1,req('GET',['Foo','x']))], cutindex:[F(1,0,1,Buffer.from([0xff,0xff]))], cutlong:[F(1,0,1,Buffer.concat([req(),Buffer.from([0,1,97,0x7f,0x82,0xff,3])]))],
  resize:[F(1,0,1,Buffer.from([0x20])),F(9,0,1,Buffer.from([0x3f,0xe1,0x1f])),F(9,4,1,req())], resizebig:[F(1,0,1,Buffer.from([0x3f,0xe2,0x1f]))], resizelate:[F(1,4,1,Buffer.concat([req(),Buffer.from([0x20])]))],
  flags:[F(1,0xd7,1,req())], clspace:[F(1,5,1,req('GET',['content-length',' 3']))], tespace:[F(1,5,1,req('GET',['te',' trailers']))], upempty:[F(1,5,1,req('GET',['upgrade','']))], pseudoname:[F(1,5,1,req('GET',[':f oo','x']))], hostspace:[F(1,5,1,req('GET',['host','a b']))],
  prio2:[F(4,0,0,Buffer.from([0,9,0,0,0,2]))], prio1:[F(4,0,0,Buffer.from([0,9,0,0,0,1]))], prio0:[F(4,0,0,Buffer.from([0,9,0,0,0,0]))],
  rstover:[F(1,5,1,req()),F(3,0,1,Buffer.from([0,0,0,8])),F(8,0,1,Buffer.from([0,0,0,1]))],
};
const names = ['DATA', 'HEADERS', 'PRIORITY', 'RST', 'SETTINGS', 'PUSH', 'PING', 'GOAWAY', 'WU', 'CONT'];
let last = Date.now();
const results = [];

async function run(name, frames, pre = PRE, first = SET, options = {}) {
  const log = [];
  const note = (text) => { last = Date.now(); log.push(text); };
  const server = http2.createServer(options);
  server.on('session', (s) => {
    s.on('error', (e) => note('session error ' + e.code + ' ' + e.message));
    s.on('close', () => note('session close'));
    s.on('priority', (...a) => note('priority ' + a.join()));
    s.on('ping', (p) => note('ping ' + p));
    s.on('goaway', (...a) => note('goaway ' + a.join()));
    s.on('frameError', (...a) => note('frameError ' + a.join()));
  });
  server.on('sessionError', (e) => note('sessionError ' + e.code));
  server.on('stream', (st, h, flags) => {
    const sensitive = h[http2.sensitiveHeaders];
    note('stream ' + st.id + ' ' + flags + ' ' + JSON.stringify(h) + (sensitive.length ? ' sensitive ' + sensitive : ''));
    st.on('error', (e) => note('error ' + e.code + ' ' + e.message));
    st.on('close', () => note('close ' + st.rstCode));
    st.on('aborted', () => note('aborted'));
    st.on('trailers', (t, f) => note('trailers ' + JSON.stringify(t) + f));
    st.on('data', (d) => note('data ' + d));
    st.on('end', () => {
      note('end');
      if (!st.headersSent && !st.destroyed) {
        st.respond({ ':status': 200, 'x-a': 'b' }, { sendDate: false });
        st.end('hi');
      }
    });
  });
  await new Promise((resolve) => server.listen(0, resolve));
  const socket = net.connect(server.address().port);
  const result = { name, log, bytes: Buffer.alloc(0), socket, server };
  socket.on('data', (d) => { last = Date.now(); result.bytes = Buffer.concat([result.bytes, d]); });
  socket.on('error', () => {});
  socket.write(Buffer.concat([pre, first, ...frames]));
  results.push(result);
}

function frames(bytes) {
  const found = [];
  for (let i = 0; i + 9 <= bytes.length;) {
    const length = bytes.readUIntBE(i, 3), type = bytes[i + 3];
    const payload = bytes.subarray(i + 9, i + 9 + length);
    const shown = type === 7 ? payload.toString('hex', 0, 8) + ' ' + payload.toString('latin1', 8) : payload.toString('hex', 0, 60);
    found.push(names[type] + '/' + bytes[i + 4] + '/' + bytes.readUInt32BE(i + 5) + (length ? ':' + shown : ''));
    i += 9 + length;
  }
  return found.join(' | ');
}

(async () => {
  for (const name in cases) await run(name, cases[name]);
  await run('nosettings', [], PRE, F(6, 0, 0, Buffer.from('12345678')));
  const small = { settings: { initialWindowSize: 18 } };
  const data = [F(4, 1, 0), F(1, 4, 1, req('POST')), F(0, 0, 1, Buffer.alloc(18, 'a'))];
  await run('window', [...data, F(0, 1, 1, Buffer.alloc(18, 'b'))], PRE, SET, small);
  await run('windowover', [...data, F(0, 1, 1, Buffer.alloc(19, 'b'))], PRE, SET, small);
  await run('badmagic', [], Buffer.from('GET / HTTP/1.1\r\n\r\n'), SET);
  // Every case is over once nothing happened anywhere for a while.
  const timer = setInterval(() => {
    if (Date.now() - last < 400) return;
    clearInterval(timer);
    for (const { name, log, bytes, socket, server } of results) {
      console.log('## ' + name + '\n  ' + log.join('\n  ') + '\n  > ' + frames(bytes));
      socket.destroy();
      server.close();
    }
  }, 50);
})();
