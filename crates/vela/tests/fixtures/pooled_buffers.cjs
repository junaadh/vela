'use strict';
// Nothing may hand out more of a buffer than the value asked for, or keep a view
// of the caller's memory where Node keeps a copy.
const lines = [];
const say = (label, value) => lines.push(label + ' ' + value);
const hex = (b) => Buffer.from(b).toString('hex');
const subtle = globalThis.crypto.subtle;
(async () => {
  const bodies = {
    string: 'abc',
    params: new URLSearchParams('a=1'),
    buffer: Buffer.from('abc'),
    view: new Uint8Array([1, 2, 3, 4]).subarray(1, 3),
  };
  for (const [name, body] of Object.entries(bodies)) {
    say('response ' + name + ' arrayBuffer', (await new Response(body).arrayBuffer()).byteLength);
    const bytes = await new Response(body).bytes();
    say('response ' + name + ' bytes', bytes.byteLength + '/' + bytes.buffer.byteLength);
    say('request ' + name + ' arrayBuffer',
      (await new Request('http://a/', { method: 'POST', body }).arrayBuffer()).byteLength);
  }
  const algorithms = [
    ['AES-CBC', ['encrypt']],
    [{ name: 'HMAC', hash: 'SHA-256' }, ['sign']],
  ];
  for (const [algorithm, usages] of algorithms) {
    const name = algorithm.name || algorithm;
    for (const [shape, make] of [['ArrayBuffer', (u) => u.buffer], ['view', (u) => u]]) {
      const input = new Uint8Array(16).fill(1);
      const given = make(input);
      const key = await subtle.importKey('raw', given, algorithm, true, usages);
      input.fill(2);
      const first = await subtle.exportKey('raw', key);
      say(name + ' ' + shape + ' import is a copy', hex(first));
      say(name + ' ' + shape + ' export is not the input', first !== given);
      new Uint8Array(first).fill(3);
      say(name + ' ' + shape + ' export is a copy', hex(await subtle.exportKey('raw', key)));
    }
  }
  const pair = await subtle.generateKey({ name: 'ECDSA', namedCurve: 'P-256' }, true, ['sign', 'verify']);
  for (const [format, key] of [['spki', pair.publicKey], ['pkcs8', pair.privateKey], ['raw', pair.publicKey]]) {
    const first = await subtle.exportKey(format, key);
    const before = hex(first);
    new Uint8Array(first).fill(0);
    say('ecdsa ' + format + ' export is a copy', hex(await subtle.exportKey(format, key)) === before);
  }
  console.log(lines.join('\n'));
})();
