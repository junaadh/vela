// Patterns that start at the start of a line, whose search goes from one line to the next.
const LS = String.fromCharCode(0x2028), PS = String.fromCharCode(0x2029);
const texts = ['', 'a', '\n', 'a\nb', '\na\n', 'a\r\nb\r\n', 'a' + LS + 'b' + PS + 'c', 'one two\n\n  three\n\t\nfour', 'x'.repeat(15) + '\n' + 'y'.repeat(16) + '\r' + 'z'.repeat(40) + '\nb', '😀\n😀b\n', '\n\n\n', 'b\nab\nba'];
const patterns = ['^', '^(?!\\s*$)', '^$', '^b', '^[a-c]', '^\\s*', '^.*$', '(^b)', '(?:^a|^b)', '^a|b', '^😀', '^(?=b)', '^\\b', '(?<=\\n)^', '^(b?)', '(?<n>^)\\w+', '^[^]', '(?m:^)b', '(?-m:^)b', '(?-m:^a)|^b', '^\\n', '$\\n^', '^\\W'];
for (const source of patterns) {
  for (const flags of ['gm', 'g', 'gmu', 'gmi']) {
    const row = texts.map((text) => {
      const re = new RegExp(source, flags);
      const all = Array.from(text.matchAll(re), (match) => match.index + ':' + match[0].length).join(' ');
      re.lastIndex = 1;
      const second = re.exec(text);
      const sticky = new RegExp(source, flags.replace('g', 'y'));
      sticky.lastIndex = 2;
      return all + '/' + (second && second.index) + '/' + sticky.test(text) + '/' + text.replace(re, '<').length;
    });
    console.log(source, flags, row.join(', '));
  }
}
const lines = Array.from({ length: 20000 }, (_, i) => (i % 5 ? 'line ' + i : '')).join('\n');
console.log(lines.replace(/^(?!\s*$)/gm, '  ').length, lines.match(/^/gm).length, lines.match(/^line \d*7$/gm).length);
