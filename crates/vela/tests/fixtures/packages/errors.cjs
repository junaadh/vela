function code(f) { try { f(); return "ok"; } catch (e) { return e.name + " " + e.code + ": " + e.message.split(__dirname).join("DIR") + " | " + String(e).split(__dirname).join("DIR").split("\n")[0]; } }
module.exports = [
  code(() => require("#nope")),
  code(() => require("broken")),
  code(() => require("broken/bad")),
  code(() => require("broken/up")),
  code(() => require("@bad")),
  code(() => require.resolve("dual/missing")),
].join("\n");
