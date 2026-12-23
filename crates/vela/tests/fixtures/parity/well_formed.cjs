// isWellFormed and toWellFormed, with surrogates alone, paired, and around the ends of blocks.
const [lead, trail] = [String.fromCharCode(0xd83d), String.fromCharCode(0xde00)];
const hex = (text) => [...Array(text.length).keys()].map((i) => text.charCodeAt(i).toString(16)).join(' ');
const out = [];
for (const text of ['', 'a', 'é', '€', lead, trail, lead + trail, trail + lead, lead + lead + trail, lead + trail + trail,
  'a' + lead, lead + 'a', lead + '€' + trail, 'é' + trail + 'é' + lead]) {
  out.push([text.isWellFormed(), hex(text.toWellFormed())].join());
}
for (const before of [0, 1, 62, 63, 64, 65, 127, 128, 129]) {
  for (const middle of [lead + trail, lead, trail, lead + trail + lead]) {
    const text = '€'.repeat(before) + middle + '€'.repeat(70);
    const well = text.toWellFormed();
    out.push([before, text.isWellFormed(), well.length, well.indexOf(String.fromCharCode(0xfffd)), well === text, well.isWellFormed()].join());
  }
}
const at = (run) => { try { return run(); } catch (error) { return String(error); } };
out.push(at(() => String.prototype.isWellFormed.call(null)), at(() => String.prototype.toWellFormed.call()),
  String.prototype.toWellFormed.call(12), String.prototype.isWellFormed.call({ toString: () => lead }),
  at(() => String.prototype.toWellFormed.call(Symbol('x'))), ('€'.repeat(300) + 'é').slice(299).toWellFormed());
module.exports = out.join('\n');
