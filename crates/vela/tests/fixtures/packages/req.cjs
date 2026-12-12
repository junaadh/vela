const r = [require("dual").how, require("sugar").s, require("@scope/pkg").scoped, require("plain/lib/extra"), require("plain/lib/extra.js")];
function code(f) { try { f(); return "ok"; } catch (e) { return e.code + ": " + e.message.split(__dirname).join("DIR").split("\n")[0]; } }
r.push(code(() => require("dual/features/private/x.js")));
r.push(code(() => require("dual/missing")));
r.push(code(() => require("nope")));
r.push(code(() => require("esm-only")) === "ok" ? require("esm-only").named : "fail");
r.push(code(() => require("#dep")));
r.push(code(() => require("plain/nofile")));
r.push(require.resolve("dual").split(__dirname).join("DIR"));
module.exports = r;
