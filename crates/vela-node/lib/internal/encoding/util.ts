// Ported from Node.js v26.12.1, lib/internal/encoding/util.js
// (MIT: see crates/vela-node/LICENSE).

const { Uint8Array } = primordials;

function unfinishedBytesUtf8(data: Uint8Array, len: number): number {
  let pos = 0;
  while (pos < 2 && pos < len && (data[len - pos - 1] & 0xc0) === 0x80) pos++;
  if (pos === len) return 0;
  const lead = data[len - pos - 1];
  if (lead < 0xc2 || lead > 0xf4) return 0;
  if (pos === 0) return 1;
  if (lead < 0xe0 || (lead < 0xf0 && pos >= 2)) return 0;
  const lower = lead === 0xf0 ? 0x90 : lead === 0xe0 ? 0xa0 : 0x80;
  const upper = lead === 0xf4 ? 0x8f : lead === 0xed ? 0x9f : 0xbf;
  const next = data[len - pos];
  return next >= lower && next <= upper ? pos + 1 : 0;
}

function mergePrefixUtf8(data: Uint8Array, chunk: Uint8Array): Uint8Array {
  if (data.length === 0) return chunk;
  if (data.length < 3) {
    const res = new Uint8Array(data.length + chunk.length);
    res.set(chunk);
    res.set(data, chunk.length);
    return res;
  }

  const temp = new Uint8Array(chunk.length + 3);
  temp.set(chunk);
  temp.set(data.subarray(0, 3), chunk.length);

  for (let i = 1; i <= 3; i++) {
    const unfinished = unfinishedBytesUtf8(temp, chunk.length + i);
    if (unfinished <= i) {
      const add = i - unfinished;
      return add > 0 ? temp.subarray(0, chunk.length + add) : chunk;
    }
  }

  return temp;
}

export { unfinishedBytesUtf8, mergePrefixUtf8 };
