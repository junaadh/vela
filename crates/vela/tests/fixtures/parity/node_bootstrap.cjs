// Node's bootstrap as far as it is ported: process, built-in names, and the prototypes
// that are themselves wrapper objects (Node's primordials rely on it).
const out = [];
const t = (label, f) => {
  try {
    out.push(label + "=" + f());
  } catch (e) {
    out.push(label + " " + e.code + ": " + e.message);
  }
};
t("process", () => [typeof process.platform, typeof process.arch, typeof process.cwd(), typeof process.env.PATH, process.cwd.name].join());
t("internal", () => require("node:internal/constants"));
t("unknown", () => require("node:nope"));
t("String.prototype", () => JSON.stringify(String.prototype.toString()) + String.prototype.length + [...String.prototype].length);
t("Number.prototype", () => Number.prototype.valueOf());
t("Boolean.prototype", () => Boolean.prototype.valueOf());
t("primordials", () => typeof primordials + typeof internalBinding);
module.exports = out.join(" ; ");
