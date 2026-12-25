'use strict';
const show = (...values) => console.log(...values.map((value) => (ArrayBuffer.isView(value) ? value.constructor.name + ' ' + Array.from(value).join() : value)));
const count = (n) => Uint8Array.from({ length: n }, (_, i) => i);

// Within one buffer, either way.
show(count(8).copyWithin(2, 0), count(8).copyWithin(0, 3), count(8).copyWithin(-3, -5, -1), count(8).copyWithin(4, 4));
{
  const all = count(8);
  all.set(all.subarray(0, 5), 2);
  show(all);
  all.set(all.subarray(3), 0);
  show(all);
  // Of another kind, which is read whole before it is written.
  new Uint16Array(all.buffer).set(all.subarray(0, 4));
  show(all);
}
{
  const from = new BigInt64Array([-1n, 2n]), to = new BigUint64Array(3);
  to.set(from, 1);
  show(to);
  const shared = new Uint8Array(new SharedArrayBuffer(6));
  shared.set(count(4), 1);
  show(shared, shared.slice(1, 4), shared.copyWithin(0, 2), count(3).slice(3), count(4).slice(1, 3));
  try { new Uint8Array(2).set(count(3)); } catch (error) { show(String(error)); }
}

// subarray
{
  const all = Uint16Array.from([1, 2, 3, 4, 5]);
  show(all.subarray(1), all.subarray(-2), all.subarray(1, -1), all.subarray(4, 2), all.subarray('1', 2.9), all.subarray(null, undefined), all.subarray(9));
  const part = all.subarray(1, 4).subarray(1);
  part[0] = 9;
  show(all, part.byteOffset, part.length, part.buffer === all.buffer);
  show(Object.prototype.toString.call(Buffer.from('abc').subarray(1)), Buffer.from('abc').subarray(1).toString());
  let calls = 0;
  show(all.subarray({ valueOf() { calls++; return 1; } }, { valueOf() { calls++; return 2; } }), calls);
}
{
  // A view that follows its buffer gives one that does, unless its end is given.
  const buffer = new ArrayBuffer(8, { maxByteLength: 16 });
  const all = new Uint8Array(buffer);
  const [open, given, closed] = [all.subarray(2), all.subarray(2, undefined), all.subarray(2, 8)];
  buffer.resize(16);
  show(open.length, given.length, closed.length);
  buffer.resize(4);
  show(open.length, given.length, closed.length);
  try { closed.subarray(1); } catch (error) { show(error.name); }
}
{
  class Mine extends Uint8Array {}
  class Other extends Uint8Array {
    static get [Symbol.species]() {
      return function (...args) { show('species', args.length, args[1], args[2]); return new Uint8Array(...args); };
    }
  }
  show(new Mine(3).subarray(1), new Other(3).subarray(1));
  new Other(new ArrayBuffer(4, { maxByteLength: 8 })).subarray(1);
  const own = count(3);
  own.constructor = Mine;
  show(own.subarray(1));
  const gone = count(3);
  structuredClone(gone.buffer, { transfer: [gone.buffer] });
  for (const receiver of [gone, new DataView(new ArrayBuffer(1)), {}]) {
    try { Uint8Array.prototype.subarray.call(receiver, 0); } catch (error) { show(error.name); }
  }
}
