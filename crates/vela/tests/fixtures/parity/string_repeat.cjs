// `String.prototype.repeat`: counts and receivers of every kind, both widths, short and
// long results, and what throws.
const out = [];
const show = (value) => {
  if (typeof value !== 'string') return String(value);
  let sum = 0;
  for (let i = 0; i < value.length; i++) sum = (sum * 31 + value.charCodeAt(i)) % 1000000007;
  return value.length + ':' + sum + (value.length < 30 ? ':' + JSON.stringify(value) : '');
};
const t = (label, run) => {
  try {
    out.push(label + ' ' + show(run()));
  } catch (error) {
    out.push(label + ' ' + error.constructor.name + ' ' + error.message);
  }
};
const texts = ['', 'a', 'ab', 'é', 'ÿz', '☃', '😀', '\u{d800}', '☃abc'.slice(1), 'abcdefghij'.repeat(4), 'x☃'.repeat(40), 'y'.repeat(100).slice(3, 90)];
const counts = [0, 1, 2, 3, 5, 7, 16, 33, 1000, -0, -0.5, 0.9, 2.9, NaN, undefined];
for (let i = 0; i < texts.length; i++) {
  for (const count of counts) t('text ' + i + ' x ' + String(count), () => texts[i].repeat(count));
}
t('no argument', () => 'a'.repeat());
t('more arguments', () => 'a'.repeat(2, 3));
for (const count of [-1, -1.5, -Infinity, Infinity, 2 ** 29, 2 ** 31, 2 ** 53]) {
  t('a x ' + count, () => 'a'.repeat(count));
  t('empty x ' + count, () => ''.repeat(count));
}
t('too long', () => 'ab'.repeat(2 ** 28));
for (const [label, count] of [['string', '3'], ['word', 'x'], ['null', null], ['true', true], ['array', [2]], ['object', {}], ['valueOf', { valueOf: () => 2 }]]) {
  t('count ' + label, () => 'ab'.repeat(count));
}
t('count symbol', () => 'ab'.repeat(Symbol()));
t('count bigint', () => 'ab'.repeat(1n));
const order = [];
t('order', () => String.prototype.repeat.call(
  { toString: () => { order.push('text'); return 'ab'; } },
  { valueOf: () => { order.push('count'); return 2; } },
));
t('order throws', () => String.prototype.repeat.call({ toString: () => { throw new Error('text first'); } }, -1));
out.push(order.join());
for (const receiver of [null, undefined]) t('receiver ' + receiver, () => String.prototype.repeat.call(receiver, 1));
t('receiver number', () => String.prototype.repeat.call(12, 3));
t('receiver boxed', () => String.prototype.repeat.call(new String('ab'), 2));
t('receiver symbol', () => String.prototype.repeat.call(Symbol('s'), 2));
t('result grows', () => { let s = 'ab'.repeat(20); s += 'c'; return s + 'ab'.repeat(20).slice(1); });
t('shape', () => [String.prototype.repeat.name, String.prototype.repeat.length].join());
const own = String.prototype.repeat;
String.prototype.repeat = () => 'patched';
t('patched', () => 'a'.repeat(3));
t('patched pad', () => 'a'.padStart(5, 'xy') + 'a'.padEnd(70, 'xy'));
String.prototype.repeat = own;

module.exports = out.join('\n');
