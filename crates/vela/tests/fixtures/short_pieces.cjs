'use strict';
// Short pieces of a constant string: with a zero, past a byte, and about the longest held in a value.
const show = (value) => console.log(JSON.stringify(value));
const text = 'ab\0cd,e\u{ff}f\u{100}g,\u{1f600},,ghijk,lmnopq';
for (let start = 0; start <= text.length; start++) {
  for (let length = 0; length <= 7; length++) {
    const piece = text.slice(start, start + length);
    show([piece, piece.length, piece === text.substring(start, start + length), piece + '|']);
  }
}
show([text.split(/,/), text.split(/(,)/), text.match(/[a-z\0]{1,6}/g), 'a\0\0'.match(/\0/g), new Map([[text.slice(2, 3), 1]]).get('\0')]);
