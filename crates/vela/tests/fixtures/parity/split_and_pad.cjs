// split, padStart and padEnd with every kind of argument.
const lines = [];
{
const console = { log: (...parts) => lines.push(parts.map(String).join(' ')) };
const show = (label, v) => console.log(label, JSON.stringify(v, (k, x) => x === undefined ? '<u>' : x));
const err = (label, f) => { try { show(label, f()); } catch (e) { console.log(label, 'threw', e.constructor.name, e.message); } };
const codes = (s) => Array.from({ length: s.length }, (_, i) => s.charCodeAt(i));
const emoji = String.fromCodePoint(0x1F600), wide = String.fromCharCode(0x3b1, 0x3b2, 0x3b3), lone = String.fromCharCode(0xd800), latin = String.fromCharCode(0xe9, 0xff);

// padStart / padEnd
for (const n of [undefined, NaN, -1, -Infinity, 0, 1, 2, 2.9, 3, 5, 5.7, 6, 7, 12, 40]) show('pad ' + n, ['ab'.padStart(n), 'ab'.padEnd(n), 'ab'.padStart(n, 'xyz'), 'ab'.padEnd(n, 'xyz')]);
show('empty', [''.padStart(3), ''.padEnd(3, 'q'), 'ab'.padStart(9, ''), 'ab'.padEnd(9, undefined), ''.padStart(0, 'x')]);
show('long filler', ['ab'.padStart(5, 'abcdefghij'), 'ab'.padEnd(4, 'abcdefghij'), 'x'.padStart(20, '0123456789abcdef')]);
for (const s of ['a', 'abcde', 'abcdef', latin, wide, emoji, lone, 'a long enough sentence to be a heap string']) for (const f of [' ', '-', 'ab', latin, wide, emoji, 'aaaaaaaa' + wide]) for (const n of [3, 5, 6, 13, 50]) { const a = s.padStart(n, f), b = s.padEnd(n, f); console.log('wide', s.length, f.length, n, a, b, a.length, b.length); }
show('cut pair', [codes('a'.padStart(4, emoji)), codes('a'.padEnd(4, emoji)), codes('a'.padStart(2, emoji))]);
show('cut wide part', ['z'.padStart(5, 'abcd' + wide), 'z'.padEnd(9, 'abcd' + wide) === 'zabcdabcd', 'z'.padStart(9, 'abcd' + wide) === 'abcdabcdz']);
const built = 'ab' + 'cdefgh'.repeat(3); show('built', [built.padStart(25, built), built.padEnd(45, built), built.slice(2, 14).padStart(20, built.slice(1, 9))]);
show('keys', [{ xxab: 1 }['ab'.padStart(4, 'x')], 'ab'.padStart(4) === '  ab', 'ab'.padEnd(10, '.') === 'ab........']);
const big = 'x'.padStart(100000, 'abc'); show('big', [big.length, big.slice(0, 8), big.slice(-8)]);
for (let i = 0; i < 100000; i++) { const p = String(i).padStart(8, '0'); if (p.length !== 8 || +p !== i) { show('bad pad', [i, p]); break; } }
show('many', 'done');
err('huge', () => 'ab'.padStart(Infinity).length);
err('huge end', () => 'ab'.padEnd(2 ** 29).length);
err('huge 2^53', () => 'ab'.padEnd(2 ** 53, 'x').length);
err('huge empty', () => ['ab'.padStart(Infinity, ''), 'ab'.padEnd(2 ** 40, '')]);
err('just over', () => 'ab'.padStart((1 << 29) - 23).length);

// conversions and order
const log = [];
const n = { valueOf() { log.push('len'); return 4; } }, f = { toString() { log.push('fill'); return '*'; } }, self = { toString() { log.push('this'); return 'ab'; } };
show('order', [String.prototype.padStart.call(self, n, f), log.splice(0)]);
show('no convert', ['abcdef'.padStart(n, f), 'abcdef'.padEnd(2, Symbol()), log.splice(0)]);
show('object args', ['ab'.padStart(n), 'ab'.padEnd(5, f), 'ab'.padStart('5', 7), 'ab'.padStart(5, null), 'ab'.padStart(null), log.splice(0)]);
show('receivers', [String.prototype.padStart.call(12, 4, '0'), new String('ab').padEnd(3, '!'), String.prototype.padEnd.call(true, 6)]);
err('symbol fill', () => 'ab'.padStart(5, Symbol('s')));
err('symbol len', () => 'ab'.padStart(Symbol()));
err('bigint len', () => 'ab'.padStart(5n));
err('null this', () => String.prototype.padStart.call(null, 3));
err('undefined this', () => String.prototype.split.call(undefined, ' '));

// split
const sentence = 'the quick brown fox jumps over the lazy dog';
const heap = sentence + ' ' + sentence.toUpperCase();
for (const s of ['', 'a', ' ', '  ', ' a ', 'a b c', sentence, heap, 'aaaa', 'ababab', latin + ' ' + latin, wide + ' ' + wide, emoji + ' x ' + emoji, 'abc' + wide + ',' + wide + ',abc']) {
  for (const sep of [undefined, '', ' ', 'a', 'aa', 'aba', 'ab', ',', 'β', wide, emoji, sentence, 'much longer than the text itself, surely']) {
    console.log('split', JSON.stringify(s.length > 50 ? s.length : s), JSON.stringify(sep), JSON.stringify(s.split(sep)));
  }
}
for (const lim of [undefined, 0, 1, 2, 3, 100, -1, -4294967295, 2 ** 32, 2 ** 32 + 1, 1.9, NaN, Infinity]) show('limit ' + lim, [sentence.split(' ', lim), 'abc'.split('', lim), 'a,b'.split(undefined, lim), ','.split(',', lim)]);
show('units', [codes(emoji.split('')[0]), codes(emoji.split('')[1]), (emoji + emoji).split(String.fromCharCode(0xde00)).map(codes)]);
const parts = 'a b c'.split(' '); parts.push('d'); parts[0] = 'z'; delete parts[1]; show('changed', [parts, parts.length, 'a b c'.split(' ')]);
const one = 'abc'.split(); one.push(1); show('fresh', [one, 'abc'.split(), Array.isArray(one), Object.getPrototypeOf(one) === Array.prototype]);
const many = 'ab,'.repeat(100000).split(','); show('many', [many.length, many[0], many[99999], many[100000]]);
const longs = 'abcdefghij;'.repeat(100000).split(';'); show('many views', [longs.length, longs[5], longs[99999]]);
let total = 0; for (let i = 0; i < 20000; i++) total += sentence.split(' ').length + (sentence + i).split('o').length; show('churn', total);
show('object limit', ['a b c'.split(' ', { valueOf() { log.push('lim'); return 2; } }), log.splice(0)]);
show('number sep', ['a1b1c'.split(1), 'anullb'.split(null)]);
show('object sep', ['a-b'.split({ toString() { log.push('sep'); return '-'; } }), log.splice(0)]);
show('regexp', 'a1b2c'.split(/\d/));

// patched Symbol.split
show('before', 'a b'.split(' '));
for (const [name, proto] of [['String', String.prototype], ['Object', Object.prototype]]) {
  Object.defineProperty(proto, Symbol.split, { value: function () { log.push(name); return ['patched']; }, configurable: true });
  show('patched ' + name, ['a b'.split(' '), 'a b'.split(''), 'a b'.split(), log.splice(0).length > -1]);
  delete proto[Symbol.split];
  show('restored ' + name, 'a b'.split(' '));
}
Object.defineProperty(Object.prototype, Symbol.split, { get() { log.push('getter'); return undefined; }, configurable: true });
show('getter', ['a b'.split(' '), 'a b'.split(' '), log.splice(0).length > -1]);
delete Object.prototype[Symbol.split];
show('sep symbol', 'a b'.split({ [Symbol.split](s, l) { return [s, l, this === undefined]; } }, 3));
const real = String.prototype.padStart;
String.prototype.padStart = function () { return 'mine'; }; show('patched pad', 'ab'.padStart(5)); String.prototype.padStart = real;
show('call', [real.call('ab', 4), real.apply('ab', [4, '.']), ['1', '2'].map((x) => x.padStart(3, '0')), ' a b '.split.call(' a b ', ' ')]);
}
// Half a pair cannot be in the file this is compared with.
const half = (c) => c.length === 1 && c.charCodeAt(0) >= 0xd800 && c.charCodeAt(0) <= 0xdfff;
module.exports = Array.from(lines.join('\n').trimEnd(), (c) => half(c) ? '<' + c.charCodeAt(0).toString(16) + '>' : c).join('');
