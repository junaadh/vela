const a = require("./a.cjs");
module.exports = [a.fromB, a.loaded, require("./b.cjs").sawA].join(" ; ");
