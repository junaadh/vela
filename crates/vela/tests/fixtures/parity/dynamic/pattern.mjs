const load = (lang) => import(`./locales/${lang}.mjs`);
const out = [];
for (const lang of ["en", "fr", "nested/de"]) out.push((await load(lang)).hello);
out.push((await import("./locales/" + "fr" + ".mjs")).hello);
const lang = "nested/de";
out.push((await import("./locales/" + lang + ".mjs")).hello);
out.push(String((await load("en")) === (await import("./locales/en.mjs"))));
try { await load("xx"); } catch (e) { out.push(e.code, e.message.split("/locales/")[1].split("'")[0]); }
out.join(" | ");
