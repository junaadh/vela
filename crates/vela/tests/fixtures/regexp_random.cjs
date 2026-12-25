// Random patterns of what goes wrong together: quantified groups in one another, lookbehinds with
// groups and backreferences, modifiers, and u and v on halves of pairs. A hash of what every fifty
// find. SEED ROUNDS show prints each case, to compare with Node.
const { createHash } = require('crypto');
const seed = +(process.argv[2] ?? 1), rounds = +(process.argv[3] ?? 3000);
let state = 1;
const rnd = (n) => {
  state = (state ^ (state << 13)) >>> 0;
  state ^= state >>> 17;
  state = (state ^ (state << 5)) >>> 0;
  return state % n;
};
const pick = (list) => list[rnd(list.length)];
const slash = String.fromCharCode(92), high = String.fromCharCode(0xd83d), low = String.fromCharCode(0xde00);
const chars = ['a', 'b', 'a', 'b', 'K', 'k', 'ſ', 'é', '€', '😀', '-', '1', '\\n'];
const empty = ['\\b', '\\B', '^', '$'];
const classes = ['[ab]', '[^a]', '\\w', '\\W', '\\D', '.', '[\\s\\S]', '\\S', '[a-c-]', '[^\\s:]', '[é€a]', '[^]', '[😀a]', '[^\\W]', '[s-z]',
  slash + 'ud83d', slash + 'ud83d' + slash + 'ude00', '[' + slash + 'ud83d' + slash + 'ude00]', '\\u{61}'];
const quantifiers = ['*', '+', '?', '{2}', '{0,2}', '{1,3}', '{2,}', '*?', '+?', '??', '{0,2}?', '{1,}?', '{0}'];
let groups, size, total;
const quantifier = () => (rnd(5) < 2 ? pick(quantifiers) : '');
const atom = (deep) => {
  if (++size > 14) return pick(chars);
  const kind = rnd(deep > 3 ? 7 : 14);
  if (kind < 3) return pick(chars) + quantifier();
  if (kind < 5) return pick(classes) + quantifier();
  if (kind === 5) return '\\' + (1 + rnd(total)) + quantifier();
  if (kind === 6) return pick(empty);
  if (kind < 9) return '(?:' + alternatives(deep + 1) + ')' + quantifier();
  if (kind < 12) {
    groups++;
    return '(' + (rnd(5) ? '' : '?<n' + groups + '>') + alternatives(deep + 1) + ')' + quantifier();
  }
  if (kind === 12) return pick(['(?<=', '(?<!']) + alternatives(deep + 1) + ')';
  return pick(['(?=', '(?!', '(?<=', '(?<!', '(?i:', '(?-i:', '(?s:', '(?m:']) + alternatives(deep + 1) + ')';
};
const sequence = (deep) => Array.from({ length: rnd(9) ? 1 + rnd(3) : 0 }, () => atom(deep)).join('');
const alternatives = (deep) => Array.from({ length: rnd(3) ? 1 : 2 + rnd(2) }, () => sequence(deep)).join('|');
const units = ['a', 'b', 'k', 'K', 'ſ', 'é', 'É', '€', '😀', high, low, '-', '1', '\n', ' '];
const text = () => {
  const few = [pick(units), pick(units), 'a', 'b'];
  return Array.from({ length: rnd(9) }, () => (rnd(4) ? pick(few) : pick(units))).join('');
};
const plain = (match) => match && [match.index, ...match, { ...match.groups }];
let hash = createHash('sha256'), found = 0, refused = 0;
for (let round = 1; round <= rounds; round++) {
  state = (Math.imul(seed * 100003 + round, 2654435761) >>> 0) || 1;
  for (let i = 0; i < 5; i++) rnd(2);
  groups = size = 0;
  total = 1 + rnd(3);
  const source = alternatives(0), flags = 'g' + pick(['', 'i', 's', 'm', '', 'i']) + pick(['', '', 'u', 'v']);
  const lines = [];
  try {
    const all = new RegExp(source, flags), sticky = new RegExp(source, flags.replace('g', 'y'));
    for (let i = 0; i < 4; i++) {
      const input = text();
      const matches = Array.from(input.matchAll(all), plain);
      found += matches.length;
      sticky.lastIndex = 1 + rnd(3);
      lines.push([source, flags, input, matches, input.replace(all, '<$1>'), input.split(all), plain(sticky.exec(input)), sticky.lastIndex]);
    }
  } catch (error) {
    refused++;
    lines.push([source, flags, error.name]);
  }
  for (const line of lines) {
    if (process.argv[4]) console.log(JSON.stringify(line));
    hash.update(JSON.stringify(line));
  }
  if (round % 50 === 0) {
    console.log(round, found, refused, hash.digest('hex').slice(0, 16));
    hash = createHash('sha256');
  }
}
