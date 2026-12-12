try { require("./esm.mjs"); } catch (e) { module.exports = e.code + " | " + e.message.split(__dirname).join("DIR"); }
