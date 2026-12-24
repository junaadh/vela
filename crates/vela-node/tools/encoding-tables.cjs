// Writes the tables of src/encoding.rs, read off Node's own TextDecoder (ICU, and
// lib/internal/encoding/single-byte.js for the single-byte ones). Run with the Node whose
// behaviour Vela follows:
//
//     /opt/homebrew/bin/node crates/vela-node/tools/encoding-tables.cjs
//
// Every number is a little-endian u16 unless said otherwise. It stops if Node does not do
// what the decoder assumes, so a new ICU that differs is seen here.
'use strict';

const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');

const out = path.join(__dirname, '../src/encoding');
/** No code unit: an error, and in a pair table one that takes both bytes. */
const INVALID = 0xd800;
/** An error that takes the lead byte only, so the other is read again. */
const INVALID_LEAD = 0xd801;

function decoder(name) {
  const loose = new TextDecoder(name, { ignoreBOM: true });
  const fatal = new TextDecoder(name, { ignoreBOM: true, fatal: true });
  return (bytes) => {
    const input = Uint8Array.from(bytes);
    const text = loose.decode(input);
    let failed = false;
    try {
      fatal.decode(input);
    } catch {
      failed = true;
    }
    return { text, failed };
  };
}

function save(name, buffer) {
  fs.mkdirSync(out, { recursive: true });
  fs.writeFileSync(path.join(out, name), buffer);
  console.log(name, buffer.length);
}

function units(values) {
  const buffer = Buffer.alloc(values.length * 2);
  values.forEach((value, i) => buffer.writeUInt16LE(value, i * 2));
  return buffer;
}

/** The code unit `bytes` decode to, or INVALID. */
function one(decode, bytes) {
  const { text, failed } = decode(bytes);
  if (failed && text.includes('\u{fffd}')) return INVALID;
  assert.ok(!failed && text.length === 1, `${bytes} decode to ${JSON.stringify(text)}`);
  const unit = text.charCodeAt(0);
  assert.ok(unit < 0xd800 || unit > 0xdfff, `${bytes} decode to a surrogate`);
  return unit;
}

// The high half of each single-byte encoding, in the order of `SingleByte` in
// lib/internal/encoding.ts.
const singleByte = [
  'ibm866', 'iso-8859-2', 'iso-8859-3', 'iso-8859-4', 'iso-8859-5', 'iso-8859-6', 'iso-8859-7',
  'iso-8859-8', 'iso-8859-10', 'iso-8859-13', 'iso-8859-14', 'iso-8859-15', 'iso-8859-16',
  'koi8-r', 'koi8-u', 'macintosh', 'windows-874', 'windows-1250', 'windows-1251', 'windows-1252',
  'windows-1253', 'windows-1254', 'windows-1255', 'windows-1256', 'windows-1257', 'windows-1258',
  'x-mac-cyrillic', 'x-user-defined',
];
save('single-byte.bin', Buffer.concat(singleByte.map((name) => {
  const decode = new TextDecoder(name);
  const all = decode.decode(Uint8Array.from({ length: 256 }, (_, i) => i));
  assert.strictEqual(all.length, 256);
  for (let i = 0; i < 128; i++) assert.strictEqual(all.charCodeAt(i), i, name);
  return units(Array.from({ length: 128 }, (_, i) => all.charCodeAt(128 + i)));
})));

// One or two bytes. 256 units for a byte alone; 256 bytes giving a lead byte its row (255
// for none); then a row of 256 units for each lead, by the second byte.
for (const name of ['gb18030', 'big5', 'euc-jp', 'euc-kr', 'shift_jis']) {
  const decode = decoder(name);
  const alone = Array.from({ length: 256 }, (_, i) => decode([i]));
  const rows = [];
  const rowOf = Buffer.alloc(256, 255);
  for (let lead = 0; lead < 256; lead++) {
    const pairs = Array.from({ length: 256 }, (_, second) => decode([lead, second]));
    if (pairs.every((pair, second) => pair.text === alone[lead].text + alone[second].text)) continue;
    assert.ok(lead >= 0x80, `${name}: ${lead} is a lead`);
    rowOf[lead] = rows.length;
    rows.push(units(pairs.map(({ text, failed }, second) => {
      if (failed && text === '\u{fffd}') return INVALID;
      if (failed && text === '\u{fffd}' + alone[second].text) return INVALID_LEAD;
      return one(decode, [lead, second]);
    })));
  }
  const singles = units(Array.from({ length: 256 }, (_, i) => (rowOf[i] === 255 ? one(decode, [i]) : INVALID)));
  const plain = name === 'shift_jis' ? [0x1a, 0x1c, 0x7f] : [];
  for (let i = 0; i < 128; i++) {
    if (!plain.includes(i)) assert.strictEqual(singles.readUInt16LE(i * 2), i, name);
  }
  save(`${name}.bin`, Buffer.concat([singles, rowOf, ...rows]));
}

// 94 rows of 94, by two bytes counted from `first`, after `prefix`.
function square(name, prefix, first) {
  const decode = decoder(name);
  const values = [];
  for (let a = 0; a < 94; a++) {
    for (let b = 0; b < 94; b++) values.push(one(decode, [...prefix, first + a, first + b]));
  }
  return units(values);
}
// JIS X 0212, after 8F in EUC-JP.
save('jis0212.bin', square('euc-jp', [0x8f], 0xa1));
// JIS X 0208 as ISO-2022-JP has it, after either of its escapes.
const jis0208 = square('iso-2022-jp', [0x1b, 0x24, 0x42], 0x21);
assert.deepStrictEqual(square('iso-2022-jp', [0x1b, 0x24, 0x40], 0x21), jis0208);
save('jis0208.bin', jis0208);

// The four-byte codes of gb18030 up to U+FFFF, as runs: the first code's place among all
// four-byte codes and its code point (both u32), the next codes of the run following in
// step. NONE for a run of codes that are not one. The codes past U+FFFF are computed.
{
  const decode = new TextDecoder('gb18030', { fatal: true });
  const NONE = 0xffffffff;
  const at = (linear) => Uint8Array.of(
    0x81 + Math.floor(linear / 12600), 0x30 + (Math.floor(linear / 1260) % 10),
    0x81 + (Math.floor(linear / 10) % 126), 0x30 + (linear % 10));
  const codeOf = (linear) => {
    try {
      return decode.decode(at(linear)).codePointAt(0);
    } catch {
      return NONE;
    }
  };
  const SUPPLEMENTARY = 189000;
  const runs = [];
  let next;
  for (let linear = 0; linear < 126 * 12600; linear++) {
    const code = codeOf(linear);
    if (linear >= SUPPLEMENTARY) {
      const past = linear - SUPPLEMENTARY;
      assert.strictEqual(code, past < 0x100000 ? 0x10000 + past : NONE, `four bytes at ${linear}`);
    } else {
      assert.ok(code === NONE || code <= 0xffff);
      if (code !== next) runs.push([linear, code]);
      next = code === NONE ? NONE : code + 1;
    }
  }
  const buffer = Buffer.alloc(runs.length * 8);
  runs.forEach(([linear, code], i) => {
    buffer.writeUInt32LE(linear, i * 8);
    buffer.writeUInt32LE(code, i * 8 + 4);
  });
  save('gb18030-runs.bin', buffer);
}
