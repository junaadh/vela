// Template literals: every kind of value, the order conversions run in, what throws and
// where, and arrays both ways.
const out = [];
const log = (...parts) => out.push(parts.join(' '));
const t = (label, run) => {
  try {
    log(label, JSON.stringify(run()));
  } catch (error) {
    log(label, error.constructor.name, error.message, at(error, label));
  }
};
// Where the first frame in this file is. Its column only for a template's own error: where
// a conversion throws, Vela's columns are not Node's.
const at = (error, label) => {
  const [line] = String(error.stack).split('\n').filter((frame) => frame.includes('templates.cjs'));
  const [, row, column] = line.match(/templates\.cjs:(\d+):(\d+)/);
  return label.startsWith('symbol') ? row + ':' + column : row;
};
const values = [undefined, null, true, false, 0, -0, 1.5, NaN, Infinity, 1e21, 10n, -(2n ** 70n), '', 'x', '☃', [], [1, 2], [null, [3]], {}, () => 1];
for (let i = 0; i < values.length; i++) {
  const v = values[i];
  t('value ' + i, () => [`${v}`, `<${v}>`, `${v}${v}`, `a${v}b${v}c`]);
}
const order = [];
const noisy = (name, result) => ({ toString() { order.push(name); return result; }, valueOf() { order.push(name + ' valueOf'); return 'v'; } });
let shared = 'before';
const changes = { toString() { shared = 'after'; order.push('changes'); return 'c'; } };
t('order', () => `${noisy('a', 'A')}-${(order.push('between'), 1)}-${noisy('b', 'B')}`);
t('later read', () => `${changes}:${shared}`);
t('getter', () => { const o = { get x() { order.push('get'); return noisy('got', 'G'); } }; return `[${o.x}]`; });
t('valueOf only', () => `${{ toString: undefined, valueOf: () => 7 }}`);
t('toPrimitive', () => `${{ [Symbol.toPrimitive]: (hint) => hint }}`);
t('second try', () => `${{ toString: () => ({}), valueOf: () => 3 }}`);
t('neither', () => `x${{ toString: () => ({}), valueOf: () => ({}) }}`);
t('to symbol', () => `x${{ toString: () => Symbol('s') }}`);
t('to bigint', () => `x${{ toString: () => 5n }}`);
t('symbol', () => `x${Symbol('s')}y`);
t('symbol object', () => `x${Object(Symbol('s'))}y`);
t('symbol first', () => `${Symbol('s')}${order.push('never')}`);
t('throws', () => `a${{
  toString() {
    throw new Error('inside');
  },
}}b`);
t('stops', () => `${{ toString: () => { throw new Error('one'); } }}${order.push('never')}`);
log(order.join());
// Blocks around and inside a template: nothing live may be lost on either way through it.
function* steps(o) { const a = `${yield 1}|${yield 2}|${o}`; yield a; }
t('generator', () => {
  const s = steps({ toString: () => 'obj' });
  s.next();
  s.next('x');
  return s.next({ toString: () => 'sent' }).value;
});
t('nested', () => {
  const n = [1, { toString: () => 'two' }, 'three', null];
  const kept = 'kept';
  return n.map((x, i) => kept.concat(`<${i}:${x || `none ${i}`}:${`${x}`}${x ? `${x}` : x}>`, kept));
});
t('loop live', () => {
  let s = '';
  for (let i = 0, n = 'n'; i < 4; i++) s += [i, `${n}${i % 2 ? { toString: () => i } : i}${n}`, n].join();
  return s;
});
function many(a, b) { let s = ''; for (let i = 0; i < 2000; i++) s = `${a}|${b}|${i}`; return s; }
t('loop', () => [many(noisy('n', 'N'), 2), many('p', null), order.length]);
const { join } = Array.prototype;
const { toString } = Object.prototype;
const stringText = String.prototype.toString;
Array.prototype.join = () => 'joined';
const joined = `${[1, 2]}`;
Array.prototype.join = join;
Object.prototype.toString = () => 'patched';
const object = `${{}}`;
Object.prototype.toString = toString;
String.prototype.toString = () => 'no';
const kept = `${'kept'}`;
String.prototype.toString = stringText;
t('patched', () => [joined, object, kept]);

module.exports = out.join('\n');
