// Numbers that are i32s take the VM's integer form; every result must still be the
// number JavaScript gives: overflow, -0, remainders, keys and conversions.
const out = [];
let x = 2147483647; x++; out.push(x);
let y = -2147483648; y--; out.push(y);
out.push(2147483647 + 1, -2147483648 - 1, 65536 * 65536, 0 * -3, Object.is(0 * -3, -0), Object.is(-4 % 2, -0));
out.push(7 % -3, -7 % 3, 5 % 0, (-2147483648) % -1, Object.is((-2147483648) % -1, -0), (-2147483648) * -1);
let s = 0; for (let i = 0; i < 100000; i++) s += i; out.push(s);
let p = 1; for (let i = 0; i < 40; i++) p *= 3; out.push(p);
let m = 0; for (let i = 0; i < 10; i++) m = (m * 31 + i) | 0; out.push(m);
let f = 0.5; for (let i = 0; i < 4; i++) f += i; out.push(f);
let d = 10; d--; d--; out.push(d, 1 < 2, 2 < 1, -1 < 0, 3 - 5, 10 / 4, 2 ** 10, 1e3 % 7, 0.1 + 0.2);
const map = new Map([[1, 'one'], [-0, 'zero']]);
out.push(map.get(1.0), map.get(0), new Set([1, 1.0, 2]).size, [1, 2, 3].indexOf(2.0), [0].includes(-0));
out.push(Object.is(-0 + 0, 0), 1 / (-1 * 0), String(2147483647 + 1), (255).toString(16), JSON.stringify([1, -0, 2147483648]));
module.exports = out.join(' ');
