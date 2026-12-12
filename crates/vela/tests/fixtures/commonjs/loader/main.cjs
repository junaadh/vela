const out = [];
const d = require("./data.json");
out.push(module.id, require.main === module, module.parent, require("./dep.cjs"));
out.push(d.a, d.list.length, d === require("./data.json"), Object.keys(d).join(","), d.__proto__, Object.getPrototypeOf(d) === Object.prototype, d.b);
try { require("./bad.json"); } catch (e) { out.push(e.name, e.message.split(__dirname).join("DIR")); }
out.push(require("./mexp.mjs"));
out.push(require.resolve("./dep.cjs") === __dirname + "/dep.cjs", require.resolve.paths("./x")[0] === __dirname);
out.push(Object.keys(require.cache).map(k => k.split("/").pop()).sort().join(","));
out.push(module.children.map(m => m.id.split("/").pop()).join(","));
out.push(Object.keys(module).join(","), Object.keys(require).join(","), typeof module.require, module.paths[0] === __dirname + "/node_modules", module.path === __dirname);
out.push(require("./sub.cjs"));
try { require.resolve("./nope2"); } catch (e) { out.push(e.code); }
for (const bad of [5, "", {}, null]) { try { module.require(bad); } catch (e) { out.push(e.name + ":" + e.code + ":" + e.message); } }
try { require("./flaky.cjs"); } catch (e) { out.push(e.message, module.children.length); }
out.push(require("./flaky.cjs"), module.children.length);
delete require.cache[require.resolve("./flaky.cjs")];
out.push(require("./flaky.cjs"));
module.exports = out.join(" | ");
