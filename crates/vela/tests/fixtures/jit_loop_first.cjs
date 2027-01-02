// A loop that is a function's very first instruction, and enough in it for the second compiler.
function spin(n, a, b, c) { do { a = a ^ b; b = b ^ c; c = c ^ a; a = a & c; b = b | a; n = n - 1; } while (n > 0); return a; }
const o = { spin }; const big = 90000000;
function direct(k) { let s = 0; for (let i = 0; i < k; i++) { s = (s + spin(3, i, 1, 2)) & 65535; } return s; }
function around(k) { let s = 0; for (let i = 0; i < k; i++) { s = (s + o.spin(3, i, 1, 5) + 1) & 65535; } return s; }
console.log(spin(big, 1, 2, 3));
console.log(spin(4, 5, 6, 7), o.spin(4, 5, 6, 7), [7, 8].map(x => spin(x, 1, 1, 9)).join(), spin(2.5, 1, 1, 1));
console.log(direct(3000000)); console.log(around(3000000)); console.log(spin(big, 1, 2, 3), direct(1000), around(1000));
