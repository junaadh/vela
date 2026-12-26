'use strict';
// The arrays match, matchAll, exec, replace and split make, with few and many items.
const show = (value) => console.log(JSON.stringify(value));
const full = (m) => m && [Array.from(m), m.length, m.index, m.input, m.groups && Object.entries(m.groups), Object.keys(m)];
const text = 'a1b2c3d4e5f6g7h8i9j0 \u{e9}\u{20ac}\u{1f600} aaaa';
const many = /(a)(1)(b)(2)(c)(3)(d)(4)(e)(5)/;
for (const re of [/o/g, /\d/g, /(\w)(\d)/g, /(\w)(\d)/, /(x)?(\d)/g, many, /[a-z]{2}|\u{20ac}/g, /a*/g, /\d/gy, /./gu, /(?<l>[a-z])(?<d>\d)/g]) {
  show([re.source, text.match(re), re.lastIndex, RegExp.lastMatch, RegExp.$1]);
  re.lastIndex = 0;
  show(full(re.exec(text)));
  re.lastIndex = 0;
  if (re.global) show(Array.from(text.matchAll(re), full));
  for (const with_ of ['', '-', '<$&>', '\u{20ac}', '$1$2']) show(text.replace(re, with_));
  show(text.split(re));
}
show(['aaaaaaaa'.match(/a/g), 'aaaaaaaaa'.match(/a/g), 'abcdefgh'.match(/(a)(b)(c)(d)(e)(f)(g)/), 'abcdefgh'.match(/(a)(b)(c)(d)(e)(f)(g)(h)/)]);
show(['\u{e9}x\u{20ac}x'.replace(/x/g, 'y'), 'x\u{e9}'.repeat(40).replace(/x/g, '\u{20ac}')]);
