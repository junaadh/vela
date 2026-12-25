// substring with every kind of position, on strings held in every way.
const at = [undefined, null, 0, -0, 1, 2.9, -3, 7, 99, NaN, Infinity, -Infinity, 2 ** 31, 2 ** 40, -(2 ** 40), '3', 'x', true, [2], { valueOf: () => 4 }];
const texts = ['', 'a', 'abcdef', 'caf\xe9 au lait', 'żółw i jeż', 'żabcdefgh', 'a string that is not short at all, so that parts of it are shared', 'x'.repeat(3000) + 'end'];
let hash = 0, count = 0;
for (const text of texts) {
  for (const a of at) {
    for (const b of at) {
      const part = text.substring(a, b);
      count++;
      for (let i = 0; i < part.length; i++) hash = (hash * 31 + part.charCodeAt(i)) | 0;
      hash = (hash * 31 + part.length) | 0;
      const whole = [part, text.substring(a), text.substring()];
      if (whole[2] !== text || !text.includes(part)) console.log('wrong', JSON.stringify(text), String(a), String(b));
    }
  }
}
console.log(count, hash);
console.log('abcdef'.substring(4, 1), 'abcdef'.substring(-2, 2), 'abcdef'.substring(3), JSON.stringify('abcdef'.substring(9)));
const order = [];
'abc'.substring({ valueOf: () => { order.push('start'); return 0; } }, { valueOf: () => { order.push('end'); return 1; } });
console.log(order.join());
const substring = String.prototype.substring;
console.log(substring.call(12345, 1, 3), substring.call({ toString: () => 'object' }, 0, 2), substring.call(true, 1), substring.call(new String('boxed'), 1, 3));
for (const call of [() => substring.call(null, 1), () => substring.call(undefined), () => 'a'.substring(Symbol('s')), () => 'a'.substring(0, 1n), () => 'a'.substring(0, Symbol('t'))]) {
  try { console.log(call()); } catch (e) { console.log(e.name); }
}
