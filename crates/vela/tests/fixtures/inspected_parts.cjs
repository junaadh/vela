// What util.inspect is made of: join, Reflect.get, own descriptors, concat and Buffer text.
const wide = 'żółw', long = 'x'.repeat(100);
const lists = [[], ['a'], ['a', 'b', 'c'], [1, 2.5, -0, NaN, 1e21], ['', ''], [wide, 'a'], [long, 'a'], ['caf\xe9', 'b'], [null, undefined, 'x'], [true, 1n, [1, [2]]], [, 'a', ,], Array(16).fill('ab'), Array(17).fill('ab'), Array(16).fill('abcdefgh'), [{ toString: () => 'object' }]];
for (const list of lists) for (const by of [undefined, ',', '', ', ', wide, long, null, 0, { toString: () => '|' }]) {
  const text = list.join(by);
  let same = '';
  for (let i = 0; i < list.length; i++) same += (i ? (by === undefined ? ',' : String(by)) : '') + (list[i] ?? '');
  if (text !== same) console.log('wrong', list, by);
}
console.log(lists.map((l) => l.join('-').length).join());
try { ['a', Symbol('s')].join(); } catch (e) { console.log(e.name); }
try { ['a'].join(Symbol('s')); } catch (e) { console.log(e.name); }

function mapped(a, b) {
  const args = arguments;
  const read = () => [Reflect.get(args, 0), Reflect.get(args, '1'), Reflect.get(args, 2), Reflect.get(args, 'length'), Object.getOwnPropertyDescriptor(args, 0)?.value, Object.getOwnPropertyDescriptor(args, '1')?.value, Object.getOwnPropertyDescriptor(args, 'length').value];
  console.log(read().join());
  a = 'A'; args[1] = 'B';
  console.log(read().join(), b);
  delete args[0]; a = 'gone';
  console.log(read().join());
  const child = Object.create(args);
  b = 'through';
  console.log(Reflect.get(child, 1), Reflect.get(child, Symbol.toStringTag), typeof Reflect.get(child, Symbol.iterator), typeof Object.getOwnPropertyDescriptor(args, Symbol.iterator).value);
}
mapped(1, 2, 3);
const o = { a: 1, get b() { return this.a; }, 5: 'five', [Symbol.for('k')]: 's' };
console.log(Reflect.get(o, 'b', { a: 9 }), Reflect.get(o, 5), Reflect.get(o, Symbol.for('k')), Reflect.get(Object.create(o), 'b'), Reflect.get([1, 2], 1), Reflect.get(o, 'none'));
console.log(Reflect.get(new Proxy(o, { get: (_, k) => 'trap ' + String(k) }), 'x'), Reflect.get(Object.create(new Proxy({}, { get: () => 'behind' })), 'y'), typeof Reflect.get(globalThis, 'Array'), Reflect.get(class A { static s = 1; }, 's'), Reflect.get(Object.create(null), 'z'));
console.log(JSON.stringify(Object.getOwnPropertyDescriptors(o)), JSON.stringify(Object.getOwnPropertyDescriptor([7], 0)));

const spreadable = { length: 1, 0: 's', [Symbol.isConcatSpreadable]: true };
for (const made of [[1].concat([2, 3], 4, [[5]], 'six', []), [].concat(), [].concat([]), [1].concat(spreadable), [, 1].concat([, 2]), [1].concat([1].concat([1]), null, undefined)]) console.log(made.length, JSON.stringify(made));
const self = [1, 2];
console.log(self.concat(self, self).join(), self.concat(self) !== self);

for (const text of ['', 'plain text', 'caf\xe9', wide, 'a\u{1f600}', 'nul\x00', long.repeat(50)]) {
  const buffer = Buffer.from(text);
  console.log(buffer.toString() === text, buffer.toString('utf8', 1, 4).length, buffer.toString('utf8', 2).length, buffer.utf8Slice(0, 2).length);
}
console.log(JSON.stringify(Buffer.from([0x61, 0xff, 0x62, 0xc3]).toString()));
