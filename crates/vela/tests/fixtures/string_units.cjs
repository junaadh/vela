// Characters by index and equality of strings however they are kept: short, literal, built, wide, a part, long.
const built = (text) => Buffer.from(text).toString();
const long = 'ab'.repeat(40000);
const snow = String.fromCodePoint(0x2603), face = String.fromCodePoint(0x1f600), acute = String.fromCodePoint(0xe9);
const kinds = {
  empty: '', short: 'abc', literal: 'a literal of some length', built: built('built at run time, long'),
  latin: built('caf' + acute + ' br' + acute + ', and this is long'), wide: built('snow ' + snow + ' and a ' + face + ' face, long'),
  part: built('one part of a longer text').slice(4, 22), widePart: built(snow + ' then only plain letters').slice(2),
  shortLatin: 'a' + acute + 'b', long, longPart: long.slice(1),
};
for (const [name, text] of Object.entries(kinds)) {
  const at = [0, 3, 5, text.length - 1, text.length, -1, 1.5, -0, '1', '01', 2 ** 31, NaN];
  console.log(name, JSON.stringify(at.map((i) => text[i] === undefined ? null : text[i])), text[2] === text.charAt(2));
  const codes = [];
  for (let i = 0; i < Math.min(text.length, 24); i++) codes.push(text[i].charCodeAt(0));
  console.log(codes.join(' '));
}
const texts = Object.values(kinds);
for (const text of texts) {
  const copy = text.split('').join('');
  const other = text.slice(0, -1) + '!';
  console.log(texts.map((some) => Number(some === text)).join(''), copy === text, other === text, copy !== text, new Set([text, copy]).size);
}
String.prototype[30] = 'inherited';
console.log(kinds.built[30], kinds.short[30]);
Object.defineProperty(String.prototype, 40, { get() { 'use strict'; return typeof this; } });
console.log(kinds.built[40]);
