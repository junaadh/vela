// String.fromCharCode and String.fromCodePoint: codes of every kind, and what they throw.
const show = (text) => console.log(typeof text, text.length, JSON.stringify(text));
show(String.fromCharCode());
show(String.fromCharCode(97));
show(String.fromCharCode(0x263a, 98, 0xd83d, 0xde00));
for (const code of [-1, 65.9, -0, NaN, Infinity, 2 ** 16 + 65, 2 ** 32 + 66, -(2 ** 31) - 1, 1e300]) show(String.fromCharCode(code));
show(String.fromCharCode('67', null, undefined, true, { valueOf: () => 68 }));
show(String.fromCharCode(...Array.from({ length: 20 }, (_, i) => 97 + i)));
show(String.fromCodePoint());
show(String.fromCodePoint(97, 0x1f600, 0xffff, 0x10000, 0x10ffff));
show(String.fromCodePoint(-0, '98', 0xd800));
show(String.fromCodePoint(...Array.from({ length: 9 }, (_, i) => 0x1f600 + i)));
for (const point of [-1, 1.5, NaN, Infinity, 0x110000, 2 ** 32, undefined, '_']) {
  try { show(String.fromCodePoint(97, point)); } catch (error) { console.log(error.name, error.message); }
}
for (const f of [String.fromCharCode, String.fromCodePoint]) {
  try { f(1, Symbol('x')); } catch (error) { console.log(error.name); }
  try { f(1n); } catch (error) { console.log(error.name); }
  console.log(f.name, f.length, f.call(null, 65), f.apply(undefined, [66, 67]), [68, 69].map((code) => f(code)).join(''));
}
const order = [];
String.fromCharCode({ valueOf() { order.push(1); return 1; } }, { valueOf() { order.push(2); return 2; } });
console.log(order.join());
let built = '';
for (let i = 0; i < 300; i++) built += String.fromCharCode(i);
console.log(built.length, built.charCodeAt(299), built.slice(65, 91));
