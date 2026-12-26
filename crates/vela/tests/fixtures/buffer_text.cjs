'use strict';
// Buffers as text of each encoding, and what sizes and ranges are refused.
const show = (value) => console.log(JSON.stringify(value));
const tried = (work) => {
  try { show(work()); } catch (error) { show([error.constructor.name, error.code, error.message]); }
};
const bytes = Buffer.alloc(70);
for (let i = 0; i < bytes.length; i++) bytes[i] = (i * 37 + 250) & 255;
for (const length of [0, 1, 2, 3, 4, 5, 15, 16, 17, 31, 32, 33, 69, 70]) {
  const part = bytes.subarray(0, length);
  show([length, part.toString('hex'), part.toString('base64'), part.toString('base64url'), btoa(part.toString('latin1'))]);
}
for (const [start, end] of [[], [undefined], [undefined, undefined], [0], [3, undefined], [undefined, 4], [-5], [NaN], [null, null], ['2', '6'], [99], [6, 2]]) {
  tried(() => [bytes.toString('hex', start, end), bytes.subarray(start, end).length]);
}
for (const size of [0, 1, 4095, -1, NaN, Infinity, 2 ** 53, null, undefined, '3', {}, 1.5]) {
  tried(() => Buffer.alloc(size).length);
  tried(() => Buffer.allocUnsafe(size).length);
  tried(() => Buffer.allocUnsafeSlow(size).length);
}
show([undefined < 1, undefined > 1, undefined <= 1, undefined >= 1, 1 < undefined, 1 >= undefined, undefined < NaN, undefined <= undefined]);
