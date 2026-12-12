import { log } from "./log.mjs"; import "./a.mjs"; import "./b.mjs"; import "./c.mjs"; import "./e.mjs";
log.push("main start");
const v = await Promise.resolve(5);
log.push("main got " + v);
for await (const x of [Promise.resolve("x1"), "x2"]) log.push(x);
async function* gen() { yield 1; yield 2; }
for await (const g of gen()) log.push("g" + g);
log.push("main end");
log;
