// The bytes `v8.serialize` makes, what reading them gives, and what is refused: V8's format.
const v8 = require('node:v8');
const { inspect } = require('node:util');
const attempt = (f) => { try { return f(); } catch (error) { return error.name + (error.code ? ' ' + error.code : '') + ': ' + error.message; } };
const hex = (bytes) => (typeof bytes === 'string' ? bytes : Buffer.from(bytes).toString('hex'));
const plain = (value, Kind = v8.Serializer) => { const to = new Kind(); to.writeHeader(); to.writeValue(value); return to.releaseBuffer(); };
const show = (name, value) => {
  const bytes = attempt(() => v8.serialize(value));
  console.log(name, hex(bytes));
  if (typeof bytes !== 'string') console.log('  ', inspect(attempt(() => v8.deserialize(bytes)), { depth: 6, breakLength: 200, compact: 9 }));
};
const refusedHost = (object) => attempt(() => v8.serialize(object)).toString().split(':').slice(0, 2).join(':');
const wide = 'wide ' + String.fromCharCode(0x4e00, 0xd800);
for (const [name, value] of Object.entries({
  undefined: undefined, null: null, true: true, false: false, zero: 0, one: 1, minus: -1, big: 1073741823, bigger: 1073741824,
  most: 2147483647, past: 2147483648, least: -2147483648, minus0: -0, half: 0.5, nan: NaN, inf: -Infinity, precise: 0.1,
  empty: '', text: 'text', latin: 'caf' + String.fromCharCode(233), wide, odd: 'a' + String.fromCharCode(0x4e00), long: 'x'.repeat(200),
  bigint0: 0n, bigint: 12345678901234567890n, bigintminus: -1n, bigint64: 1n << 64n, bigint65: -(1n << 70n) + 3n,
  boxed: [Object(true), Object(false), Object(5), Object(-0), Object('str'), Object(7n)],
  date: new Date(1234567890123), nodate: new Date(NaN), regexp: /a+[/]\w/giu, regexps: [/(?:)/, /x/dgimsvy], wideregexp: new RegExp(wide.slice(0, 6)),
  object: { a: 1, b: 'two', c: { d: [] } }, keys: { b: 1, 10: 2, a: 3, 2: 4, '-1': 5, '01': 6, 4294967295: 7, 4294967294: 8 }, none: Object.create(null),
  widekey: { [wide]: 1, [String.fromCharCode(233)]: 2 }, symbols: { [Symbol('s')]: 1, a: 2 }, hidden: Object.defineProperty({ a: 1 }, 'b', { value: 2 }),
  array: [1, 'two', [3]], doubles: [1.5, 2, 3], undefineds: [undefined, null], holes: [1, , 3], onlyholes: new Array(3), sparse: Object.assign([], { 5000: 1 }),
  extra: Object.assign([1, 2], { name: 'x', 7.5: 'y' }), emptyarray: [], length: Object.assign(new Array(100000), { 3: 'x' }),
  map: new Map([[1, 'a'], ['b', { c: 1 }], [NaN, new Map()]]), set: new Set([1, 'b', new Set([2])]), mapextra: Object.assign(new Map([[1, 2]]), { more: 1 }),
  buffer: Buffer.from('buffer'), uint8: new Uint8Array([1, 2, 3]), int16: new Int16Array([1, -2]), float64: new Float64Array([1.5]), big64: new BigInt64Array([-1n]),
  dataview: new DataView(new ArrayBuffer(4), 1, 2), arraybuffer: new Uint8Array([9, 8, 7]).buffer, resizable: new ArrayBuffer(2, { maxByteLength: 8 }),
  class: new (class Named { constructor() { this.x = 1; } #y = 2; })(), getter: { get a() { return 'got'; }, b: 1 }, arguments: (function () { return arguments; })(1, 2),
  extended: new (class More extends Array {})(3), date2: Object.assign(new Date(0), { extra: 1 }),
})) show(name, value);
const shared = { s: 1 }, cycle = { name: 'cycle', shared, again: shared, list: [shared] };
cycle.self = cycle; cycle.map = new Map([[cycle, shared]]); cycle.set = new Set([cycle]); cycle.date = new Date(5); cycle.dates = [cycle.date, cycle.map];
show('cycle', cycle);

// errors
const failed = (error, stack = 'stack') => { if (stack !== undefined) error.stack = stack; return error; };
show('error', failed(new Error('message')));
for (const Kind of [EvalError, RangeError, ReferenceError, SyntaxError, TypeError, URIError]) show(Kind.name, failed(new Kind('m')));
show('errorcause', failed(new Error('m', { cause: { why: failed(new TypeError('inner')) } })));
show('errornomessage', failed(new Error()));
show('errornamed', failed(Object.assign(new Error('m'), { name: 'RangeError', code: 'E_CODE' })));
show('errorodd', failed(Object.assign(new Error('m'), { name: 'Odd' })));
show('errornostack', (() => { const error = new Error('m'); delete error.stack; return error; })());
show('errorclass', failed(new (class Mine extends TypeError {})('m')));
show('errormessage', failed(Object.assign(new Error('m'), { message: 5 }), 7));
show('aggregate', failed(new AggregateError([1], 'm')));

// what the values do meanwhile
show('adds', { get a() { this.z = 1; return 1; }, b: 2 });
show('deletes', { get a() { delete this.b; return 1; }, b: 2, c: 3 });
show('shrinks', (() => { const list = [1, 2, 3, 4]; Object.defineProperty(list, 1, { enumerable: true, configurable: true, get() { list.length = 3; return 'x'; } }); return list; })());
show('grows', (() => { const list = [{ get a() { list.push(9); return 1; } }, 2]; return list; })());
show('changes', (() => { const list = [{ get a() { list[1] = 'new'; return 1; } }, 'old', 3]; return list; })());
show('mapgrows', (() => { const map = new Map(); map.set(1, { get a() { map.set('later', 1); map.delete(2); return 1; } }); map.set(2, 2); return map; })());
show('throws', { get a() { throw new RangeError('mine'); } });

// refused
for (const [name, value] of Object.entries({
  function: function named() {}, arrow: () => 1, symbol: Symbol('s'), boxedsymbol: Object(Symbol('s')), proxy: new Proxy({}, {}), proxyarray: new Proxy([], {}), weakmap: new WeakMap(),
  weakset: new WeakSet(), weakref: new WeakRef({}), promise: Promise.resolve(1), generator: (function* () {})(), nested: { a: [() => 1] },
  shared: new SharedArrayBuffer(4), sharedview: new Uint8Array(new SharedArrayBuffer(4)), mapiterator: new Map().entries(), class: class A {}, global: globalThis,
})) show('no ' + name, value);

const { port1 } = new MessageChannel();
console.log(refusedHost(port1), refusedHost(require('node:crypto').createSecretKey(Buffer.from('a'))), refusedHost([port1]));
port1.close();
show('filled', new Array(3).fill(1));
show('partly', new Array(3).fill(1, 1));
show('late date', attempt(() => v8.deserialize(Buffer.from('ff0f440000dc0000e03f43', 'hex'))));
show('short bigint', attempt(() => v8.deserialize(Buffer.from('ff0f5a0349', 'hex'))));

// the parts
for (const [name, value] of Object.entries({
  uint8: new Uint8Array([1, 2, 3]), part: new Uint16Array(new ArrayBuffer(8), 2, 2), dataview: new DataView(new ArrayBuffer(4), 1, 2), buffer: new Uint8Array([1, 2]).buffer,
  twice: (() => { const buffer = new ArrayBuffer(4); return [new Uint8Array(buffer), new Int8Array(buffer, 1), buffer]; })(), resizable: new ArrayBuffer(2, { maxByteLength: 8 }),
  tracks: new Uint8Array(new ArrayBuffer(2, { maxByteLength: 8 })), kinds: [new Float32Array(1), new Float16Array(1), new Uint8ClampedArray(1), new BigUint64Array(1), new Uint32Array(1), new Int32Array(1), new Float64Array(1), new BigInt64Array(1)],
  shared: new SharedArrayBuffer(2),
})) {
  const bytes = attempt(() => plain(value));
  console.log('plain', name, hex(bytes));
  if (typeof bytes !== 'string') console.log('  ', inspect(attempt(() => { const from = new v8.Deserializer(bytes); from.readHeader(); return from.readValue(); }), { depth: 4, breakLength: 200, compact: 9 }));
}
{
  const to = new v8.Serializer();
  to.writeUint32(0); to.writeUint32(127); to.writeUint32(128); to.writeUint32(4294967295); to.writeUint32(-1); to.writeUint32('5');
  to.writeUint64(1, 2); to.writeUint64(4294967295, 4294967295); to.writeDouble(-0.25); to.writeDouble('7'); to.writeRawBytes(Buffer.from('raw')); to.writeRawBytes(new DataView(new ArrayBuffer(3), 1, 2));
  const bytes = to.releaseBuffer();
  console.log(hex(bytes), Buffer.isBuffer(bytes), hex(to.releaseBuffer()));
  const from = new v8.Deserializer(bytes);
  console.log(from.readUint32(), from.readUint32(), from.readUint32(), from.readUint32(), from.readUint32(), from.readUint32(), from.readUint64(), from.readUint64(), from.readDouble(), from.readDouble());
  console.log(from.readRawBytes(3).toString(), from._readRawBytes(2), from.buffer === bytes, from.getWireFormatVersion());
  for (const read of ['readUint32', 'readUint64', 'readDouble', '_readRawBytes', 'readRawBytes', 'readValue', 'readHeader']) console.log(read, attempt(() => from[read](1)));
}
{
  const to = new v8.Serializer(), moved = new Uint8Array([1, 2, 3]).buffer;
  console.log(to.transferArrayBuffer(7, moved), attempt(() => to.transferArrayBuffer(1, {})), to.writeHeader(), to.writeValue([moved, moved]));
  const bytes = to.releaseBuffer();
  console.log(hex(bytes));
  const from = new v8.Deserializer(bytes);
  console.log(from.transferArrayBuffer(7, moved), attempt(() => from.transferArrayBuffer(1, {})), from.readHeader(), from.readValue().every((got) => got === moved), from.getWireFormatVersion());
  const without = new v8.Deserializer(bytes);
  without.readHeader();
  console.log(attempt(() => without.readValue()));
}
{
  class Mine extends v8.Serializer { _writeHostObject(object) { this.writeUint32(3); this.writeValue(object.length); } _getSharedArrayBufferId(buffer) { return buffer.byteLength + 200; } _getDataCloneError(message) { return new RangeError('mine ' + message); } }
  const to = new Mine();
  to._setTreatArrayBufferViewsAsHostObjects(true);
  to.writeHeader();
  console.log(to.writeValue({ view: new Uint8Array(4) }), attempt(() => to.writeValue(() => 1)));
  const bytes = to.releaseBuffer();
  console.log(hex(bytes));
  to.writeHeader();
  to.writeValue(new SharedArrayBuffer(4));
  console.log(hex(to.releaseBuffer()));
  const from = new (class extends v8.Deserializer { _readHostObject() { return { three: this.readUint32(), length: this.readValue() }; } })(bytes);
  from.readHeader();
  console.log(from.readValue().view);
  const bad = new (class extends v8.Deserializer { _readHostObject() { return 5; } })(bytes);
  bad.readHeader();
  console.log(attempt(() => bad.readValue()));
}
console.log(attempt(() => plain(new Uint8Array(1).constructor)), attempt(() => { const to = new v8.Serializer(); to._setTreatArrayBufferViewsAsHostObjects(true); return to.writeValue(new Uint8Array(1)); }));

// read: older versions, and what is wrong
for (const text of [
  '', 'ff', 'ff0f', 'ff10', 'ff10' + '30', 'ff0e30', 'ff0f30', 'ff0030', '30', 'ff0d6f2203666f6f5e007b01', 'ff0f5f', 'ff0f54', 'ff0f46', 'ff0f4902', 'ff0f4903', 'ff0f55ffffffff0f', 'ff0f4e000000000000f03f', 'ff0f4e00',
  'ff0f2203616263', 'ff0f22046162', 'ff0f630400610062', 'ff0f630361006200', 'ff0f5303616263', 'ff0f5303ff6263', 'ff0f006302' + '004e', 'ff0f0000004902', 'ff0f5e00', 'ff0f7a', 'ff0f6f', 'ff0f6f7b01', 'ff0f6f22016149027b05', 'ff0f6f6f7b0049027b01',
  'ff0f4103490249044906240003', 'ff0f41024902490424000 3'.replace(' ', ''), 'ff0f61054902220161400205', 'ff0f61' + '03' + '40' + '00' + '03', 'ff0f3b490249043a02', 'ff0f3b49023a01', 'ff0f274902' + '2c01', 'ff0f2749022c02', 'ff0f44000000000000f03f', 'ff0f79', 'ff0f78', 'ff0f6e0000000000000040', 'ff0f7322016 1'.replace(' ', ''),
  'ff0f5a00', 'ff0f5a100100000000000000', 'ff0f5a110100000000000000', 'ff0f5a0801', 'ff0f5a100000000000000000', 'ff0f7a100100000000000000', 'ff0f5222016105', 'ff0f522201 61ff0f'.replace(' ', ''), 'ff0f5222012800', 'ff0f4203010203', 'ff0f42050102', 'ff0f420401020304564200 0400'.replace(' ', ''), 'ff0f4204010203045642010300', 'ff0f420401020304567702 0200'.replace(' ', ''), 'ff0f4204010203045642020400',
  'ff0f7404', 'ff0f7504', 'ff0f5c', 'ff0f5c0a0201 02'.replace(' ', ''), 'ff0f5c0e020102', 'ff0f726d220161732201622e', 'ff0f7252 2e'.replace(' ', ''), 'ff0f722e', 'ff0f72', 'ff0f3f0030', 'ff0f0030', 'ff0f000030', 'ff0f726d220161732201626349022e', 'ff0f726d220161634902732201622e', 'ff0f72732201626d2201612e', 'ff0f726349022e',
]) {
  const bytes = Buffer.from(text, 'hex');
  console.log(text.padEnd(12), inspect(attempt(() => v8.deserialize(bytes)), { depth: 4, breakLength: 200, compact: 9 }));
}
for (const Kind of [v8.Serializer, v8.Deserializer, v8.DefaultSerializer, v8.DefaultDeserializer]) console.log(Kind.name, Kind.length, Object.getOwnPropertyNames(Kind.prototype).join(), Object.keys(Kind.prototype).length, Object.getOwnPropertyNames(Kind).join(), Object.getPrototypeOf(Kind).name);
console.log(attempt(() => v8.Serializer()), attempt(() => v8.Deserializer()), attempt(() => new v8.Deserializer('x')), attempt(() => v8.deserialize({})), attempt(() => new v8.Serializer().writeRawBytes('x')), attempt(() => v8.serialize()), Object.keys(new v8.Deserializer(Buffer.alloc(1))), Object.keys(new v8.DefaultSerializer()));
