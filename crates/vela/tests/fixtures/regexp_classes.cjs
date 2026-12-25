// Classes and escapes: which code units each one has with every kind of flags, sets of v, and what
// has to be refused.
const { createHash } = require('crypto');
const units = Array.from({ length: 0x10000 }, (_, unit) => String.fromCharCode(unit)).join(' ');
const slash = String.fromCharCode(92);
const classes = ['\\w', '\\W', '[\\w]', '[^\\w]', '[\\W]', '[^\\W]', '\\d', '[^\\s\\d]', '[a-z]', '[^a-z]', '[A-Z]', '[ſK]', '[^ſK]',
  '[s]', '[^s]', '[µÿ]', '[İıi]', '[à-þ]', '[^à-þ]', '[Ā-ɏ]', '[Ͱ-Ͽ]', '[^Ͱ-Ͽ]', '[Ꭰ-Ᏽ]', '[ꭰ-ꮿ]', '[ᾀ-ᾯ]', '[ⴀ-ⴥ]', 'ſ', 'ı', 'K',
  'Ω', 'ß', 'ǆ', '\\w\\b', '\\W\\b', '\\b.'];
for (const source of classes) {
  const row = [];
  for (const flags of ['g', 'gi', 'gu', 'giu', 'gv', 'giv']) {
    const at = Array.from(units.matchAll(new RegExp(source, flags)), (match) => match.index);
    row.push(at.length + ' ' + createHash('sha256').update(at.join()).digest('hex').slice(0, 8));
  }
  console.log(source, row.join(' | '));
}
const texts = ['a', 'K', 'k', 'ſ', 'B', '-', '{', 'abc', 'ab', 'AB', '😀', String.fromCharCode(0xde00), 'u'.repeat(61), ''];
const ask = (source, flags) => {
  try {
    const re = new RegExp(source, flags);
    return texts.map((text) => re.exec(text)?.[0].length ?? 'x').join();
  } catch (error) {
    return error.name;
  }
};
const high = slash + 'ud83d', low = slash + 'ude00';
for (const source of ['[\\w--[a-z]]', '[^\\w--k]', '[[a-z]&&[j-l]]', '[[a-z]--K]', '[K--k]', '[^[\\w--K]b]', '[\\W&&[^😀]]', '[\\p{Lu}--[A-C]]',
  '\\p{Lu}', '\\P{Lu}', '[^\\p{Lu}]', '[^\\P{Lu}]', '[a-c--b]', '[\\q{abc|ab|}]', '[\\q{}]', '[\\q{abc|ab}--\\q{abc}]', '[\\q{abc|ab}&&\\q{AB}]',
  '[^\\q{ab}]', '[^\\q{-}]', '\\b*', '(?=a)*b', '(?<=a)*b', '[^\\p{RGI_Emoji}&&😀]', '[^\\p{RGI_Emoji}]', '[\\p{RGI_Emoji}--\\q{😀}]', '[\\&\\-\\!\\#]', '[a&&b--c]', '[(]', '\\-',
  '\\u{61}', '[\\u{61}]', '\\u+061', high + low, '[' + high + low + ']', high + '*' + low, high + slash + 'u0061', '\\1', '(a)\\2', '\\2(a)', '\\k<b>(?<b>a)']) {
  console.log(source, ['', 'i', 'u', 'iu', 'v', 'iv'].map((flags) => ask(source, flags)).join(' | '));
}
