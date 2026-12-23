// Annex B HTML methods of String.prototype.
const lines = [];
const show = (label, fn) => {
  try {
    lines.push(label + ' ' + JSON.stringify(fn()));
  } catch (error) {
    // V8 words some of these differently.
    lines.push(label + ' ' + error.constructor.name);
  }
};
const names = ['anchor', 'big', 'blink', 'bold', 'fixed', 'fontcolor', 'fontsize', 'italics', 'link', 'small', 'strike', 'sub', 'sup'];
for (const name of names) {
  const method = String.prototype[name];
  const d = Object.getOwnPropertyDescriptor(String.prototype, name);
  show(name + ' shape', () => [Object.getOwnPropertyNames(method), method.name, method.length, d.writable, d.enumerable, d.configurable]);
  show(name + ' plain', () => 'x<y>&"'[name]('a"b"<c>&d'));
  show(name + ' missing', () => 'x'[name]());
  show(name + ' number', () => method.call(12.5, 7));
  show(name + ' null', () => method.call(null, 'a'));
  show(name + ' undefined', () => method.call(undefined));
  show(name + ' symbol this', () => method.call(Symbol('s'), 'a'));
  show(name + ' symbol argument', () => 'x'[name](Symbol('s')));
  show(name + ' order', () => {
    const log = [];
    const out = method.call(
      { toString() { log.push('this'); return 't'; } },
      { toString() { log.push('argument'); return 'a'; } },
    );
    return [out, log];
  });
  show(name + ' new', () => new method());
}
show('order', () => Object.getOwnPropertyNames(String.prototype).filter((key) => names.includes(key)));

module.exports = lines.join('\n');
