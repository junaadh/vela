/**
 * @param {number} a
 * @param {number} b
 */
function add(a, b) { return a + b; }
/** @param {string} s */
const shout = (s) => s + "!";
/** @type {number} */
let n = 2;
/** @param {?number} x */
function maybe(x) { return x; }
module.exports = "" + add(1, 2) + shout("hi") + n + maybe(null);
