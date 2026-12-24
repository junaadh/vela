/**
 * @param {number} a
 * @param {number} b
 */
function add(a, b) { for (let i = 0; i < 1; i++) a = a + b; return a; }
/** @param {string} s */
const shout = (s) => { for (let i = 0; i < 1; i++) s = s + "!"; return s; };
/** @type {number} */
let n = 2;
/** @param {?number} x */
function maybe(x) { for (let i = 0; i < 1; i++) x = x; return x; }
/** @param {number} x */
function once(x) { return x * x; }
module.exports = "" + add(1, 2) + shout("hi") + n + maybe(null) + once(3);
