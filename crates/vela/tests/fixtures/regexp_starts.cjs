// A search first skips to where a match can start: what that must not change.
const euro = String.fromCharCode(0x20ac), kelvin = String.fromCharCode(0x212a), long_s = String.fromCharCode(0x17f);
const face = String.fromCodePoint(0x1f600), high = face[0], low = face[1];
const range = (from, to) => '[' + String.fromCharCode(from) + '-' + String.fromCharCode(to) + ']';
const highs = range(0xd800, 0xdbff), lows = range(0xdc00, 0xdfff);
const fill = '.'.repeat(70);
const texts = ['', 'a', 'xxabc', 'ABC abc', fill + 'q', fill + 'z', fill + 'y' + fill, 'foo\nbar\nbaz', 'xab' + euro + 'b',
  'k K ' + kelvin + ' s ' + long_s, face + 'a' + face, high + 'x' + low, '   12 px', "it's \\ " + String.fromCharCode(1), 'aaaa1', 'barfoo foobar'];
const patterns = [
  /q/, /[qz]/g, /[qyz]+/g, /[0-9]+/g, /(?:abc|q)x?/g, /abc/i, /[a-c]{2}/ig, /k/i, /k/iu, /s/iu, /[^.a-z]/g,
  /a/y, /x|q/gy, /a?q/g, /q*/g, /(?=a)/g, /(?=ab)\w*/g, /(?!a)/y, /(?<=a)b/g, /(?<!x)ab/g, /\bfoo/g, /\Boo/g,
  /^a/, /^a/g, /^ba./gm, /^/g, /^$/, /a^b/, /(?:^|,)x/g, /(?<=\n)^ba./g, /$/g, /\./g, /(x)?\1q/g, /(?:q)*z/g,
  /(?:q){2,}|z/g, /(q|)z/g, /[]a/g, /[^]/y, /\s+\d/g, /['\\\x00-\x1f]/g,
  new RegExp(euro, 'g'), new RegExp(low, 'g'), new RegExp(high, 'gu'), /\p{Lu}/gu, /[\q{ab}q]/gv,
  new RegExp(highs + '(?!' + lows + ')|(?<!' + highs + ')' + lows, 'g'),
];
for (const re of patterns) {
  const out = [];
  for (const text of texts) {
    for (const at of [0, 1, 3, text.length, text.length + 1]) {
      re.lastIndex = at;
      const found = re.exec(text);
      out.push([found && [found.index, ...found], re.lastIndex]);
    }
    re.lastIndex = 2;
    out.push(text.split(re), text.replace(re, '<$&>'), text.search(re), re.lastIndex);
  }
  // What a search that finds nothing leaves alone.
  /(l)(ast)/.test('the last');
  re.lastIndex = 0;
  const found = re.test('%%');
  out.push(found, RegExp.$1, RegExp.lastMatch, RegExp.leftContext, RegExp.input);
  console.log(String(re).replace(/[^ -~]/g, '?'), JSON.stringify(out).split('').reduce((h, c) => (h * 31 + c.charCodeAt(0)) % 1000000007, 7));
}
