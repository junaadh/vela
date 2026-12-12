const a = require("./a.cjs");
exports.sawA = "a.loaded=" + a.loaded + " keys=" + Object.keys(a).join(",");
