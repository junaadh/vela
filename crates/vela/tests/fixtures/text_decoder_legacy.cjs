// TextDecoder's encodings but UTF-8: what every pair of bytes decodes to, the longer codes,
// and streams in chunks, with their errors and what a decoder keeps after one.
'use strict';

const util = require('node:util');

const single = [
  'ibm866', 'iso-8859-2', 'iso-8859-3', 'iso-8859-4', 'iso-8859-5', 'iso-8859-6', 'iso-8859-7',
  'iso-8859-8', 'iso-8859-8-i', 'iso-8859-10', 'iso-8859-13', 'iso-8859-14', 'iso-8859-15',
  'iso-8859-16', 'koi8-r', 'koi8-u', 'macintosh', 'windows-874', 'windows-1250', 'windows-1251',
  'windows-1252', 'windows-1253', 'windows-1254', 'windows-1255', 'windows-1256',
  'windows-1257', 'windows-1258', 'x-mac-cyrillic', 'x-user-defined',
];
const multi = [
  'gbk', 'gb18030', 'big5', 'euc-jp', 'iso-2022-jp', 'shift_jis', 'euc-kr', 'utf-16le', 'utf-16be',
];

// FNV-1a over the length and code units of each string.
function hasher() {
  let hash = 0x811c9dc5;
  const add = (unit) => {
    hash = Math.imul(hash ^ unit, 0x01000193) >>> 0;
  };
  return {
    add(text) {
      add(text.length);
      for (let i = 0; i < text.length; i++) add(text.charCodeAt(i));
    },
    get value() {
      return hash.toString(16).padStart(8, '0');
    },
  };
}

const show = (text) => Array.from(text, (c) => c.codePointAt(0).toString(16)).join(' ') || '-';

function failure(error) {
  return `!${error.name} ${error.code} ${error.message} [${Object.keys(error)}]`;
}

// Every sequence `each` gives: what it decodes to, and how many a fatal decoder refuses.
function table(encoding, title, each) {
  const loose = new TextDecoder(encoding);
  const fatal = new TextDecoder(encoding, { fatal: true });
  const hash = hasher();
  let replaced = 0;
  let refused = 0;
  each((bytes) => {
    const text = loose.decode(bytes);
    hash.add(text);
    if (text.includes('\u{fffd}')) {
      replaced++;
      // A sample: an error thrown costs far more than a decode.
      if (replaced % 16 === 1) {
        try {
          fatal.decode(bytes);
        } catch {
          refused++;
        }
      }
    }
  });
  console.log(encoding, title, hash.value, replaced, refused);
}

function pairs(give) {
  const bytes = new Uint8Array(2);
  for (let a = 0; a < 256; a++) {
    bytes[0] = a;
    give(bytes.subarray(0, 1));
    for (let b = 0; b < 256; b++) {
      bytes[1] = b;
      give(bytes);
    }
  }
}

// Single-byte encodings: all the bytes at once, then each alone.
const every = Uint8Array.from({ length: 512 }, (_, i) => i & 255);
for (const encoding of single) {
  const hash = hasher();
  hash.add(new TextDecoder(encoding).decode(every));
  const fatal = new TextDecoder(encoding, { fatal: true });
  const refused = [];
  for (let i = 0; i < 256; i++) {
    try {
      hash.add(fatal.decode(every.subarray(i, i + 1), { stream: true }));
    } catch (error) {
      if (refused.length === 0) refused.push(failure(error));
      refused.push(i.toString(16));
    }
  }
  console.log(encoding, hash.value, refused.join(' '));
}

for (const encoding of multi) table(encoding, 'pairs', pairs);

