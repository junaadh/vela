// What a loop does with strings in compiled code, and where its guesses break.
const out = [];
const log = (...a) => out.push(a.map(String).join(' '));
const tried = (f) => { try { return f(); } catch (e) { return e.constructor.name; } };

const short = 'ab c';
const heap = ('##' + 'var x_1 = "y"; // né Ω 😀\n'.repeat(20) + '##').slice(2, -2);
const built = [...heap].join('');
let rope = '';
for (let i = 0; i < 100; i++) rope += 'a b,';
const strings = [short, heap, built, rope, 'a constant that is longer than five units\n'];

function units(s) { let h = 0; for (let i = 0; i < s.length; i++) h = (h * 31 + s.charCodeAt(i)) | 0; return h; }
function points(s) { let h = 0; for (let i = 0; i < s.length; i++) h = (h * 31 + s.codePointAt(i)) | 0; return h; }
function spaces(s) { let n = 0; for (let i = 0; i < s.length; i++) { const c = s[i]; if (c === ' ' || c === '\n' || c === ',') n++; } return n; }
function letters(s) { let n = 0; for (let i = 0; i < s.length; i++) { const c = s[i]; if (c >= 'a' && c <= 'z') n++; if (c != 'é' && c > 'y') n += 100; } return n; }
function against(s, x) { let n = 0; for (let i = 0; i < s.length; i++) { if (s[i] === x) n++; if (s[i] == x) n++; } return n; }
// Past the end: NaN and undefined, and what was counted before stays.
function past(s, by) { let seen = ''; for (let i = 0; i < s.length + by; i++) seen += ',' + s.charCodeAt(i); return seen.slice(-20); }
function pastSum(s, by) { let h = 0, n = 0; for (let i = 0; i < s.length + by; i++) { const u = s.charCodeAt(i); if (u === u) h = (h + u) | 0; else n++; } return h + ':' + n; }
function pastIndex(s, by) { let n = 0; for (let i = 0; i < s.length + by; i++) if (s[i] === undefined) n++; return n; }

for (let round = 0; round < 200; round++) {
  const all = strings.map((s) => [units(s), points(s), spaces(s), letters(s), against(s, ' '), against(s, 'Ω'), pastSum(s, 2), pastIndex(s, 2)].join('/'));
  if (round === 0 || round === 199) log(...all);
}
log(past(heap, 2), past(short, 1));
log(against(short, 1), against('1111', 1), against(heap, null));

// What is no string has the same names.
log(spaces(['a', ' ', 'b']), spaces({ length: 2, 0: ' ', 1: ',' }), units({ length: 2, charCodeAt: (i) => i + 65 }));
log(tried(() => units(null)), tried(() => spaces(undefined)), spaces(12345), spaces(new String('a b c')), units(new String('abc')));
log(tried(() => units([1, 2, 3])), spaces(new Uint8Array(4)));

// An own unit of the prototype's methods and a replaced one.
const real = String.prototype.charCodeAt;
function swaps(s, o, at) { let h = 0; for (let i = 0; i < s.length; i++) { if (i === at) o.charCodeAt = function () { return 1000000; }; h += s.charCodeAt(i); } return h; }
for (let i = 0; i < 300; i++) swaps(heap, {}, 99);
log(swaps(heap, {}, 99), swaps(heap, String.prototype, 200), units(heap));
String.prototype.charCodeAt = real;
log(units(heap), swaps(heap, {}, 99));

