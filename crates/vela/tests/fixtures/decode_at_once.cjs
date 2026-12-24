// TextDecoder.decode of all the bytes, with and without options, streams between.
const show = (f) => { try { return JSON.stringify(f()); } catch (e) { return e.name + ' ' + e.code + ' ' + e.message; } };
const bom = [0xef, 0xbb, 0xbf], euro = [0xe2, 0x82, 0xac], bad = [0x61, 0xff, 0xe2, 0x82];
for (const options of [undefined, { fatal: true }, { ignoreBOM: true }]) {
  const d = new TextDecoder('utf-8', options);
  for (const bytes of [[], [104, 105], bom, [...bom, 104], [...bom, ...bom, 104], euro, bad, bom.slice(0, 2)]) {
    const u = new Uint8Array(bytes);
    console.log(show(() => d.decode(u)), show(() => d.decode(u.buffer)), show(() => d.decode(Buffer.from(bytes))), show(() => d.decode(new DataView(u.buffer))),
      show(() => d.decode(u, {})), show(() => d.decode(u, null)), show(() => d.decode(u, undefined)));
  }
  console.log(show(() => d.decode(new Uint8Array(euro.slice(0, 2)), { stream: true })), show(() => d.decode(new Uint8Array([0xac]))), show(() => d.decode(new Uint8Array(bom))));
  console.log(show(() => d.decode(new Uint8Array([...bom, 65]), { stream: true })), show(() => d.decode(new Uint8Array([...bom, 66]))), show(() => d.decode(new Uint8Array([...bom, 67]))));
  for (const wrong of [undefined, null, 1, 'text', {}, new Uint16Array([0x4141])]) console.log(show(() => d.decode(wrong)));
}
for (const name of ['utf-8', 'latin1', 'utf-16le', 'utf-16be']) for (const options of [undefined, { fatal: true }]) for (const how of [undefined, { stream: true }])
  console.log(name, show(() => new TextDecoder(name, options).decode(null, how)), show(() => new TextDecoder(name, options).decode({}, how)));
const gone = new Uint8Array([65, 66]); structuredClone(gone.buffer, { transfer: [gone.buffer] });
console.log(show(() => new TextDecoder().decode(gone)), show(() => TextDecoder.prototype.decode.call({}, gone)));
console.log(show(() => new TextDecoder('latin1').decode(new Uint8Array([0x80, 0xe9]))), show(() => new TextDecoder('utf-16le').decode(new Uint8Array([65, 0]))));
