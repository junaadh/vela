// indexOf, lastIndexOf and includes of strings held in every way.
const wide = 'żółw', long = 'a string that is not short at all';
const made = (s) => [s, s.split('').join(''), ('_' + s).slice(1), (s + '\u{17c}').slice(0, -1), String.fromCharCode(...s.split('').map((c) => c.charCodeAt(0)))];
const texts = ['', 'a', 'ab', 'abc', 'abcd', 'abcde', 'abcdef', 'abcdefg', 'abcdefgh', '\x00', 'a\x00', '\xe9', 'caf\xe9', wide, long, 'none', 'undefined', '1'];
let wrong = 0;
for (const text of texts) {
  for (const needle of made(text)) {
    for (const other of texts) {
      for (const item of made(other)) {
        const list = [0, item, null, item, { toString: () => text }];
        const same = other === text;
        if (list.includes(needle) !== same || list.indexOf(needle) !== (same ? 1 : -1) || list.lastIndexOf(needle) !== (same ? 3 : -1)) {
          wrong++;
          console.log('wrong', JSON.stringify(text), JSON.stringify(other));
        }
      }
    }
  }
}
console.log('wrong', wrong);
console.log([1, '1', 2].indexOf('1'), ['1'].includes(1), [undefined].includes('undefined'), [, 'a'].indexOf('a'), ['a', 'b', 'a'].indexOf('a', 1), ['a', 'b'].includes('a', -1));
