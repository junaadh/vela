const a = require("./a.cjs");
const a2 = require("./a.cjs");
const greet = require("./b");
const c = require("./c.cjs");
let missing;
try { require("./nope"); } catch (e) { missing = e.code + ":" + (e instanceof Error); }
const where = __filename.split("/").pop() + "|" + __dirname.split("/").pop();
module.exports = [a === a2, a.inc(), a.x, greet("x"), greet.extra, typeof c, Object.keys(c).length, missing, where, module.loaded, typeof require, this === module.exports, typeof exports].join(" ; ");
