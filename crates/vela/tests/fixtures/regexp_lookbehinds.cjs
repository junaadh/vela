// Groups, their names and backreferences in lookbehinds, which go from right to left.
const named = [
  ['(?<=(?<year>\\d+)-(?<month>\\d+))$', '2026-12'], ['(?<=(a)(?<b>b)(c)(?<d>d))e', 'abcde'], ['(?<=(?<x>a)|(?<x>b))c', 'bc'],
  ['(?<a>.)(?<=(?<b>.)(?<c>.))(?<d>.)', 'wxyz'], ['(?<!(?<n>a)b)c(?<m>d)', 'xcd'], ['(?<=\\k<q>(?<q>a))b', 'aab'], ['(?<=(?<q>a)\\k<q>)b', 'aab'],
  ['(?<=(?<o>(?<p>a)(?<r>b)))c', 'abc'], ['(?<=(?<s>[ab]+)(?<t>[bc]+))$', 'abbc'],
];
for (const [source, text] of named) {
  for (const flags of ['d', 'du']) {
    const match = new RegExp(source, flags).exec(text);
    console.log(source, flags, JSON.stringify([match?.index, match, match?.groups, match?.indices.groups]));
  }
  console.log(text.replace(new RegExp(source), '[$<year>$<month>$<b>$<d>$<x>$<q>$<p>$<t>]'));
}
const plain = [
  ['(?<=(\\w)\\1)c', 'aac'], ['(?<=\\1(\\w))c', 'aac'], ['(?<=(\\w+)(\\w))c', 'abdc'], ['(?<=([ab]+)([bc]+))$', 'abc'],
  ['(?<=(?:\\1(a)|b){2})c', 'aabc'], ['(?<!(a)\\1)c', 'aac bac'], ['(?<=(a(?=(b))))b\\2?', 'abb'],
  // \4 has no group, so it is a character: nothing is found.
  ['\\DK(\\1(?:(\\/é|:\\w\\[)(?:[a-z-]))|[\\s\\S])\\4', '[K['], ['\\DK([\\s\\S])\\1', '[K['], ['K(\\1b|[\\s\\S])', '[k['],
];
for (const [source, text] of plain) {
  const match = new RegExp(source, 'i').exec(text);
  console.log(source, JSON.stringify([match?.index, match]));
}
