const fs = require("fs"), path = require("path");
const root = __dirname + "/node_modules/";
const put = (file, text) => { fs.mkdirSync(path.dirname(root + file), { recursive: true }); fs.writeFileSync(root + file, text); };
const at = (name) => { try { return path.relative(root, require.resolve(name)); } catch (error) { return error.code; } };
const out = [];
for (const file of ["a/one.js", "a/two.js", "d/index.js", "d/other.js", "e/x.js", "e/y.js"]) put(file, "");
put("a/package.json", '{"main":"one.js"}');
put("e/package.json", '{"exports":{".":"./x.js","./y":"./y.js"}}');
out.push(at("a"), at("e"), at("c"), at("d"));
// Found before: what is on disk now does not matter.
put("a/package.json", '{"main":"two.js"}');
put("e/package.json", '{"exports":"./y.js"}');
out.push(at("a"), at("./node_modules/a"), at("e"), at("e/y"));
// Missing before: looked for again.
put("c/index.js", "");
put("d/package.json", '{"main":"other.js"}');
out.push(at("c"), at("d"));
fs.rmSync(root + "a/one.js");
out.push(at("a"));
// A package's own name and its `imports` are not remembered once everything is loaded.
put("s/package.json", '{"name":"s","exports":"./s.js","imports":{"#i":"./i.js"}}');
put("s/s.js", ""); put("s/i.js", "");
put("s/lib/ask.js", "exports.at = (name) => { try { return require.resolve(name).split('/').pop(); } catch (error) { return error.code; } };");
const own = require("s/lib/ask.js".replace("s/", "./node_modules/s/")).at;
out.push(own("s"), own("#i"));
setTimeout(() => {
  fs.rmSync(root + "s/s.js"); fs.rmSync(root + "s/i.js");
  out.push(own("s"), own("#i"), at("a"));
  console.log(out.join(" "));
});
