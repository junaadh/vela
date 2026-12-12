const flag = require("./flag.cjs");
if (flag.runs++ === 0) throw new Error("first");
module.exports = "run " + flag.runs;
