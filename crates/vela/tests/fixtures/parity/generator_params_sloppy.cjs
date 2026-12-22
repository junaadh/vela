// Sloppy generators: mapped arguments still alias in the body, and defaults see
// sloppy `this` and `arguments`.
const out = [];
const t = (n, f) => {
  try {
    out.push(n + ' ' + f());
  } catch (e) {
    out.push(n + ' ! ' + e.name + ' ' + e.message);
  }
};

function* mapped(a) {
  a = 2;
  yield arguments[0];
  arguments[0] = 3;
  yield a;
}
t('mapped', () => {
  const it = mapped(1);
  return it.next().value + ' ' + it.next().value;
});

function* mappedWrite(a) {
  arguments[0] = 9;
  yield a;
}
t('mapped-write', () => mappedWrite(1).next().value);

function* sloppyThis(a = this) {
  yield a === globalThis;
}
t('sloppy-this', () => sloppyThis().next().value);

function* sloppyArgs(a = arguments.length) {
  yield a + arguments[0];
}
t('sloppy-args', () => sloppyArgs(4).next().value);

function* patternThis([x] = [this.n]) {
  yield x;
}
t('pattern-this', () => patternThis.call({ n: 6 }).next().value);

module.exports = out.join('\n');
