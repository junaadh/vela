const pick = (name) => require(name);
const d = pick("./esm.mjs");
const n = pick("./nodef.mjs");
const m = pick("./mexp.mjs");
const box = pick("./box.mjs");
const made = new box.default(7);
module.exports = [
  Object.keys(d).join(","),
  d.__esModule,
  d.default,
  d.e,
  Object.keys(n).join(","),
  n.__esModule,
  m,
  Object.keys(box).join(","),
  box.__esModule,
  made.n,
  box.tag,
].join(" ; ");