table('euc-jp', 'JIS X 0212', (give) => {
  for (let a = 0xa0; a < 256; a++) {
    for (let b = 0xa0; b < 256; b++) give(Uint8Array.of(0x8f, a, b));
  }
});
table('iso-2022-jp', 'JIS X 0208', (give) => {
  for (let a = 0x21; a < 0x7f; a++) {
    for (let b = 0x21; b < 0x7f; b++) give(Uint8Array.of(0x1b, 0x24, 0x42, a, b));
  }
});
table('iso-2022-jp', 'escapes', (give) => {
  for (const before of [[], [0x24], [0x24, 0x28], [0x24, 0x29], [0x24, 0x2b], [0x25], [0x25, 0x2f], [0x26], [0x28], [0x2e]]) {
    for (let b = 0; b < 256; b++) give(Uint8Array.from([0x1b, ...before, b, 0x30, 0x5c]));
  }
});
table('gb18030', 'four bytes', (give) => {
  const at = (linear) => give(Uint8Array.of(
    0x81 + Math.floor(linear / 12600), 0x30 + (Math.floor(linear / 1260) % 10),
    0x81 + (Math.floor(linear / 10) % 126), 0x30 + (linear % 10)));
  for (let linear = 0; linear < 50400; linear += 3) at(linear);
  for (let linear = 189000; linear < 126 * 12600; linear += 997) at(linear);
  for (const linear of [39419, 39420, 188999, 189000, 1237575, 1237576]) at(linear);
});

// Streams of chosen chunks, in hex; a chunk ending in `$` is decoded without `stream`.
function stream(encoding, chunks, options) {
  const decoder = new TextDecoder(encoding, options);
  const given = chunks.map((chunk) => {
    const end = chunk.endsWith('$');
    const hex = chunk.replace('$', '').split(' ').filter(Boolean);
    try {
      return show(decoder.decode(Uint8Array.from(hex, (h) => parseInt(h, 16)), { stream: !end }));
    } catch (error) {
      return failure(error);
    }
  });
  console.log(encoding, options?.fatal ? 'fatal' : '', JSON.stringify(chunks), given.join(' / '));
}

for (const options of [undefined, { fatal: true }]) {
  stream('gbk', ['81', '30', '41', '$'], options);
  stream('gbk', ['81 30', '41', '', '42', '$'], options);
  stream('gbk', ['81 30', '30', '41$'], options);
  stream('gbk', ['81 30', '41 42 43', '$'], options);
  stream('gbk', ['81 30 81', '41', '', '42 43', '$'], options);
  stream('gbk', ['81 30 81', '41 41', '$'], options);
  stream('gbk', ['81 30 81', '20 20 20$'], options);
  stream('gbk', ['81 30 a4', '69', '', '$'], options);
  stream('gb18030', ['90 30', '81', '30', '84 31', 'a4 37$'], options);
  stream('gb18030', ['70 e3', '', '37 84', '0a e3', '$'], options);
  stream('big5', ['81', '20 41', '87', '40$'], options);
  stream('euc-jp', ['8f a1', '20', '41', '$'], options);
  stream('euc-jp', ['8f', 'a2', 'af', '8e', 'a1$'], options);
  stream('euc-jp', ['8f a1', '8e', '$'], options);
  stream('shift_jis', ['82', '20 1a', '80', '88', '9f$'], options);
  stream('euc-kr', ['b0', 'a1 81', 'b0$'], options);
  stream('iso-2022-jp', ['1b', '24', '42', '30', '21', '1b 28 42 41$'], options);
  stream('iso-2022-jp', ['1b 24', '20', '', '41', '$'], options);
  stream('iso-2022-jp', ['1b 24 28', '20', '', '', '41$'], options);
  stream('iso-2022-jp', ['1b 24 42', '1b 28 42', '30 21', '$'], options);
  stream('iso-2022-jp', ['1b 28 42 1b 28 4a 1b 28 49 21', '21$'], options);
  stream('iso-2022-jp', ['1b 28 42 1b 28 42 1b 28 42 1b 28 42$'], options);
  stream('iso-2022-jp', ['1b 28 4a 5c 7e 0a 5c', '1b 28 49 21 0a 21', '1b 24 40 0d 30$'], options);
  stream('iso-2022-jp', ['0f 44 1b', '1b 26', '1b', '$'], options);
  stream('utf-16le', ['3d d8', '41 00', '42 00', '$'], options);
  stream('utf-16le', ['3d', 'd8 41 00', '42', '$'], options);
  stream('utf-16le', ['3d d8 41 00', '42', '$'], options);
  stream('utf-16le', ['3d d8', '3d d8', '42', '00', '$'], options);
  stream('utf-16le', ['3d d8 41', '00 43 00', '', '$'], options);
  stream('utf-16le', ['00 dc 01$'], options);
  stream('utf-16be', ['d8 3d', '00 41', '00 42', '$'], options);
}
stream('utf-16le', ['ff', 'fe 41 00', 'ff fe$', 'ff fe ff fe$']);
stream('utf-16le', ['ff fe', '41', 'ff fe 41 00', '$'], { ignoreBOM: true });
stream('utf-16be', ['', 'fe ff fe ff$']);
stream('gb18030', ['84 31 95 33$']);
stream('windows-1252', ['81 30', '80$']);

