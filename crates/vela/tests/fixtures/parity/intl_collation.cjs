// Texts of several alphabets compared under every collator option.
const lines = [];
const log = (...values) => lines.push(values.map(String).join(' '));
let seed = 11; const rnd = (n) => (seed = (seed * 1103515245 + 12345) % 2147483648) % n;
const ascii = Array.from({ length: 95 }, (_, i) => String.fromCharCode(32 + i)).concat(['\t', '\n', '\x00', '\x7f']);
const more = [...'éÉèêëñçßæœøåäöüžščÀÖ’“”–—…€£¥©®°½²µ\u{a0}\u{ad}\u{200b}\u{301}\u{308}\u{327}АБаб日本語かカ한😀🎉λΩيا'];
const word = (set, n) => { let s = ''; for (let i = rnd(n); i >= 0; i--) s += set[rnd(set.length)]; return s; };
const small = [...'aAbB01 -_é\u{301}'], num = [...'0129a.'], both = ascii.concat(more, more);
const opts = [undefined]; for (const sensitivity of ['variant', 'accent', 'case', 'base']) for (const caseFirst of ['false', 'upper', 'lower']) for (const numeric of [false, true]) for (const ignorePunctuation of [false, true]) opts.push({ sensitivity, caseFirst, numeric, ignorePunctuation });
const cs = opts.map((o) => new Intl.Collator('en', o));
for (const [name, set, n] of [['ascii', ascii, 5], ['small', small, 6], ['num', num, 6], ['more', more, 4], ['both', both, 6]]) for (let r = 0; r < 20; r++) { let out = ''; const a = [], b = []; for (let i = 0; i < 49 * 4; i++) { const x = word(set, n), y = rnd(3) ? word(set, n) : x.slice(0, -1) + word(set, 2); a.push(x); b.push(y); const v = cs[i % 49].compare(x, y); if (v !== cs[i % 49].compare(x, y) || v !== -cs[i % 49].compare(y, x) && v !== 0) out += '?'; out += v < 0 ? '<' : v ? '>' : '='; } log(name, r, out); }
for (const v of ['a', 'A', 'é', '']) log(v, v.localeCompare('a'), v.localeCompare('a', 'en'), v.localeCompare('a', undefined, { sensitivity: 'base' }), ['z', 'Z', 'a', 'É', 'e'].sort((x, y) => x.localeCompare(y)).join(''));
for (const f of [() => String.prototype.localeCompare.call(null, 'a'), () => 'a'.localeCompare(Symbol()), () => 'a'.localeCompare('b', 'x_y'), () => 'a'.localeCompare('b', 'en', { usage: 'q' }), () => 'undefined'.localeCompare(), () => (12).constructor.prototype.toLocaleString.call('x')]) try { log(f()); } catch (e) { log(e.name, e.message); }
module.exports = lines.join('\n');
