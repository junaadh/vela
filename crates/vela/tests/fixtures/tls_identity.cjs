const tls = require('tls');

const show = (label, f) => {
  try {
    console.log(label, String(f()));
  } catch (error) {
    console.log(label, error.name, error.code, error.message);
  }
};

const check = (host, cert) => {
  const error = tls.checkServerIdentity(host, cert);
  return error && [error.code, error.reason, error.host, error.cert === cert, error.message].join(' | ');
};
show('cn', () => check('a.com', { subject: { CN: 'b.com' } }));
show('cn list', () => check('b.com', { subject: { CN: ['a.com', 'b.com'] } }));
show('no names', () => check('a.com', {}));
show('wildcard', () => check('x.a.com', { subjectaltname: 'DNS:*.a.com' }));
show('partial wildcard', () => check('xy.a.com', { subjectaltname: 'DNS:x*.a.com' }));
show('tld wildcard', () => check('a.com', { subjectaltname: 'DNS:*.com' }));
show('fqdn', () => check('A.com.', { subjectaltname: 'DNS:a.com' }));
// A JSON escape for a comma inside a quoted name.
const comma = String.fromCharCode(92) + 'u002c';
show('quoted', () => check('a.com', { subjectaltname: 'DNS:"b.com' + comma + ' a.com", DNS:c.com' }));
show('bad quote', () => check('a.com', { subjectaltname: 'DNS:"a.com' }));
show('ipv4', () => check('8.8.8.8', { subjectaltname: 'IP Address:8.8.4.4' }));
show('ipv6 spellings', () => check('::1', { subjectaltname: 'IP Address:0:0:0:0:0:0:0:1' }));
show('ipv6 other', () => check('2001:DB8::2', { subjectaltname: 'IP Address:2001:db8:0:0:0:0:0:1' }));
show('ip as number', () => check('127.1', { subjectaltname: 'IP Address:127.0.0.1' }));

const wire = (protocols) => {
  const out = {};
  tls.convertALPNProtocols(protocols, out);
  return out.ALPNProtocols?.toString('hex');
};
show('alpn', () => wire(['h2', 'http/1.1']));
show('alpn empty name', () => wire(['']));
show('alpn long name', () => wire(['a'.repeat(256)]));
show('alpn buffer', () => wire(Buffer.from([2, 104, 50])));
show('alpn truncated', () => wire(Buffer.from([3, 104, 50])));
show('alpn zero', () => wire(new Uint8Array([0])));
show('alpn view', () => wire(new DataView(new Uint8Array([1, 97]).buffer)));
show('alpn other', () => wire('h2'));
