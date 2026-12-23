// The web classes have the properties Node's have.
const out = [];
const shown = (key) => typeof key === 'string' ? key
  : /^Symbol\((Symbol\.|nodejs\.util\.inspect\.custom)/.test(String(key)) ? String(key) : undefined;
function describe(label, target, skip = []) {
  const rows = [];
  for (const key of Reflect.ownKeys(target)) {
    const name = shown(key);
    if (name === undefined || skip.includes(name)) continue;
    const d = Object.getOwnPropertyDescriptor(target, key);
    let row = name + ' ' + (d.get || d.set
      ? (d.get ? 'get' : '') + (d.set ? 'set' : '') + ' ' + +d.enumerable + +d.configurable
      : typeof d.value + ' ' + +d.writable + +d.enumerable + +d.configurable);
    const f = d.value;
    if (typeof f === 'function') {
      row += ' ' + f.length + ' ' + f.name + (Object.hasOwn(f, 'prototype') ? ' +prototype' : '');
    }
    rows.push(row);
  }
  out.push(label + ': ' + rows.sort().join(', '));
}
const classes = [
  'ReadableStream', 'ReadableStreamDefaultReader', 'ReadableStreamBYOBReader', 'ReadableStreamBYOBRequest',
  'ReadableByteStreamController', 'ReadableStreamDefaultController', 'WritableStream',
  'WritableStreamDefaultWriter', 'WritableStreamDefaultController', 'TransformStream',
  'TransformStreamDefaultController', 'FormData', 'Headers', 'Request', 'Response', 'Blob', 'File',
  'MessagePort', 'MessageChannel', 'BroadcastChannel', 'DOMException', 'Performance', 'PerformanceEntry',
  'PerformanceMark', 'PerformanceMeasure', 'PerformanceResourceTiming', 'PerformanceObserver',
  'PerformanceObserverEntryList', 'Crypto', 'SubtleCrypto', 'CryptoKey',
];
// Not made yet.
const missing = {
  SubtleCrypto: ['supports', 'wrapKey', 'unwrapKey', 'getPublicKey', 'encapsulateBits', 'encapsulateKey',
    'decapsulateBits', 'decapsulateKey'],
};
for (const name of classes) {
  const C = globalThis[name];
  // (Node's MessagePort is a function, whose `prototype` can be written; ours is a class.)
  describe(name, C, name === 'MessagePort' ? ['prototype'] : missing[name]);
  describe(name + '.prototype', C.prototype, missing[name]);
}
const uint8 = ['fromBase64', 'fromHex', 'toBase64', 'toHex', 'setFromBase64', 'setFromHex'];
for (const name of uint8) {
  const f = Uint8Array[name] ?? Uint8Array.prototype[name];
  out.push(name + ' ' + f.length + ' ' + f.name + ' ' + Object.hasOwn(f, 'prototype'));
}

const thrown = (f) => {
  try {
    return JSON.stringify(f());
  } catch (e) {
    return e.name + (e.code === undefined ? '' : ' ' + e.code);
  }
};
for (const name of ['MessagePort', 'CryptoKey', 'SubtleCrypto', 'Crypto']) {
  out.push('new ' + name + ' ' + thrown(() => new globalThis[name]()));
}
out.push(thrown(() => [
  Object.keys(new Headers()), Object.keys(new FormData()), Object.keys(new Blob()),
  Object.keys(new File([], 'a')), Object.keys(new Request('http://a/')), Object.keys(new Response()),
  Object.keys(new ReadableStream()), Object.keys(new WritableStream()), Object.keys(new TransformStream()),
  Object.keys(new ReadableStream().getReader()), Object.keys(new WritableStream().getWriter()),
]));

// The order of String.prototype's keys, and Annex B's two names.
// (`length` is first in Node; ours comes after the methods.)
out.push(Reflect.ownKeys(String.prototype).map(String).filter((key) => key !== 'length').join(' '));
out.push([String.prototype.trimLeft === String.prototype.trimStart, String.prototype.trimRight === String.prototype.trimEnd,
  '[' + ' a '.trimLeft() + '][' + ' a '.trimRight() + ']', ' a,b '.split(','), 'aa'.replaceAll('a', 'b')].join(' '));

out.push(thrown(() => {
  const bytes = Uint8Array.fromBase64('SGVsbG8=');
  const full = new Uint8Array(3);
  return [
    bytes.join(), bytes.toHex(), bytes.toBase64({ alphabet: 'base64url', omitPadding: true }),
    Uint8Array.fromHex('00ff7F').join(), full.setFromBase64('AAAAAAAA!'), full.setFromHex('0102'), full.join(),
    Buffer.from('hi').toBase64(),
  ];
}));
for (const bad of ['AAAA!', 'A', 'AAAA=']) {
  out.push(thrown(() => Uint8Array.fromBase64(bad)));
}
out.push(thrown(() => Uint8Array.fromBase64('AB==', { lastChunkHandling: 'strict' })));

module.exports = out.join('\n');
