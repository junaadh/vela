const lines = [];
const show = (f) => { try { lines.push(JSON.stringify(f())); } catch (e) { lines.push(e.name); } };
for (const s of ['AAAA!', 'AAAAB', 'AAAAAA', 'AAAAAAA!', 'AAAAAAAA!', 'AAAA=', 'AAAA  ', 'AAAAAB==', 'AAAAAAAAAAAA!']) {
  for (const lastChunkHandling of ['loose', 'strict', 'stop-before-partial']) {
    for (const size of [1, 3, 6]) {
      const out = new Uint8Array(size);
      show(() => [s, lastChunkHandling, size, out.setFromBase64(s, { lastChunkHandling }), out.join()]);
    }
    show(() => Uint8Array.fromBase64(s, { lastChunkHandling }).join());
  }
}
for (const h of ['', '0', 'fF', '00zz', 'abcdef']) {
  show(() => [h, Uint8Array.fromHex(h).join()]);
  const out = new Uint8Array(2);
  show(() => [out.setFromHex(h), out.join()]);
}
show(() => [new Uint8Array([251, 255]).toBase64({ alphabet: 'base64url', omitPadding: true }), new Uint8Array([251, 255]).toBase64()]);
show(() => Uint8Array.prototype.toHex.call(new Int8Array(1)));
show(() => Uint8Array.fromBase64(5));
show(() => Uint8Array.fromBase64('AA', { alphabet: 'x' }));
module.exports = lines.join("\n");