// The same in functions, which have no loop of their own.
const unit = (s, i) => s.charCodeAt(i);
const point = (s, i) => s.codePointAt(i);
const size = (s) => s.length;
const both = (s, i) => (i < s.length ? unit(s, i) : -1);
const asks = [short, heap, built, rope, 'a constant that is longer than five units\n', '', 'ab', '😀x'];
const ats = [0, 1, 3, -1, 100000, 1.5, 2.0, NaN, undefined, null, '1', '', true, -0];
for (let round = 0; round < 300; round++) {
  let h = 0;
  for (const s of asks) for (let i = 0; i < 5; i++) h = (h * 31 + both(s, i) + size(s)) | 0;
  if (round === 0 || round === 299) log(h);
}
for (const s of asks) log(size(s), ats.map((i) => unit(s, i) + ':' + point(s, i)).join(' '));
log(ats.map((i) => unit(heap, i)).join(), unit(heap), point(heap));
// On what is no string, and what is no built-in.
const borrowed = { charCodeAt: String.prototype.charCodeAt, codePointAt: String.prototype.codePointAt, length: 7, toString: () => 'zz' };
const own = { charCodeAt: (i) => i + 65, codePointAt: (i) => i + 66, length: 'many' };
for (const o of [borrowed, own, new String('héllo'), borrowed]) log(unit(o, 1), point(o, 1), size(o));
log(size([1, 2, 3]), size(new Uint8Array(4)), size(new Array(3)), size(size), size(5), size(true), tried(() => size(null)), tried(() => size(undefined)));
log(tried(() => unit(null, 0)), tried(() => unit(5, 0)), tried(() => unit(heap, { valueOf: () => (log('valueOf'), 2) })));
const long = 'ab'.repeat(9000000);
for (let i = 0; i < 3; i++) log(size(long), unit(long, 17999999), unit(long, 18000000), size(long.slice(1)));
String.prototype.charCodeAt = function (i) { return 'mine ' + i + ' ' + this.length; };
log(unit(heap, 3), unit(short, 1), point(heap, 3));
log(real.call(heap, 3), tried(() => real.call(null, 0)));
String.prototype.charCodeAt = String.prototype.codePointAt;
log(unit('😀', 0), point('😀', 0));
String.prototype.charCodeAt = real;
log(unit(heap, 3), unit('😀', 0));

// Units that a function reads in machine code: short strings, blocks of a byte and of two a unit,
// parts of longer ones, and one that text was put in front of.
const narrow = 'abc def, '.repeat(40);
const wide = 'a\u{3a9} \u{1f600}\u{e9}\u{d800}x\u{dc00} '.repeat(40);
let front = 'z'.repeat(70000);
front = '<' + front;
const many = ['q', '\u{e9}', '\0', 'a\0b', '\u{3a9}', 'ab'.slice(1), narrow, narrow.slice(3, 250), narrow.slice(1, 5), wide, wide.slice(5, 300), wide.slice(0, 2), front, front.slice(0, 200), narrow + 'tail'];
const item = (s, i) => s[i];
const first = (s, i) => s.charCodeAt(i);
const second = (s, i) => s.codePointAt(i);
const where = [0, 1, 2, 3, 4, 5, 6, 7, 39, 199, 200, 246, 247, 359, 70000, -1, -0, 0.5, 2.0, NaN, Infinity, -Infinity, 4294967296, 4294967297, undefined, '0', '01', 'length'];
const show = (x) => (typeof x === 'string' ? x.length + '"' + x.charCodeAt(0) : String(x));
for (let round = 0; round < 300; round++) {
  let h = 0;
  for (const s of many) {
    for (const i of where) h = (h * 31 + show(item(s, i)).length + (first(s, i) | 0) + (second(s, i) | 0)) | 0;
    for (let i = 0; i < 12; i++) h = (h * 31 + (item(s, i) === 'a' ? 7 : 1) + first(s, i) + second(s, i)) | 0;
  }
  if (round === 0 || round === 299) log(h);
}
for (const s of many) log(where.map((i) => show(item(s, i)) + ' ' + first(s, i) + ' ' + second(s, i)).join());
// Past the end a string's index is a property like any other.
String.prototype[1000] = 'from the prototype';
Object.defineProperty(String.prototype, 1001, { get() { return 'got ' + typeof this; }, configurable: true });
for (let i = 0; i < 100; i++) item(narrow, 1000);
log(item(narrow, 1000), item('q', 1000), item(wide, 1001), item('q', 1001), item('q', 1), item(narrow, 1));
delete String.prototype[1000];
delete String.prototype[1001];
log(item(narrow, 1000), item('q', 1001));

console.log(out.join('\n'));
