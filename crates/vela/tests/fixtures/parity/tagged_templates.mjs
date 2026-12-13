// Tagged templates and String.raw.
const out = [];
function tag(strings, ...values) { return JSON.stringify({ s: strings, raw: strings.raw, v: values, frozen: Object.isFrozen(strings) && Object.isFrozen(strings.raw), arr: Array.isArray(strings) }); }
out.push(tag`a${1}b${"x"}c`);
out.push(tag`\n\u{41}`);
out.push(String.raw`C:\path\${1+1}\n`);
out.push(String.raw({ raw: ["x", "y", "z"] }, 1, 2, 3));
out.push(tag`bad \unicode`);
const sites = []; function keep(s) { sites.push(s); return s; }
for (let i = 0; i < 2; i++) keep`same`;
keep`same`;
out.push(sites[0] === sites[1], sites[0] === sites[2]);
const o = { name: "o", m(s, v) { return this.name + s[0] + v; } };
out.push(o.m`-${5}`);
function outer(k) { return ((s) => s[0] + k)`in`; }
out.push(outer("!"));
const html = (s, ...v) => s.reduce((a, str, i) => a + str + (i < v.length ? String(v[i]).toUpperCase() : ""), "");
out.push(html`<p>${"hi"} ${"there"}</p>`);
out.push(Object.keys(sites[0]).join(), Object.getOwnPropertyDescriptor(sites[0], "raw").enumerable);
out.join(" | ");
