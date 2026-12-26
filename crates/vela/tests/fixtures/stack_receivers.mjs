// When a stack trace names the receiver of a method: before a name that is an identifier.
const at = () => new Error('x').stack.split('\n').slice(2, 3).join().replace(/\((file|\/).*/, '').trim();
for (const k of ['a', '$a', '_a', 'a1', '1', '1a', 'é', 'a-b', 'a b', '#x', 'a.b', '.a', 'a.', 'if', 'a/b', '日', String.fromCodePoint(0x1f600), 'a' + String.fromCharCode(0x200d), '', 'Object', 'Objectx', 'Object.a', 'get x', '~', 'a:b', '<a>', '[a]', 'Object c', 'a' + String.fromCharCode(0xb7)]) {
  const o = { [k]() { return at(); } }; console.log(JSON.stringify(k), o[k]());
  class K { static [k + 'z']() { return at(); } }; console.log('  ', K[k + 'z']());
}
const g = { get 'a b'() { return at(); }, get ab() { return at(); }, async 'c d'() { return at(); }, async cd() { return at(); } };
console.log(g['a b'], g.ab, await g['c d'](), await g.cd());
const late = async () => { await 1; throw new Error('late'); };
const h = { async 'e f'() { await late(); }, async ef() { await late(); }, async 'e.f'() { await late(); } };
for (const k in h) await h[k]().catch((e) => console.log(e.stack.split('\n').slice(2, 3).join().replace(/\((file|\/).*/, '').trim()));
