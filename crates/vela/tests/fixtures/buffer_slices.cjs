'use strict';
// The slices of a Buffer, with arguments that are plain and ones to be converted or refused.
const told = (name, run) => {
  try {
    console.log(name, JSON.stringify(run()));
  } catch (error) {
    console.log(name, error.name, error.code, error.message);
  }
};
const text = Buffer.from('h\xe9llo w\xf6rld, plain');
const names = ['asciiSlice', 'latin1Slice', 'utf8Slice', 'ucs2Slice', 'hexSlice', 'base64Slice', 'base64urlSlice'];
const ranges = [[], [0], [1, 4], [2, 3], [4, 2], ['1', '5'], [1.9, 5.9], [undefined, 4], [3, undefined], [{ valueOf: () => 2 }], [-1, 3], [0, 99], [99], [99, 99], [99, 100], [99, 3], [20, 20], [20, 21], [99, -1], [NaN, NaN], [null, 3]];
for (const name of names) {
  const slice = text[name];
  for (const range of ranges) told(`${name}(${range.map((at) => typeof at === 'object' ? 'object' : String(at))})`, () => text[name](...range));
  told(`${name} of a Uint16Array`, () => slice.call(new Uint16Array([0x6968, 0x2121])));
  told(`${name} of a DataView`, () => slice.call(new DataView(new ArrayBuffer(4), 1, 2)));
  told(`${name} of none`, () => slice.call({}));
  told(`${name} of nothing`, () => slice.call(new Uint8Array(0), 0, 0));
}
told('bigint', () => text.utf8Slice(1n));
told('symbol', () => text.utf8Slice(Symbol.iterator));
for (const encoding of ['utf8', 'latin1', 'ascii', 'hex', 'base64', 'base64url', 'ucs2', 'nope']) {
  told(encoding, () => text.toString(encoding, 1, 9));
}
