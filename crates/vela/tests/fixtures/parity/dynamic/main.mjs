globalThis.log = [];
const log = globalThis.log;
log.push("start");
const p = import("./dep.mjs");
log.push("after call");
Promise.resolve().then(() => log.push("micro"));
const ns = await p;
log.push(ns.x + ns.default + Object.keys(ns).join() + (ns === await import("./dep.mjs")));
log.push(await import("./thenable.mjs"));
const c = await import("./c.cjs");
log.push(c.default.c + "," + c.c);
try { await import("./nope.mjs"); } catch (e) { log.push(e.code + " " + e.message.replace(/\/.*\//g, "/")); }
log.push(typeof import.meta.url, import.meta.url.endsWith(".mjs"), import.meta.filename.endsWith(".mjs"), import.meta.filename === import.meta.dirname + "/main.mjs", import.meta.main);
log.push(import.meta.resolve("./a b.js")=== import.meta.url.replace("main.mjs", "a%20b.js"), import.meta.resolve("fs"), import.meta.resolve("node:fs"), import.meta.resolve("../x/./y/../z.js").endsWith("/x/z.js"));
log.push(Object.keys(import.meta).join(), Object.getPrototypeOf(import.meta), import.meta === import.meta);
try { await import(["./dep", "mjs"].join(".")); } catch (e) { log.push(e.constructor.name); }
log.join(" | ");