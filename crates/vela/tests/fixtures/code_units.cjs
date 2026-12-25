// Small functions that read a string's code units, which run without a call: of every kind of
// string, at every kind of place, and when the methods are no longer the built-in ones.
const unit = (text, at) => text.charCodeAt(at);
const point = (text, at) => text.codePointAt(at);
const both = (text, at) => [unit(text, at), point(text, at)].map(String).join();

const long = 'a long text of one byte a unit \xe9';
const wide = 'wide \u{4e2d}\u{6587} \u{1f600} \u{d83d} alone \u{dc00}' + long;
const made = [long, wide].map((text) => text.split('').join('') + '!');
const texts = ['', 'a', 'short', 'ab\u{10ffff}', long, wide, ...made, made[0].slice(2, 20), made[1].slice(5, 12), made[1].slice(9, 10), long + wide];
const places = [0, -0, 1, 1.9, -1, -0.5, 5, 8, 9, 10, 31, 1e9, 2 ** 31, 2 ** 32, 2 ** 53, NaN, Infinity, -Infinity, undefined, null, '1', 'x', true, [2], { valueOf: () => 3 }];
for (const text of texts) console.log(JSON.stringify(text), places.map((at) => both(text, at)).join(' '));
for (const text of texts) {
  let sum = 0;
  for (let i = 0; i <= text.length + 1; i++) { const n = unit(text, i); if (n === n) sum += n; sum += point(text, i) || 0; }
  console.log(sum);
}

// What is no string.
const fails = (f) => { try { return String(f()); } catch (error) { return `${error.name}: ${error.message}`; } };
console.log(fails(() => unit(123, 0)), fails(() => unit(null, 0)), fails(() => point(undefined, 0)), fails(() => unit([1, 2], 0)));
console.log(fails(() => unit(new String('boxed'), 1)), fails(() => unit({ charCodeAt: (at) => `own ${at}` }, 7)), fails(() => unit('ab', 1n)), fails(() => point('ab', Symbol())));

// Methods that are replaced while a loop runs, by functions made anew each time.
const { charCodeAt, codePointAt } = String.prototype;
const seen = [];
for (let i = 0; i < 12; i++) {
  if (i === 3) String.prototype.charCodeAt = function (at) { return `mine ${this.length} ${at}`; };
  if (i === 5) String.prototype.charCodeAt = charCodeAt;
  if (i === 6) Object.defineProperty(String.prototype, 'codePointAt', { get() { return () => 'got'; }, configurable: true });
  if (i === 8) Object.defineProperty(String.prototype, 'codePointAt', { value: codePointAt, writable: true, configurable: true });
  if (i === 9) String.prototype.charCodeAt = codePointAt;
  if (i === 10) String.prototype.charCodeAt = charCodeAt;
  if (i === 11) delete String.prototype.codePointAt;
  seen.push(unit(made[1], 9), fails(() => point(made[1], 9)));
}
String.prototype.codePointAt = codePointAt;
console.log(seen.join());

// Functions that go away and others that take their place, with collections between.
let wrong = 0;
for (let round = 0; round < 200; round++) {
  const mark = 1000 + round;
  if (unit(made[0], 0) !== 97) wrong++;
  String.prototype.charCodeAt = () => mark;
  if (unit(made[0], 0) !== mark) wrong++;
  String.prototype.charCodeAt = charCodeAt;
  const garbage = [];
  for (let i = 0; i < 2000; i++) garbage.push(() => i, { i });
  if (unit(made[0], 1) !== 32) wrong++;
}
console.log(wrong);
