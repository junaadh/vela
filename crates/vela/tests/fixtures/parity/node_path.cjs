// node:path, ported from Node's lib/path.js.
const path = require("path");
const { posix, win32 } = path;
const out = [];
const t = (label, f) => {
  try {
    out.push(label + "=" + JSON.stringify(f()));
  } catch (e) {
    out.push(label + " " + e.name + " " + e.code + ": " + e.message);
  }
};
t("same", () => path === require("node:path") && path === posix && posix.posix === posix && posix.win32 === win32);
t("join", () => [posix.join("/a", "b", "../c", "./d"), posix.join(""), posix.join("a", "", "b/"), win32.join("C:\\a", "..", "b")]);
t("normalize", () => [posix.normalize("/a//b/../c/."), posix.normalize("./"), win32.normalize("C:/a\\b/../c"), win32.normalize("\\\\server\\share\\x")]);
t("resolve", () => [posix.resolve("/a", "b", "../c"), posix.resolve("/x", "/y", "z"), posix.resolve("") === process.cwd()]);
t("relative", () => [posix.relative("/data/a/b", "/data/c"), posix.relative("/a", "/a"), win32.relative("C:\\a\\b", "C:\\a\\c")]);
t("dirname", () => [posix.dirname("/a/b/c"), posix.dirname("a"), posix.dirname("/"), win32.dirname("C:\\a\\b")]);
t("basename", () => [posix.basename("/a/b.txt"), posix.basename("/a/b.txt", ".txt"), posix.basename("/a/b/"), win32.basename("C:\\x\\y.js", ".js")]);
t("extname", () => [posix.extname("a.b.c"), posix.extname(".bashrc"), posix.extname("a."), posix.extname("a")]);
t("parse", () => [posix.parse("/home/u/file.txt"), win32.parse("C:\\path\\dir\\file.txt")]);
t("format", () => [posix.format({ dir: "/a", name: "b", ext: "c" }), posix.format({ root: "/", base: "x.y" }), win32.format({ dir: "C:\\d", base: "f" })]);
t("isAbsolute", () => [posix.isAbsolute("/a"), posix.isAbsolute("a"), win32.isAbsolute("C:\\a"), win32.isAbsolute("\\\\s\\h")]);
t("namespaced", () => [posix.toNamespacedPath("/a"), win32.toNamespacedPath("C:\\a")]);
t("props", () => [posix.sep, posix.delimiter, win32.sep, win32.delimiter, typeof posix._makeLong]);
t("bad join", () => posix.join("a", 1));
t("bad format", () => posix.format(null));
t("bad basename", () => posix.basename("a", 2));
t("stack", () => { try { posix.join(1); } catch (e) { return e.stack.split("\n")[0]; } });
module.exports = out.join("\n");
