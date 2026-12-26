'use strict';
// Patterns of \s, \S and named groups, and the conversions and checks next to them.
const show = (value) => console.log(JSON.stringify(value));
const full = (m) => m && [Array.from(m), m.index, m.groups && Object.entries(m.groups), m.groups && Object.getPrototypeOf(m.groups)];
const spaces = ' \t\n\v\f\r\u{a0}\u{1680}\u{2000}\u{200a}\u{2028}\u{2029}\u{202f}\u{205f}\u{3000}\u{feff}';
const others = '\u{85}\u{180e}\u{200b}ab_1\u{e9}\u{1f600}';
for (const re of [/\s/g, /\S/g, /[\s]/g, /[^\s]/g, /[\s\S]/g, /[^\s\S]/g, /[\s\d]/g, /[^\S\n]/g, /[\s.]/g, /\s+/gi, /a\s*b/g]) {
  const text = 'a' + spaces + others + 'a  b';
  show([re.source, text.match(re), text.split(re), text.replace(re, '-'), re.test(text), text.search(re)]);
  re.lastIndex = 0;
}
for (const re of [/(?<year>\d+)-(?<month>\d+)/, /(?<y>\d*)x(\d?)(?<z>\w*)/g, /^(?<head>\S+)\s+(?<tail>.*)$/, /(\w+)\s(\w+)/, /(?<a>a(?<b>b)c)/i, /(?<$_1>q)/]) {
  for (const text of ['2024-05 and 1999-12', 'x 1x2yz', 'The quick  brown fox', 'ABC abc q', '']) {
    for (let i = 0; i < 3; i++) show(full(re.exec(text)));
    re.lastIndex = 0;
    show([text.replace(re, '<$<year>|$<y>|$<head>|$1|$2|$<nope>>'), text.replace(re, (...args) => JSON.stringify(args))]);
    if (re.global) show(Array.from(text.matchAll(re), full));
    show(text.split(re));
    re.lastIndex = 0;
  }
}
// The same ones with the built-in methods replaced, so that the prelude matches.
const exec = RegExp.prototype.exec;
RegExp.prototype.exec = function (text) { return exec.call(this, text); };
show(full(/(?<year>\d+)-(?<month>\d+)/.exec('2024-05')));
show('2024-05'.replace(/(?<year>\d+)-(?<month>\d+)/, '$<month>/$<year>'));
show(Array.from('a1 b2'.matchAll(/(?<l>\w)(?<d>\d)/g), full));
RegExp.prototype.exec = exec;
// Numbers of strings.
for (const s of ['0', '7', '007', '1234', '999999999999999', '1000000000000000', '9007199254740993', '12345678901234567890', '', ' ', '1 ', '1a', '-1', '-0', '+5', '1.5', '1e3', '0x10', '\u{661}', '1\u{e9}']) {
  show([s, String(Number(s)), String(+s), Object.is(Number(s), -0), s == Number(s)]);
}
// Whole numbers.
for (const v of [0, -0, 1, 1.5, -7, NaN, Infinity, -Infinity, 2 ** 53, 2 ** 53 - 1, -(2 ** 53), 5e-324, 1e300, '1', 1n, null, undefined, {}, [1], Symbol('s')]) {
  show([Number.isInteger(v), Number.isSafeInteger(v)]);
}
show([Number.isInteger(), Number.isSafeInteger(), Number.isInteger.name, Number.isInteger.length, Number.isSafeInteger.call(null, 3)]);
// Normalization of one byte a unit, and of more.
for (const s of ['', 'abc', 'caf\u{e9} \u{bd} \u{a0}x\u{b2}', 'e\u{301}', '\u{1e9b}\u{323}', 'a\u{d800}e\u{301}', '\u{2ff}\u{100}', '\u{300}', 'A\u{30a}']) {
  show(['NFC', 'NFD', 'NFKC', 'NFKD', undefined].map((form) => Array.from(s.normalize(form), (c) => c.codePointAt(0))));
}
for (const bad of ['nfc', 'x', null]) {
  try { 'a'.normalize(bad); } catch (error) { show([error.constructor.name, error.message]); }
}