// Streams of bytes from a fixed generator.
function random(encoding, alphabet) {
  let seed = 7;
  const next = (n) => {
    seed = (seed * 48271) % 2147483647;
    return seed % n;
  };
  const hash = hasher();
  let errors = 0;
  for (let round = 0; round < 1500; round++) {
    const decoder = new TextDecoder(encoding, { fatal: next(8) === 0, ignoreBOM: next(4) === 0 });
    for (let call = next(6); call >= 0; call--) {
      const length = next(next(3) ? 4 : 24);
      const bytes = Uint8Array.from({ length }, () => (next(2) ? alphabet[next(alphabet.length)] : next(256)));
      try {
        hash.add(decoder.decode(bytes, { stream: call > 0 && next(8) !== 0 }));
      } catch {
        errors++;
        hash.add('!');
      }
    }
  }
  console.log(encoding, 'random', hash.value, errors);
}
const common = [0x0a, 0x0d, 0x20, 0x30, 0x39, 0x41, 0x7f, 0x80, 0x81, 0x84, 0x8e, 0x8f, 0xa0, 0xa1, 0xfe, 0xff];
for (const encoding of multi) {
  let alphabet = common;
  if (encoding === 'iso-2022-jp') alphabet = [0x1b, 0x1b, 0x1b, 0x24, 0x28, 0x42, 0x4a, 0x49, 0x40, 0x26, 0x25, 0x2f, 0x0e, 0x0f, 0x30, 0x21, 0x0a];
  if (encoding.startsWith('utf-16')) alphabet = [0x3d, 0xd8, 0x00, 0xdc, 0xfe, 0xff, 0x41, 0xdb, 0xdf];
  random(encoding, alphabet);
}

// A long input, in pieces that cut its codes.
for (const encoding of multi) {
  const long = Uint8Array.from({ length: 100000 }, (_, i) => [0x41, 0x42, 0xb0, 0xa1, 0x0a][i % 5]);
  const whole = new TextDecoder(encoding).decode(long);
  const decoder = new TextDecoder(encoding);
  let pieces = '';
  for (let at = 0; at < long.length; at += 4093) pieces += decoder.decode(long.subarray(at, at + 4093), { stream: true });
  pieces += decoder.decode();
  const hash = hasher();
  hash.add(whole);
  console.log(encoding, 'long', whole.length, hash.value, pieces === whole);
}

// Labels, options, what is taken as input, and how a decoder prints.
for (const label of ['GBK', ' Latin1\t', 'x-sjis', 'ISO-8859-8-I', 'unicodefffe', '\u{212a}oi8-r', 'replacement', 'iso-2022-kr', 'utf-32', 'latin1\v']) {
  try {
    console.log(JSON.stringify(label), new TextDecoder(label).encoding);
  } catch (error) {
    console.log(JSON.stringify(label), error.name, error.code, error.message);
  }
}
for (const encoding of ['windows-1252', 'gbk', 'utf-16le']) {
  const decoder = new TextDecoder(encoding, { fatal: 1 });
  console.log(util.inspect(decoder));
  const bytes = Uint8Array.of(0x41, 0x42, 0x43, 0x44);
  for (const input of [undefined, bytes.buffer, new SharedArrayBuffer(2), new DataView(bytes.buffer, 1, 2), new Uint16Array(bytes.buffer)]) {
    console.log(encoding, JSON.stringify(decoder.decode(input)));
  }
  for (const input of [null, 'A', [65]]) {
    try {
      decoder.decode(input, { stream: true });
    } catch (error) {
      console.log(encoding, error.name, error.code, error.message);
    }
  }
  try {
    decoder.decode(bytes, 1);
  } catch (error) {
    console.log(encoding, error.name, error.code);
  }
}
