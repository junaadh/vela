// Searches that skip to where a match can start, and JSON text in long runs.
const out = [];
const t = (name, f) => {
  let shown;
  try {
    const value = f();
    shown = Object.is(value, -0) ? "-0" : typeof value === "string" || (typeof value === "object" && value !== null) ? JSON.stringify(value) : String(value);
  } catch (error) {
    shown = error.name;
  }
  out.push(name + " => " + shown);
};
const long = "plain text ".repeat(9), texts = ["", "a", "<b>&amp;</b>", long + "<i>" + long + "&" + long, "css-1a b css- <css-zz ccss-q cs", "texttxt teeext aabc abbx.y", "aab/c//d", "x\u{2028}y\u{2029}", "\u{1F600}<\u{1F600}", "\u{7A1}\u{7AC} <" + long + "\u{7A1}", "]-b\n\t|"];
const patterns = [/[&><\u2028\u2029]/g, /<|css-([a-z0-9]+)/gm, /\/+/g, /a/g, /a/y, /[a-c\]-]/g, /<(?<tag>[a-z]+)>/g, /b|c(?=s)|<(?!b)/g, /ab?|b/g, /c(s)*/, /\n|\t|\|/g, /(?:<|&)a/g, /a+?/g, /b$/gm, /css-([a-zA-Z0-9-_]+)/gm, /<b?>|css-z+|te*xt/g, /[ab]+b?c?|x.y/g,  /[\ud83d]/g];
patterns.forEach((p, i) => texts.forEach((s, j) => {
  const name = i + " " + j;
  t(name + " replace", () => s.replace(p, "[$&$1]"));
  t(name + " call", () => s.replace(p, (...a) => JSON.stringify(a.slice(0, -1))));
  t(name + " match", () => s.match(p));
  t(name + " split", () => s.split(p));
  t(name + " search", () => s.search(p));
  t(name + " exec", () => { p.lastIndex = 1; const m = p.exec(s); const r = [m, m && m.index, p.lastIndex]; p.lastIndex = 0; return r; });
}));
for (const s of [...texts, long + "\\" + long + "\"" + long + "\n\x01\x7f", "\ud83d" + long, long + "\ude00x"]) {
  t("json", () => JSON.stringify(s));
  t("round", () => JSON.parse(JSON.stringify({ [s]: [s] }))[s][0] === s);
}
t("bad json", () => JSON.parse('"' + long + "\n" + '"'));
t("open json", () => JSON.parse('"' + long));
out.join("\n");
