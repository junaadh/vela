// Node's library keeps the built-ins as they were before the program ran
// (primordials), even those it first asks for after the program patched them.
String.prototype.slice = function () { return "patched"; };
String.prototype.toUpperCase = function () { return "patched"; };
Function.prototype.bind = function () { return () => "patched"; };
Array.prototype.join = function () { return "patched"; };
const path = require("path");
module.exports = JSON.stringify([path.join("/a", "b", "../c"), path.basename("/x/y.txt", ".txt"), path.extname("f.tar.gz"), path.relative("/a/b", "/a/c")]);
